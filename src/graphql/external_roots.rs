//! Runtime GraphQL roots of [`ExternalReadSource`]s: queries and `@live`
//! subscriptions, executed by their [`ExternalReadExecutor`]s.
//!
//! Authorization is structural like every other root: a role's schema holds
//! only the roots its grant allows, and each request re-checks the root
//! against the role surface it runs under before the executor sees it.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_graphql::dynamic::{
    Field, FieldFuture, InputValue, Object, ResolverContext, Subscription, SubscriptionField,
    SubscriptionFieldFuture, TypeRef,
};
use async_graphql::Value;
use tokio::time::Instant;

use super::compile::{selection_from_field, SelectionNode};
use super::engine::{EngineInner, ExecutionAuthority};
use super::live_engine::Interest;
use super::protocol::{
    DistributedLiveMetadata, DistributedLiveMode, DistributedQuerySnapshot,
    ProtocolResponseAccumulator, RequestedLiveResume,
};
use super::schema::{client_error, execution_privilege};
use super::subscribe::{
    evidence_failed, names_a_table, response_hash, LiveFrame, LiveQueryStream, LiveRead,
    LiveResult, Record,
};
use super::surface::external::external_types;
use super::surface::{
    ExternalField, ExternalReadError, ExternalReadExecutor, ExternalReadResult, ExternalRoot,
    Surface,
};
use crate::microsvc::Session;
use crate::read_model::ReadModelChange;

fn type_ref(type_name: &str, nullable: bool) -> TypeRef {
    if nullable {
        TypeRef::named(type_name.to_string())
    } else {
        TypeRef::named_nn(type_name.to_string())
    }
}

fn result_type(root: &ExternalRoot) -> TypeRef {
    if root.list {
        TypeRef::named_nn_list_nn(root.type_name.clone())
    } else {
        TypeRef::named(root.type_name.clone())
    }
}

/// The object types the role's external roots return.
pub(crate) fn objects(surface: &Surface) -> Vec<Object> {
    external_types(&surface.external)
        .into_values()
        .map(|ty| {
            ty.fields
                .iter()
                .fold(Object::new(ty.name.clone()), |object, field| {
                    let name = field.name.clone();
                    object.field(Field::new(
                        field.name.clone(),
                        type_ref(&field.type_name, field.nullable),
                        move |ctx| {
                            let name = name.clone();
                            FieldFuture::new(async move {
                                Ok(ctx.parent_value.as_value().and_then(|value| match value {
                                    Value::Object(object) => object.get(name.as_str()).cloned(),
                                    _ => None,
                                }))
                            })
                        },
                    ))
                })
        })
        .collect()
}

fn with_arguments<F>(field: F, arguments: &[ExternalField], add: impl Fn(F, InputValue) -> F) -> F {
    arguments.iter().fold(field, |field, argument| {
        add(
            field,
            InputValue::new(
                argument.name.clone(),
                type_ref(&argument.type_name, argument.nullable),
            ),
        )
    })
}

/// Add every granted external query root of `surface`; returns how many.
pub(crate) fn add_query_roots(mut query: Object, surface: &Surface) -> (Object, usize) {
    let mut added = 0;
    for source in &surface.external {
        for root in source.roots() {
            added += 1;
            let key = (source.section().to_string(), source.name().to_string());
            let name = root.name.clone();
            let field = Field::new(root.name.clone(), result_type(&root), move |ctx| {
                let key = key.clone();
                let name = name.clone();
                FieldFuture::new(async move { resolve(&ctx, &key, &name).await })
            });
            query = query.field(with_arguments(field, &root.arguments, Field::argument));
        }
    }
    (query, added)
}

/// Add the `@live` subscription twins; returns how many were added.
pub(crate) fn add_subscription_roots(
    mut subscription: Subscription,
    surface: &Surface,
) -> (Subscription, usize) {
    let mut added = 0;
    for source in &surface.external {
        for root in source.roots().into_iter().filter(|root| root.live) {
            added += 1;
            let key = (source.section().to_string(), source.name().to_string());
            let name = root.name.clone();
            let field = SubscriptionField::new(root.name.clone(), result_type(&root), move |ctx| {
                let request = Request::from_context(&ctx, &key, &name);
                super::engine::keep_field_errors(&ctx);
                let selection = selection_from_field(ctx.field());
                SubscriptionFieldFuture::new(async move { request?.live(&selection) })
            });
            subscription = subscription.field(with_arguments(
                field,
                &root.arguments,
                SubscriptionField::argument,
            ));
        }
    }
    (subscription, added)
}

/// One authorized external read, with everything owned.
struct Request {
    inner: Arc<EngineInner>,
    executor: Arc<dyn ExternalReadExecutor>,
    role: String,
    key: (String, String),
    root: String,
    arguments: BTreeMap<String, serde_json::Value>,
    session: Session,
    protocol: Option<ProtocolResponseAccumulator>,
}

impl Request {
    fn from_context(
        ctx: &ResolverContext<'_>,
        key: &(String, String),
        root: &str,
    ) -> Result<Self, async_graphql::Error> {
        let inner = ctx
            .data_opt::<Arc<EngineInner>>()
            .cloned()
            .ok_or_else(|| async_graphql::Error::new("GraphqlEngine not in request data"))?;
        let session = ctx
            .data_opt::<Session>()
            .cloned()
            .unwrap_or_else(Session::new);
        let role = execution_privilege(ctx.data_opt::<ExecutionAuthority>())?;
        // Re-check the grant against the role surface the request runs under.
        let granted = inner.role_surfaces.get(&role).is_some_and(|surface| {
            surface.external.iter().any(|source| {
                source.section() == key.0
                    && source.name() == key.1
                    && source.roots().iter().any(|granted| granted.name == root)
            })
        });
        if !granted {
            return Err(client_error("FORBIDDEN", "root is not granted"));
        }
        let executor =
            inner.external_executors.get(key).cloned().ok_or_else(|| {
                client_error("INTERNAL", "external read source is not configured")
            })?;
        let arguments = ctx
            .args
            .iter()
            .map(|(name, value)| {
                value
                    .as_value()
                    .clone()
                    .into_json()
                    .map(|value| (name.to_string(), value))
                    .map_err(|_| client_error("BAD_REQUEST", format!("`{name}` is not JSON")))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            protocol: ctx.data_opt::<ProtocolResponseAccumulator>().cloned(),
            inner,
            executor,
            role,
            key: key.clone(),
            root: root.to_string(),
            arguments,
            session,
        })
    }

    async fn execute(&self) -> Result<ExternalReadResult, async_graphql::Error> {
        self.executor
            .execute(&self.root, &self.arguments, &self.session)
            .await
            .map_err(|error: ExternalReadError| client_error(error.code(), error.message))
    }

    /// An external result carries no record or index evidence: the protocol
    /// envelope marks it incomplete and, live, as snapshot mode.
    fn record_protocol(
        &self,
        scope: &serde_json::Value,
        live: bool,
    ) -> Result<(), async_graphql::Error> {
        let Some(protocol) = &self.protocol else {
            return Ok(());
        };
        let scope_token = protocol
            .bind_query_snapshot_scope(&serde_json::json!({
                "section": self.key.0,
                "source": self.key.1,
                "root": self.root,
                "scope": scope,
            }))
            .map_err(|_| evidence_failed())?;
        let snapshot = DistributedQuerySnapshot {
            scope_token,
            records_complete: false,
            indexes_comparable: false,
            records: Vec::new(),
            indexes: Vec::new(),
            observations: Vec::new(),
        };
        let live = live.then_some(DistributedLiveMetadata {
            mode: DistributedLiveMode::Snapshot,
            reset: true,
            cursors: Vec::new(),
            frame: None,
        });
        protocol
            .record_query_metadata(snapshot, live)
            .map_err(|_| evidence_failed())
    }
}

fn graphql_value(value: serde_json::Value) -> Result<Value, async_graphql::Error> {
    Value::from_json(value).map_err(|_| client_error("INTERNAL", "external result is not GraphQL"))
}

async fn resolve(
    ctx: &ResolverContext<'_>,
    key: &(String, String),
    root: &str,
) -> Result<Option<Value>, async_graphql::Error> {
    let request = Request::from_context(ctx, key, root)?;
    let result = request.execute().await?;
    request.record_protocol(&result.scope, false)?;
    Ok(match graphql_value(result.value)? {
        Value::Null => None,
        value => Some(value),
    })
}

impl Request {
    /// Follow this read live, sharing one producer with every subscriber
    /// whose read is identical: same role, root, arguments and session (the
    /// executor sees nothing else, so their results are the same).
    fn live(self, selection: &SelectionNode) -> LiveResult<LiveQueryStream> {
        if let Some(protocol) = &self.protocol {
            protocol.show(selection).map_err(|_| evidence_failed())?;
        }
        let key = ExternalKey {
            role: self.role.clone(),
            section: self.key.0.clone(),
            source: self.key.1.clone(),
            root: self.root.clone(),
            arguments: self.arguments.clone(),
            session: self
                .session
                .variables()
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
        };
        let inner = Arc::clone(&self.inner);
        let read = ExternalRead {
            executor: Arc::clone(&self.executor),
            root: self.root.clone(),
            arguments: self.arguments.clone(),
            session: self.session.clone(),
        };
        let record: Record<ExternalRead> =
            Box::new(move |scope, _| self.record_protocol(scope, true));
        Ok(inner.live.external.subscribe(
            &inner.change_hub,
            key,
            None,
            RequestedLiveResume::Absent,
            || read,
            record,
        ))
    }
}

/// What makes two external live subscriptions one read.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct ExternalKey {
    role: String,
    section: String,
    source: String,
    root: String,
    arguments: BTreeMap<String, serde_json::Value>,
    session: BTreeMap<String, String>,
}

/// An external root, re-executed live by its executor.
pub(crate) struct ExternalRead {
    executor: Arc<dyn ExternalReadExecutor>,
    root: String,
    arguments: BTreeMap<String, serde_json::Value>,
    session: Session,
}

impl LiveRead for ExternalRead {
    /// What was read (bound into the protocol scope token).
    type Meta = serde_json::Value;
    /// Its one token costs less than to look for it.
    type Issued = ();
    /// The change keys after which the read re-executes.
    type Held = Vec<String>;

    async fn execute(
        reads: &[(&Self, RequestedLiveResume)],
    ) -> LiveResult<(Vec<(LiveFrame<Self::Meta>, Self::Held)>, Duration)> {
        let started = Instant::now();
        let mut answers = Vec::with_capacity(reads.len());
        for (read, _resume) in reads {
            let result = read
                .executor
                .execute(&read.root, &read.arguments, &read.session)
                .await
                .map_err(|error: ExternalReadError| client_error(error.code(), error.message))?;
            let value = graphql_value(result.value)?;
            let frame = LiveFrame {
                hash: response_hash(&value),
                value,
                // An external result is snapshot mode: nothing to resume.
                next: RequestedLiveResume::Absent,
                meta: result.scope,
            };
            answers.push((frame, result.change_keys));
        }
        Ok((answers, started.elapsed()))
    }

    fn interest(&self, change_keys: &Self::Held) -> Interest {
        Interest::tables(change_keys)
    }

    fn touched_by(&self, change_keys: &Self::Held, change: &ReadModelChange) -> bool {
        names_a_table(change, change_keys)
    }
}
