//! Stdio transport for local CLI / agent use.

use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::principal::McpPrincipal;
use crate::server::McpServer;
use crate::McpError;

impl McpServer {
    /// Serve newline-delimited JSON-RPC on stdin/stdout as `principal`.
    ///
    /// Local agents authenticate out of band: the process owner configures
    /// the principal, and every request runs as that caller.
    ///
    /// # Errors
    ///
    /// Stdio I/O failures.
    pub async fn serve_stdio(
        &self,
        principal: impl McpPrincipal + 'static,
    ) -> Result<(), McpError> {
        let principal: crate::SharedPrincipal = Arc::new(principal);
        let stdin = BufReader::new(tokio::io::stdin());
        let mut lines = stdin.lines();
        let mut stdout = tokio::io::stdout();
        while let Some(line) = lines
            .next_line()
            .await
            .map_err(|error| McpError::Failed(format!("stdio read: {error}")))?
        {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(response) = self
                .handle_bytes(Arc::clone(&principal), trimmed.as_bytes())
                .await
            {
                let mut encoded = serde_json::to_vec(&response)
                    .map_err(|error| McpError::Failed(format!("stdio encode: {error}")))?;
                encoded.push(b'\n');
                stdout
                    .write_all(&encoded)
                    .await
                    .map_err(|error| McpError::Failed(format!("stdio write: {error}")))?;
                stdout
                    .flush()
                    .await
                    .map_err(|error| McpError::Failed(format!("stdio flush: {error}")))?;
            }
        }
        Ok(())
    }
}
