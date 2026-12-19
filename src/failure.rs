//! Only classifications cross this boundary. In particular, neither Display
//! nor Debug on a framework error is a safe source of log fields.

use crate::microsvc::{CausalDispatchError, HandlerError};
use crate::telemetry::{causal_error_status, handler_error_status};

#[derive(Clone, Copy, serde::Serialize)]
pub(crate) struct Failure {
    pub(crate) component: &'static str,
    pub(crate) operation: &'static str,
    pub(crate) category: &'static str,
    pub(crate) action: &'static str,
    pub(crate) error_kind: &'static str,
    pub(crate) status: Option<u16>,
    pub(crate) attempt: Option<u32>,
}

impl Failure {
    pub(crate) fn new(
        component: &'static str,
        operation: &'static str,
        category: &'static str,
        action: &'static str,
        error_kind: &'static str,
    ) -> Self {
        Self {
            component,
            operation,
            category,
            action,
            error_kind,
            status: None,
            attempt: None,
        }
    }

    #[cfg(any(feature = "http", feature = "grpc"))]
    pub(crate) fn decode(component: &'static str) -> Self {
        Self {
            status: Some(400),
            ..Self::new(component, "decode", "bad_request", "return", "permanent")
        }
    }

    pub(crate) fn handler(error: &HandlerError) -> Self {
        Self {
            status: Some(error.status_code()),
            ..Self::new(
                "microsvc",
                "dispatch",
                handler_error_status(error),
                "return",
                error.transport_error_kind().as_str(),
            )
        }
    }

    pub(crate) fn causal(error: &CausalDispatchError) -> Self {
        if let CausalDispatchError::Handler(handler) = error {
            return Self::handler(handler);
        }
        let status = error.status_code();
        let kind = if matches!(
            error,
            CausalDispatchError::InProgress
                | CausalDispatchError::ConcurrentWrite
                | CausalDispatchError::RateLimited { .. }
        ) || status >= 500
        {
            "retryable"
        } else {
            "permanent"
        };
        Self {
            status: Some(status),
            ..Self::new(
                "microsvc",
                "dispatch",
                causal_error_status(error),
                "return",
                kind,
            )
        }
    }

    pub(crate) fn emit(self, service: Option<&str>) {
        macro_rules! event {
            ($level:ident) => {
                tracing::$level!(target:"distributed.failure",schema_version=1u64, service,
                    component=self.component, operation=self.operation, category=self.category,
                    action=self.action, error_kind=self.error_kind, status=self.status, attempt=self.attempt,
                    "distributed.failure")
            };
        }
        if self.status.is_some_and(|s| s < 500) || matches!(self.action, "release" | "retry") {
            event!(warn);
        } else {
            event!(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::logs::Logs;
    #[cfg(feature = "http")]
    #[tokio::test]
    async fn one_failure_per_rejected_http_command() {
        use crate::microsvc::{router, Service};
        use tower::ServiceExt as _;
        let app = router(std::sync::Arc::new(
            Service::new().named("orders").with_http_command_routes(),
        ));
        let req=axum::http::Request::post("/private-command")
            .header("content-type","application/json").header("x-user-id","private-user")
            .body(axum::body::Body::from(r#"{"commandId":"0190a000-0000-7000-8000-000000000001","input":{"password":"private-data"}}"#)).unwrap();
        let (res, logs) = common::logs::capture(app.oneshot(req)).await;
        assert!(res.unwrap().status().is_client_error());
        let events = logs.containing("distributed.failure");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].field("category"), Some("unknown_command"));
        assert!(!format!("{events:?}").contains("private"));
    }

    #[test]
    fn failure_records_exclude_error_text_and_classify_concurrency() {
        let logs = Logs::new();
        tracing::dispatcher::with_default(&logs.dispatch(), || {
            for error in [
                CausalDispatchError::Internal("postgres://secret".into()),
                CausalDispatchError::Handler(HandlerError::UnknownCommand("secret".into())),
                CausalDispatchError::ConcurrentWrite,
            ] {
                Failure::causal(&error).emit(Some("orders"));
            }
        });
        let events = logs.containing("distributed.failure");
        assert_eq!(events.len(), 3);
        assert!(!format!("{events:?}").contains("secret"));
        assert_eq!(events[1].field("category"), Some("unknown_command"));
        assert_eq!(events[1].field("error_kind"), Some("permanent"));
        assert_eq!(events[2].field("error_kind"), Some("retryable"));
        assert_eq!(events[2].field("status"), Some("503"));
    }
}
