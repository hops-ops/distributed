//! What a service's health check reports beyond "the process answers".
//!
//! A stopped projection degrades a service; it does not make it unhealthy.
//! Restarting the process does not repair a stopped projection (the stop is
//! durable in the projection store and survives the restart), so failing
//! liveness on it would only crash-loop the pod. The service also still
//! accepts commands and serves its other read models, so failing readiness
//! would take working capacity out of rotation. The report says `degraded`
//! instead, and names each stopped projection, so an operator sees it.

use std::time::Duration;

use super::{Service, StoppedProjection};

/// How long [`Service::health`] waits for the projection store. A health
/// endpoint must answer within its probe's timeout (one second by default
/// in Kubernetes) even when the store is slow, or a slow database would
/// fail the probe.
pub const HEALTH_PROJECTION_READ_TIMEOUT: Duration = Duration::from_millis(500);

/// The state a service's health check reports, from [`Service::health`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceHealth {
    /// The projections a terminal failure has stopped, one entry per
    /// stopped partition. `None` when the projection store did not answer
    /// within [`HEALTH_PROJECTION_READ_TIMEOUT`] or returned an error.
    pub stopped_projections: Option<Vec<StoppedProjection>>,
}

impl ServiceHealth {
    /// Whether the service runs with less than all of its function: a
    /// projection is stopped, or whether one is could not be read.
    pub fn is_degraded(&self) -> bool {
        !matches!(&self.stopped_projections, Some(stopped) if stopped.is_empty())
    }

    /// `"ok"`, or `"degraded"` when [`is_degraded`](Self::is_degraded).
    pub fn status(&self) -> &'static str {
        if self.is_degraded() {
            "degraded"
        } else {
            "ok"
        }
    }
}

impl Service {
    /// The service's health: which projections are stopped.
    ///
    /// It runs [`stopped_projections`](Self::stopped_projections): one
    /// indexed query per projector, which reads only stopped partitions, so
    /// it costs the same with one partition or a million. A store that does
    /// not answer within [`HEALTH_PROJECTION_READ_TIMEOUT`] makes the report
    /// degraded with the projections unknown, and is logged.
    pub async fn health(&self) -> ServiceHealth {
        let stopped_projections =
            match tokio::time::timeout(HEALTH_PROJECTION_READ_TIMEOUT, self.stopped_projections())
                .await
            {
                Ok(Ok(stopped)) => Some(stopped),
                Ok(Err(error)) => {
                    tracing::warn!(%error, "health could not read stopped projections");
                    None
                }
                Err(_) => {
                    tracing::warn!(
                        timeout_ms = HEALTH_PROJECTION_READ_TIMEOUT.as_millis() as u64,
                        "health timed out reading stopped projections"
                    );
                    None
                }
            };
        ServiceHealth {
            stopped_projections,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_projections_are_degraded() {
        let health = |stopped_projections| ServiceHealth {
            stopped_projections,
        };
        assert_eq!(health(Some(Vec::new())).status(), "ok");
        assert_eq!(health(None).status(), "degraded");
    }
}
