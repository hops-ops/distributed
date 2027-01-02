use std::sync::{OnceLock, Weak};

use async_graphql::dynamic::ResolverContext;
use async_graphql::parser::types::OperationType;
use async_graphql::QueryEnv;

use super::*;

pub(super) enum ProtocolPreparationError {
    RequiredPreset,
    Internal,
}

impl From<()> for ProtocolPreparationError {
    fn from(_: ()) -> Self {
        Self::Internal
    }
}

impl ProtocolPreparationError {
    fn into_response(self) -> Response {
        match self {
            Self::RequiredPreset => bad_request("required session input is missing or invalid"),
            Self::Internal => protocol_internal_error_response(),
        }
    }
}

pub(super) fn bad_request(message: &'static str) -> Response {
    refusal("BAD_REQUEST", message)
}

fn refusal(code: &'static str, message: &'static str) -> Response {
    let mut error = ServerError::new(message, None);
    let mut extensions = async_graphql::ErrorExtensionValues::default();
    extensions.set("code", code);
    error.extensions = Some(extensions);
    Response::from_errors(vec![error])
}

/// Whether the request was prepared in another session than it arrives in.
///
/// A client cannot know whose session that is, for a browser adds its cookie by
/// itself. So it may say which one it means, by the `cacheScope` it has from an
/// answer, in the same place: `extensions.distributed.cacheScope`. The scope
/// covers the user, their roles and organization, and the surface. One that does
/// not read as a scope is no session's.
fn is_for_another_session(
    request: &Request,
    accumulator: Option<&ProtocolResponseAccumulator>,
) -> bool {
    use async_graphql::Value;

    let Some(Value::Object(distributed)) = request.extensions.get("distributed") else {
        return false;
    };
    let Some(expected) = distributed.get("cacheScope") else {
        return false;
    };
    let arrived = accumulator.and_then(|accumulator| accumulator.token_scope().ok());
    !matches!(
        (expected, arrived),
        (Value::String(expected), Some(arrived)) if arrived.cache_scope.as_str() == expected
    )
}

pub(super) enum Mode {
    Ordinary,
    Stream,
    #[cfg(any(feature = "sqlite", feature = "postgres"))]
    Transaction(TransactionRead),
}

pub(super) fn single_root_field(request: &mut Request) -> Option<(OperationType, &str)> {
    use async_graphql::parser::types::Selection;

    let name = request.operation_name.clone();
    let document = request.parsed_query().ok()?;
    let operation = selected_operation(document, name.as_deref())?;
    let mut set = &operation.selection_set.node;
    // A valid selection set is nonempty. Exactly one field after expansion
    // therefore means exactly one selection at each level on the way to it.
    for _ in 0..=REQUEST_ANALYSIS_MAX_DEPTH {
        let [item] = set.items.as_slice() else {
            return None;
        };
        set = match &item.node {
            Selection::Field(field) => return Some((operation.ty, field.node.name.node.as_str())),
            Selection::InlineFragment(fragment) => &fragment.node.selection_set.node,
            Selection::FragmentSpread(spread) => {
                &document
                    .fragments
                    .get(&spread.node.fragment_name.node)?
                    .node
                    .selection_set
                    .node
            }
        };
    }
    None
}

/// A request ready to execute, from [`GraphqlEngine::prepare`].
pub(super) struct Prepared {
    pub(super) schema: async_graphql::dynamic::Schema,
    pub(super) request: Request,
    pub(super) after: AfterExecution,
}

/// What each response needs once the schema has produced it.
pub(super) struct AfterExecution {
    accumulator: Option<ProtocolResponseAccumulator>,
    #[cfg(feature = "gateway")]
    read: read_routing::ReadRequest,
    root_field: String,
    field_errors: Arc<OnceLock<QueryEnv>>,
}

impl AfterExecution {
    pub(super) fn finish_once(self, response: Response, start: std::time::Instant) -> Response {
        let response = self.finish(response);
        record_metrics(
            &self.root_field,
            metrics_status_for_response(&response),
            start.elapsed(),
        );
        response
    }

    /// Add the errors of a live frame's fields, attach the protocol envelope
    /// (and, under `gateway`, enforce the read's freshness floor) on one
    /// response.
    fn finish(&self, mut response: Response) -> Response {
        if let Some(env) = self.field_errors.get() {
            let mut errors = env.errors.lock().unwrap_or_else(|e| e.into_inner());
            response.errors.append(&mut errors);
        }
        let response = attach_protocol_response(response, self.accumulator.as_ref());
        #[cfg(feature = "gateway")]
        let response = read_routing::enforce_minimum(response, &self.read);
        response
    }
}

/// Where a live root leaves what async-graphql keeps the errors of a
/// subscription's fields in. It adds them to the response of a query, but to
/// no frame of a subscription: the field would just be missing. That state
/// holds this request's data, so this one must not hold it as well.
struct FieldErrors(Weak<OnceLock<QueryEnv>>);

/// Have the frames of `ctx`, a live root, say which of their fields failed.
pub(crate) fn keep_field_errors(ctx: &ResolverContext<'_>) {
    let kept = ctx.data_opt::<FieldErrors>();
    if let Some(kept) = kept.and_then(|FieldErrors(kept)| kept.upgrade()) {
        // One subscription has one root and one state.
        let _ = kept.set(ctx.query_env.clone());
    }
}

pub(crate) enum MutationRefusal {
    Reloading,
    ClientUpdateRequired,
}

impl MutationRefusal {
    fn response(self) -> Response {
        let error = match self {
            Self::Reloading => ServerError::new(
                "application generation is reloading; mutation dispatch is unavailable",
                None,
            ),
            Self::ClientUpdateRequired => {
                let mut error = ServerError::new("client update required", None);
                let mut extensions = async_graphql::ErrorExtensionValues::default();
                extensions.set("code", "CLIENT_UPDATE_REQUIRED");
                error.extensions = Some(extensions);
                error
            }
        };
        Response::from_errors(vec![error])
    }
}

impl GraphqlEngine {
    /// Guard mutations before any resolver can dispatch, including when
    /// the command host runs in a separate process.
    pub(crate) fn mutation_refusal(
        &self,
        request: &mut Request,
        headers: Option<&axum::http::HeaderMap>,
    ) -> Option<MutationRefusal> {
        let open = self.inner.lifecycle.mutations_open();
        let contract = self.inner.client_contract.as_deref();
        if (open && contract.is_none())
            || selected_operation_type(request)
                != Some(async_graphql::parser::types::OperationType::Mutation)
        {
            return None;
        }
        if !open {
            return Some(MutationRefusal::Reloading);
        }
        let expected = contract?;
        let matches = match headers {
            Some(headers) => headers
                .get_all("x-distributed-contract")
                .iter()
                .eq([expected]),
            None => matches!(
                request.extensions.get("distributedContract"),
                Some(async_graphql::Value::String(id)) if id == expected
            ),
        };
        (!matches).then_some(MutationRefusal::ClientUpdateRequired)
    }

    pub async fn execute(&self, session: &Session, mut request: Request) -> Response {
        if let Some(reason) = self.mutation_refusal(&mut request, None) {
            return reason.response();
        }
        self.execute_admitted(session, request).await
    }

    /// [`Self::execute`] for a caller that has already asked
    /// [`Self::mutation_refusal`] and answered a refusal its own way.
    pub(crate) async fn execute_admitted(&self, session: &Session, request: Request) -> Response {
        #[cfg(feature = "gateway")]
        if delivery::action(&request).as_deref() == Some("validate") {
            return self.validate_delivery(session, request).await;
        }
        let Prepared {
            schema,
            request,
            after,
        } = match self.prepare(session, request, Mode::Ordinary) {
            Ok(prepared) => prepared,
            Err(response) => return response,
        };
        let start = std::time::Instant::now();
        after.finish_once(schema.execute(request).await, start)
    }

    /// Execute a GraphQL subscription document as a stream of responses.
    pub fn execute_stream(
        &self,
        session: &Session,
        mut request: Request,
    ) -> BoxStream<'static, async_graphql::Response> {
        if let Some(reason) = self.mutation_refusal(&mut request, None) {
            return stream::once(async move { reason.response() }).boxed();
        }
        let Prepared {
            schema,
            request,
            after,
        } = match self.prepare(session, request, Mode::Stream) {
            Ok(prepared) => prepared,
            Err(response) => return stream::once(async move { response }).boxed(),
        };
        schema
            .execute_stream(request)
            .map(move |response| after.finish(response))
            .boxed()
    }

    /// Everything the entry points do before execution: authorize, pick the
    /// schema, refuse multi-root causal reads, open the protocol accumulator
    /// and read routing, and attach the request data resolvers read.
    #[allow(
        clippy::result_large_err,
        reason = "the refusal is the response both callers return as-is"
    )]
    pub(super) fn prepare(
        &self,
        session: &Session,
        mut request: Request,
        mode: Mode,
    ) -> Result<Prepared, Response> {
        let authority = resolve_execution_authority(&self.inner, session, &request)
            .map_err(AuthorityRefusal::into_response)?;
        let privilege = authority.privilege_role.clone();
        let stream = matches!(mode, Mode::Stream);
        #[cfg(any(feature = "sqlite", feature = "postgres"))]
        if let Mode::Transaction(read) = mode {
            transaction::validate(&self.inner, &privilege, &mut request)?;
            request = request.data(read);
        }
        let introspection = self.inner.graphiql && is_pure_introspection_request(&mut request);
        let schema = if introspection {
            self.inner
                .graphiql_schemas
                .get(&privilege)
                .or_else(|| self.inner.schemas.get(&privilege))
        } else {
            self.inner.schemas.get(&privilege)
        };
        let schema = schema.cloned().ok_or_else(|| {
            Response::from_errors(vec![ServerError::new(
                format!("privilege pack `{privilege}` is not configured for GraphQL"),
                None,
            )])
        })?;
        if has_multiple_protocol_query_roots(&self.inner, &privilege, &mut request) {
            return Err(protocol_multi_root_error_response());
        }
        if selected_operation_type(&mut request) == Some(OperationType::Subscription)
            && single_root_field(&mut request).is_none()
        {
            return Err(bad_request("a subscription has exactly one root field"));
        }
        let accumulator = self
            .protocol_accumulator(&authority, session, &request)
            .map_err(ProtocolPreparationError::into_response)?;
        if is_for_another_session(&request, accumulator.as_ref()) {
            // Before any resolver, so a command neither runs nor is repeated. The
            // envelope tells the client whose session it is now.
            let refusal = refusal(
                "SESSION_CHANGED",
                "the request was prepared in another session, and nothing was executed",
            );
            return Err(attach_protocol_response(refusal, accumulator.as_ref()));
        }
        if let Some(accumulator) = &accumulator {
            let opened = if stream {
                accumulator.begin_stream().map_err(drop)
            } else {
                #[cfg(feature = "gateway")]
                let opened = self.enable_delivery_capture(session, &request, accumulator);
                #[cfg(not(feature = "gateway"))]
                let opened = Ok(());
                opened
            };
            opened.map_err(|()| protocol_internal_error_response())?;
        }
        if introspection {
            // The relaxed schema is defense-in-depth restricted even if a
            // future classifier or request extension behaves unexpectedly.
            request = request.only_introspection();
        }
        #[cfg(feature = "gateway")]
        let read = self
            .prepare_read(session, &request)
            .map_err(read_routing::delivery_error)?;
        #[cfg(feature = "gateway")]
        let mut request = request.data(read.clone());
        let root_field = metric_root_field(&mut request, self.inner.role_surfaces.get(&privilege));
        let field_errors = Arc::default();
        let mut request = request
            .data(FieldErrors(Arc::downgrade(&field_errors)))
            .data(session.clone())
            .data(authority)
            .data(Arc::clone(&self.inner));
        if let Some(accumulator) = &accumulator {
            request = request.data(accumulator.clone());
        }
        Ok(Prepared {
            schema,
            request,
            after: AfterExecution {
                accumulator,
                #[cfg(feature = "gateway")]
                read,
                root_field,
                field_errors,
            },
        })
    }

    pub(super) fn protocol_accumulator(
        &self,
        authority: &ExecutionAuthority,
        session: &Session,
        request: &Request,
    ) -> Result<Option<ProtocolResponseAccumulator>, ProtocolPreparationError> {
        let Some(runtime) = &self.inner.protocol else {
            return Ok(None);
        };
        let (surface_identity, surface_info, authorization_fingerprint, claim_keys) =
            select_protocol_surface(runtime, authority)?;
        let trusted_presets = surface_info
            .trusted_presets
            .iter()
            .map(|descriptor| {
                resolve_protocol_preset(session, descriptor)
                    .ok_or(ProtocolPreparationError::RequiredPreset)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let principal = request
            .data
            .get(&TypeId::of::<VerifiedPrincipal>())
            .and_then(|principal| principal.downcast_ref::<VerifiedPrincipal>());
        let principal_partition =
            principal.map(|principal| principal.partition_for_service(&runtime.service_id));
        let projection_principal = principal_partition
            .as_deref()
            .map(crate::command_ledger::PrincipalPartitionId::new)
            .transpose()
            .map_err(|_| ())?;
        let session_authorization_context = claim_keys
            .iter()
            .map(|key| (key.as_str(), session.get(key)))
            .collect::<Vec<_>>();

        #[derive(Serialize)]
        struct CacheScopeMaterial<'a> {
            domain: &'static str,
            version: u32,
            namespace: &'a str,
            service_id: &'a str,
            /// Privilege pack for this surface (not a primary identity role).
            privilege: &'a str,
            /// Full asserted role set for multi-role principals.
            asserted_roles: &'a [String],
            surface: &'a ClientSurfaceIdentity,
            schema_fingerprint: &'a str,
            protocol_fingerprint: &'a str,
            authorization_surface_fingerprint: &'a str,
            identity_mode: &'static str,
            verified_principal_partition: Option<&'a str>,
            session_authorization_context: Vec<(&'a str, Option<&'a str>)>,
            trusted_presets: &'a [DistributedTrustedPreset],
        }

        // Only session values that can affect authorization, or what a command does,
        // enter the HMAC: privilege pack, asserted roles, user, what the identity
        // gives every handler, and claim keys from privilege policies. Ambient headers
        // must not churn caches.
        let material = CacheScopeMaterial {
            domain: "distributed.graphql.cache-scope",
            version: 2,
            namespace: &runtime.namespace,
            service_id: &runtime.service_id,
            privilege: &authority.privilege_role,
            asserted_roles: &authority.asserted_roles,
            surface: &surface_identity,
            schema_fingerprint: &surface_info.schema_fingerprint,
            protocol_fingerprint: &surface_info.protocol_fingerprint,
            authorization_surface_fingerprint: authorization_fingerprint,
            identity_mode: self.inner.identity.config().label(),
            verified_principal_partition: principal_partition.as_deref(),
            session_authorization_context,
            trusted_presets: &trusted_presets,
        };
        let cache_scope = runtime
            .codec
            .issue(ProtocolTokenPurpose::CacheScope, &material)
            .map_err(|_| ())?;
        // Nothing of this changes with the user's rights, or with a deployment.
        let organization = session.get(ORG_ID_KEY).filter(|id| !id.is_empty());
        let tenant_claims = principal.map_or(&[][..], VerifiedPrincipal::tenant_partitions);
        let tenant = (organization.is_some() || !tenant_claims.is_empty())
            .then(|| {
                let material = (&runtime.service_id, organization, tenant_claims);
                runtime.codec.issue(ProtocolTokenPurpose::Tenant, &material)
            })
            .transpose()
            .map_err(|_| ())?;
        let envelope = DistributedEnvelopeV1::new(
            surface_info.schema_fingerprint.clone(),
            authorization_fingerprint.to_string(),
            cache_scope,
            // Generated artifacts submit this exact document. Hashing its
            // bytes matches manifest operation_hash and provides a useful
            // identity/drift fence without claiming APQ negotiation.
            Some(operation_fingerprint(&request.query)),
        )
        .with_user(session.user_id(), tenant)
        .with_trusted_presets(trusted_presets.clone());
        let accumulator = ProtocolResponseAccumulator::new(envelope, runtime.codec.clone());
        if let Some(principal_scope) = projection_principal {
            let visibility_surface = self
                .inner
                .role_surfaces
                .get(&authority.privilege_role)
                .cloned()
                .ok_or(())?;
            // Selected by the verified authority above; this exact immutable
            // export was validated when the engine's protocol surface was built.
            let export = surface_info.export.clone();
            let issued_at_unix_ms = crate::time::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| ())?
                .as_millis()
                .try_into()
                .map_err(|_| ())?;
            let projection_request =
                crate::graphql::projection_delta::runtime::ProtocolProjectionRequestSeed::new(
                    export,
                    Arc::clone(&runtime.projection_programs),
                    principal_scope,
                    authorization_fingerprint.to_string(),
                    trusted_presets,
                    issued_at_unix_ms,
                )
                .map_err(|_| ())?
                .with_visibility_surface(visibility_surface)
                .map_err(|_| ())?;
            accumulator
                .bind_projection_request(projection_request)
                .map_err(|_| ())?;
        }
        let scope = accumulator.token_scope().map_err(|_| ())?;
        accumulator
            .set_requested_live_resume(parse_requested_live_resume(request, scope))
            .map_err(|_| ())?;
        if asks_for_differences(request) {
            accumulator.ask_for_differences().map_err(|_| ())?;
        }
        Ok(Some(accumulator))
    }
}

fn selected_operation_type(request: &mut Request) -> Option<OperationType> {
    let name = request.operation_name.clone();
    let document = request.parsed_query().ok()?;
    selected_operation(document, name.as_deref()).map(|operation| operation.ty)
}

/// The `root_field` metric label: the schema name (not the client's alias) of
/// the selected operation's first root field, when the role's surface serves
/// it; `_` otherwise, so client-chosen text never becomes a label value.
pub(super) fn metric_root_field(request: &mut Request, surface: Option<&Arc<Surface>>) -> String {
    use async_graphql::parser::types::Selection;

    let name = request.operation_name.clone();
    let Some(surface) = surface else {
        return "_".to_owned();
    };
    let Ok(document) = request.parsed_query() else {
        return "_".to_owned();
    };
    let Some(field) = selected_operation(document, name.as_deref()).and_then(|operation| {
        operation
            .selection_set
            .node
            .items
            .iter()
            .find_map(|item| match &item.node {
                Selection::Field(field) => Some(field.node.name.node.as_str()),
                _ => None,
            })
    }) else {
        return "_".to_owned();
    };
    surface
        .query_fields
        .iter()
        .chain(&surface.subscription_fields)
        .map(|root| root.name.as_str())
        .chain(
            surface
                .commands
                .iter()
                .map(|command| command.field_name.as_str()),
        )
        .find(|root| *root == field)
        .map_or("_", |root| root)
        .to_owned()
}

#[cfg(test)]
mod lifecycle_request_tests {
    use super::selected_operation_type;
    use async_graphql::parser::types::OperationType;
    use async_graphql::Request;

    #[test]
    fn internal_protocol_preparation_errors_are_not_request_errors() {
        let response = super::ProtocolPreparationError::from(()).into_response();
        let expected = super::protocol_internal_error_response();
        assert_eq!(
            serde_json::to_value(response).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }

    #[test]
    fn selected_operation_type_fails_closed_for_ambiguous_documents() {
        let mut mutation = Request::new("mutation Write { __typename }");
        assert_eq!(
            selected_operation_type(&mut mutation),
            Some(OperationType::Mutation)
        );

        let mut selected = Request::new("query Read { __typename } mutation Write { __typename }")
            .operation_name("Write");
        assert_eq!(
            selected_operation_type(&mut selected),
            Some(OperationType::Mutation)
        );

        let mut ambiguous = Request::new("query Read { __typename } mutation Write { __typename }");
        assert_eq!(selected_operation_type(&mut ambiguous), None);
    }
}
