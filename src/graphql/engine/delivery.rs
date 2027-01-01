use super::*;
use crate::gateway::{
    delivery::{OperationKey, OriginAdmission},
    graphql::{operation_kind, OperationKind},
};
use crate::graphql::compile::SqlPlan;
use crate::graphql::delivery::{self, GatewayCapture, PlanRecorder, VersionError};
use async_graphql::Value;

pub(crate) fn request_value(request: &Request) -> serde_json::Value {
    serde_json::json!({"query": request.query, "operationName":request.operation_name, "variables":request.variables, "extensions":request.extensions})
}
pub(crate) fn action(request: &Request) -> Option<String> {
    request
        .extensions
        .get("gatewayDelivery")
        .and_then(|value| serde_json::to_value(value).ok())
        .and_then(|value| value["action"].as_str().map(str::to_owned))
}
/// The gateway runs the request alone, and its caller is answered as with
/// delivery off. It is the answer also when the origin cannot validate now:
/// that is no error of the caller's, whose request may well succeed.
fn ineligible() -> Response {
    Response::new(Value::Null).extension(
        "gatewayDelivery",
        Value::from_json(serde_json::json!({"eligible":false})).expect("static JSON"),
    )
}
impl GraphqlEngine {
    pub(super) fn enable_delivery_capture(
        &self,
        session: &Session,
        request: &Request,
        accumulator: &ProtocolResponseAccumulator,
    ) -> Result<(), ()> {
        if action(request).as_deref() != Some("snapshot")
            || self
                .inner
                .gateway_versions
                .as_ref()
                .is_none_or(|store| !store.envelope_coverage())
        {
            return Ok(());
        }
        if operation_kind(&request.query, request.operation_name.as_deref())
            != Ok(OperationKind::Query)
        {
            return Err(());
        }
        let identity = self.delivery_identity(session, request).map_err(|_| ())?;
        let key = OperationKey::from_origin(&identity, &request_value(request)).map_err(|_| ())?;
        accumulator
            .enable_gateway(GatewayCapture {
                identity,
                key,
                validator: None,
            })
            .map_err(|_| ())
    }
    pub(super) async fn validate_delivery(&self, session: &Session, request: Request) -> Response {
        let live = match operation_kind(&request.query, request.operation_name.as_deref()) {
            Ok(OperationKind::Query) => false,
            Ok(OperationKind::Subscription) => true,
            _ => return ineligible(),
        };
        let Some(store) = &self.inner.gateway_versions else {
            return ineligible();
        };
        store.record_validation();
        let Some(runtime) = &self.inner.protocol else {
            return ineligible();
        };
        let identity = match self.delivery_identity(session, &request) {
            Ok(identity) => identity,
            Err(_) => return ineligible(),
        };
        let key = match OperationKey::from_origin(&identity, &request_value(&request)) {
            Ok(key) => key,
            Err(_) => return ineligible(),
        };
        // A client freshness context this origin cannot bind is not shared:
        // the gateway runs the request alone, and its execution answers this
        // caller with the same freshness error it gets with delivery off.
        if self.prepare_read(session, &request).is_err() {
            return ineligible();
        }
        let authority = match resolve_execution_authority(&self.inner, session, &request) {
            Ok(authority) => authority,
            Err(_) => return ineligible(),
        };
        let Some(schema) = self.inner.schemas.get(&authority.privilege_role) else {
            return ineligible();
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |value| value.as_secs());
        let expiry = request
            .data
            .get(&TypeId::of::<VerifiedPrincipal>())
            .and_then(|p| p.downcast_ref::<VerifiedPrincipal>())
            .and_then(VerifiedPrincipal::expires_at)
            .unwrap_or(now.saturating_add(if live { 3600 } else { 30 }));
        if expiry <= now {
            return ineligible();
        }
        let operation = operation_fingerprint(&request.query);
        let policy = store.policy(&request.query, request.operation_name.as_deref());
        let request = request
            .data(session.clone())
            .data(authority)
            .data(Arc::clone(&self.inner));
        let Some(plan) = self.plan(schema, request, live).await else {
            return ineligible();
        };
        if !store.covers(&plan.tables_touched) {
            return ineligible();
        }
        let versions = match store.current(&self.inner.pool, &plan.tables_touched).await {
            Ok(versions) => versions,
            Err(error) => {
                if let VersionError::Storage(_) = error {
                    tracing::warn!(%error, "no versions to share a request by; it runs alone");
                }
                return ineligible();
            }
        };
        let validator = match delivery::validator(&runtime.codec, &identity, &key, &versions) {
            Ok(validator) => validator,
            Err(_) => return ineligible(),
        };
        let admission = OriginAdmission {
            identity,
            key,
            operation,
            validator,
            validated_at: now,
            expires_at: expiry,
            policy,
        };
        Response::new(Value::Null).extension(
            "gatewayDelivery",
            Value::from_json(serde_json::json!({"eligible":true,"admission":admission}))
                .expect("serializable admission"),
        )
    }

    /// Compile the request's single root field without executing it.
    ///
    /// `request` already carries its session, execution authority and engine.
    /// Schema validation and the compiler's authorization run as for an
    /// execution; resolvers record their plan instead of running SQL. `None`
    /// when the operation is not exactly one root field compiling to one SQL
    /// statement (several roots, a cell read, a custom field, an invalid or
    /// unauthorized request).
    pub(crate) async fn plan(
        &self,
        schema: &async_graphql::dynamic::Schema,
        mut request: Request,
        live: bool,
    ) -> Option<Arc<SqlPlan>> {
        if request::single_root_field(&mut request).is_none() {
            return None;
        }
        let recorder = PlanRecorder::default();
        let request = request.data(recorder.clone());
        if live {
            // The stream's first item is the root resolver's outcome.
            let _ = schema.execute_stream(request).next().await;
        } else {
            let _ = schema.execute(request).await;
        }
        recorder.single()
    }
}

#[cfg(all(test, feature = "sqlite"))]
mod tests {
    use super::*;
    use crate::graphql::delivery::GatewayVersionStore;
    use crate::table::{PrimaryKey, TableColumn, TableKind, TableSchema};

    #[tokio::test]
    async fn what_cannot_be_validated_now_is_not_shared() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1);
        let pool = pool.connect("sqlite::memory:").await.unwrap();
        let create = "CREATE TABLE orders (id TEXT PRIMARY KEY)";
        sqlx::query(create).execute(&pool).await.unwrap();
        let tables = ["orders".to_owned()];
        let versions = GatewayVersionStore::install(&pool.clone().into(), "orders", tables).await;
        let orders = TableSchema {
            model_name: "Order".into(),
            table_name: "orders".into(),
            columns: vec![TableColumn {
                primary_key: true,
                ..TableColumn::new("id", "id", crate::table::ColumnType::Text)
            }],
            primary_key: PrimaryKey::new(["id"]),
            version_column: None,
            indexes: Vec::new(),
            relationships: Vec::new(),
            kind: TableKind::ReadModel,
        };
        let catalog = ReadModelCatalog::new("orders").table_schema(orders);
        let engine = GraphqlEngine::from_schema_catalog(&catalog, pool.clone())
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["user"])
            .grant_all("user")
            .protocol_token_key([7; 32])
            .gateway_versions(versions.unwrap())
            .build()
            .unwrap();
        let mut session = Session::new();
        session.set("x-user-id", "ada");
        session.set("x-roles", "user");
        let validate = async |expires_at| {
            let request = serde_json::json!({"query": "subscription { orders { id } }",
                "extensions": {"gatewayDelivery": {"action": "validate"}}});
            let request: Request = serde_json::from_value(request).unwrap();
            let who = |text: &str| text.to_owned();
            let ada = VerifiedPrincipal::oidc(
                who("issuer"),
                who("ada"),
                Vec::new(),
                Vec::new(),
                Some(expires_at),
            );
            let answer = engine.execute(&session, request.data(ada)).await;
            let answer = serde_json::to_value(answer).unwrap();
            assert!(answer.get("errors").is_none(), "{answer}");
            answer["extensions"]["gatewayDelivery"]["eligible"] == true
        };
        assert!(validate(u64::MAX).await);
        // The origin allows for a clock that is not exact, and still serves this.
        assert!(!validate(1).await, "the credential ended");
        pool.close().await;
        assert!(!validate(u64::MAX).await, "the versions cannot be read");
    }
}
