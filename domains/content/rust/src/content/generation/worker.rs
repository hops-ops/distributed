//! Pluggable generation-worker dispatch. Native hosts only: wasm32 cells
//! record job state and leave HTTP / Modal calls to the host.

#![cfg(not(target_arch = "wasm32"))]
#![allow(missing_docs)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use super::kind::PipelineKind;

/// Request a worker execute one generation attempt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchRequest {
    /// Job id.
    pub job_id: String,
    /// Pipeline kind.
    pub pipeline_kind: String,
    /// Worker name (`photo-to-3d-modal`, `voice-forge-modal`, `world-compiler`).
    pub worker: String,
    /// Input spec.
    pub input_spec: String,
    /// Attempt number.
    pub attempt: u32,
}

impl DispatchRequest {
    /// Request for `job_id` of `kind`.
    pub fn new(
        job_id: impl Into<String>,
        kind: PipelineKind,
        input_spec: impl Into<String>,
        attempt: u32,
    ) -> Self {
        Self {
            job_id: job_id.into(),
            pipeline_kind: kind.as_str().to_string(),
            worker: kind.worker().to_string(),
            input_spec: input_spec.into(),
            attempt,
        }
    }
}

/// Worker accepted the job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchReceipt {
    /// External run id to record on the job.
    pub external_run_id: String,
}

/// Worker dispatch failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerError {
    /// Human-readable reason.
    pub message: String,
    /// Transient failures may be retried.
    pub transient: bool,
}

impl WorkerError {
    /// Transient failure.
    pub fn transient(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            transient: true,
        }
    }

    /// Terminal failure.
    pub fn terminal(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            transient: false,
        }
    }
}

impl std::fmt::Display for WorkerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for WorkerError {}

/// Dispatch and cancel generation jobs on an external worker.
#[async_trait]
pub trait GenerationWorkerClient: Send + Sync {
    /// Start one attempt.
    async fn dispatch(&self, request: DispatchRequest) -> Result<DispatchReceipt, WorkerError>;
    /// Best-effort cancel of a run.
    async fn cancel(&self, external_run_id: &str) -> Result<(), WorkerError>;
}

/// Deterministic in-memory worker for tests.
#[derive(Clone, Default)]
pub struct InMemoryGenerationWorker {
    inner: Arc<Mutex<InMemoryState>>,
}

#[derive(Default)]
struct InMemoryState {
    next: u64,
    dispatched: Vec<DispatchRequest>,
    cancelled: Vec<String>,
    fail_next: u32,
    fail_terminal: bool,
    runs: HashMap<String, String>,
}

impl InMemoryGenerationWorker {
    /// Empty worker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Fail the next `n` dispatch calls with a transient error.
    pub fn fail_next_transient(&self, n: u32) {
        self.inner.lock().expect("worker lock").fail_next = n;
        self.inner.lock().expect("worker lock").fail_terminal = false;
    }

    /// Fail the next dispatch with a terminal error.
    pub fn fail_next_terminal(&self) {
        let mut state = self.inner.lock().expect("worker lock");
        state.fail_next = 1;
        state.fail_terminal = true;
    }

    /// Requests accepted so far.
    pub fn dispatched(&self) -> Vec<DispatchRequest> {
        self.inner.lock().expect("worker lock").dispatched.clone()
    }

    /// Run ids cancelled so far.
    pub fn cancelled(&self) -> Vec<String> {
        self.inner.lock().expect("worker lock").cancelled.clone()
    }
}

#[async_trait]
impl GenerationWorkerClient for InMemoryGenerationWorker {
    async fn dispatch(&self, request: DispatchRequest) -> Result<DispatchReceipt, WorkerError> {
        let mut state = self.inner.lock().expect("worker lock");
        if state.fail_next > 0 {
            state.fail_next -= 1;
            return if state.fail_terminal {
                Err(WorkerError::terminal("in-memory worker rejected the job"))
            } else {
                Err(WorkerError::transient("in-memory worker unavailable"))
            };
        }
        state.next += 1;
        let external_run_id = format!("mem-{}-{}", request.job_id, state.next);
        state
            .runs
            .insert(external_run_id.clone(), request.job_id.clone());
        state.dispatched.push(request);
        Ok(DispatchReceipt { external_run_id })
    }

    async fn cancel(&self, external_run_id: &str) -> Result<(), WorkerError> {
        let mut state = self.inner.lock().expect("worker lock");
        state.cancelled.push(external_run_id.to_string());
        state.runs.remove(external_run_id);
        Ok(())
    }
}

/// HTTP webhook / Modal job dispatch adapter.
#[derive(Clone)]
pub struct HttpGenerationWorker {
    webhook_url: String,
    token: Option<String>,
    client: reqwest::Client,
}

#[derive(Debug, Deserialize)]
struct WebhookReceipt {
    #[serde(default)]
    external_run_id: String,
    #[serde(default)]
    run_id: String,
    #[serde(default)]
    call_id: String,
}

impl HttpGenerationWorker {
    /// POST [`DispatchRequest`] as JSON to `webhook_url`.
    pub fn new(webhook_url: impl Into<String>) -> Self {
        Self {
            webhook_url: webhook_url.into(),
            token: None,
            client: reqwest::Client::new(),
        }
    }

    /// Bearer token sent as `Authorization`.
    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(token.into());
        self
    }

    /// Configured webhook URL.
    pub fn webhook_url(&self) -> &str {
        &self.webhook_url
    }
}

#[async_trait]
impl GenerationWorkerClient for HttpGenerationWorker {
    async fn dispatch(&self, request: DispatchRequest) -> Result<DispatchReceipt, WorkerError> {
        let mut builder = self.client.post(&self.webhook_url).json(&request);
        if let Some(token) = &self.token {
            builder = builder.bearer_auth(token);
        }
        let response = builder.send().await.map_err(|err| {
            WorkerError::transient(format!("generation webhook request failed: {err}"))
        })?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            let message = format!("generation webhook returned {status}: {body}");
            return if status.is_server_error() || status.as_u16() == 429 {
                Err(WorkerError::transient(message))
            } else {
                Err(WorkerError::terminal(message))
            };
        }
        let receipt: WebhookReceipt = response.json().await.map_err(|err| {
            WorkerError::terminal(format!("generation webhook returned invalid JSON: {err}"))
        })?;
        let external_run_id = [receipt.external_run_id, receipt.run_id, receipt.call_id]
            .into_iter()
            .find(|value| !value.trim().is_empty())
            .ok_or_else(|| WorkerError::terminal("generation webhook omitted a run id"))?;
        Ok(DispatchReceipt { external_run_id })
    }

    async fn cancel(&self, external_run_id: &str) -> Result<(), WorkerError> {
        let url = format!("{}/cancel", self.webhook_url.trim_end_matches('/'));
        let mut builder = self
            .client
            .post(url)
            .json(&serde_json::json!({ "external_run_id": external_run_id }));
        if let Some(token) = &self.token {
            builder = builder.bearer_auth(token);
        }
        let response = builder.send().await.map_err(|err| {
            WorkerError::transient(format!("generation cancel request failed: {err}"))
        })?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(WorkerError::transient(format!(
                "generation cancel returned {}",
                response.status()
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn in_memory_worker_is_deterministic_and_records_cancel() {
        let worker = InMemoryGenerationWorker::new();
        let request = DispatchRequest::new("job-1", PipelineKind::Avatar3D, "photo://hero", 1);
        let first = worker.dispatch(request.clone()).await.unwrap();
        assert_eq!(first.external_run_id, "mem-job-1-1");
        worker.cancel(&first.external_run_id).await.unwrap();
        assert_eq!(worker.cancelled(), vec!["mem-job-1-1"]);
        assert_eq!(worker.dispatched().len(), 1);
    }

    #[tokio::test]
    async fn in_memory_worker_can_fail_transiently_then_succeed() {
        let worker = InMemoryGenerationWorker::new();
        worker.fail_next_transient(1);
        let request = DispatchRequest::new("job-2", PipelineKind::VoiceAndFoley, "voice://a", 1);
        let err = worker.dispatch(request.clone()).await.unwrap_err();
        assert!(err.transient);
        let receipt = worker.dispatch(request).await.unwrap();
        assert_eq!(receipt.external_run_id, "mem-job-2-1");
    }

    #[test]
    fn http_adapter_keeps_the_webhook_url() {
        let worker = HttpGenerationWorker::new("https://example.test/modal").with_token("secret");
        assert_eq!(worker.webhook_url(), "https://example.test/modal");
    }
}
