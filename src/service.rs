//! `ProbeService` implementation: the three endpoint payloads and the monotonic
//! time source. No transport types appear here.

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::config::Config;
use crate::protocol::{
    parse_bytes, BytesError, ErrorCode, HelloResponse, Limits, PayloadStream, PingResponse,
    CAPABILITIES, PROTOCOL_VERSION,
};

/// What the HTTP layer needs from the protocol core.
pub trait ProbeService: Send + Sync {
    /// Body of `GET /v1/hello`.
    fn hello(&self) -> HelloResponse;
    /// Body of `GET /v1/ping`.
    fn ping(&self) -> PingResponse;
    /// Resolves `bytes` and yields the deterministic body.
    fn download(&self, query: Option<&str>) -> Result<Download, (ErrorCode, &'static str)>;
    /// Non-decreasing wall-clock milliseconds for the running process.
    fn now_ms(&self) -> i64;
}

/// One resolved download request.
#[derive(Debug)]
pub struct Download {
    /// Body length in bytes.
    pub bytes: usize,
    /// The deterministic body, chunk by chunk, reseeded for this request.
    pub chunks: PayloadStream,
}

/// The in-process implementation built from resolved config.
#[derive(Debug)]
pub struct LocalService {
    server_id: String,
    name: String,
    nic_mbps: Option<u32>,
    started: Instant,
    base_ms: i64,
    last_ms: AtomicI64,
}

impl LocalService {
    /// Builds the service from the resolved configuration.
    pub fn new(config: &Config) -> Self {
        let base_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis() as i64)
            .unwrap_or(0);
        Self {
            server_id: config.server_id.clone(),
            name: config.name.clone(),
            nic_mbps: config.nic_mbps,
            started: Instant::now(),
            base_ms,
            last_ms: AtomicI64::new(base_ms),
        }
    }
}

impl ProbeService for LocalService {
    fn hello(&self) -> HelloResponse {
        HelloResponse {
            protocol: PROTOCOL_VERSION,
            server_id: self.server_id.clone(),
            name: Some(self.name.clone()),
            capabilities: CAPABILITIES.to_vec(),
            limits: Limits::advertised(),
            nic_mbps: self.nic_mbps,
            server_time_ms: self.now_ms(),
        }
    }

    fn ping(&self) -> PingResponse {
        PingResponse {
            ok: true,
            server_time_ms: self.now_ms(),
        }
    }

    fn download(&self, query: Option<&str>) -> Result<Download, (ErrorCode, &'static str)> {
        match parse_bytes(query) {
            Ok(bytes) => Ok(Download {
                bytes,
                chunks: PayloadStream::new(bytes),
            }),
            Err(error) => Err(decode_bytes_error(error)),
        }
    }

    fn now_ms(&self) -> i64 {
        let elapsed = self.started.elapsed().as_millis() as i64;
        let candidate = self.base_ms.saturating_add(elapsed);
        let previous = self.last_ms.fetch_max(candidate, Ordering::Relaxed);
        previous.max(candidate)
    }
}

fn decode_bytes_error(error: BytesError) -> (ErrorCode, &'static str) {
    (error.code(), error.message())
}

#[cfg(test)]
mod tests {
    // Test names carry their Testing Plan row id verbatim (T-<row>), so the
    // convention is deliberate at this scope.
    #![allow(non_snake_case)]

    use super::*;
    use crate::protocol::{DEFAULT_BYTES, MAX_BYTES, MIN_BYTES};

    fn config() -> Config {
        Config {
            port: 0,
            server_id: "0123456789abcdef0123456789abcdef".to_string(),
            name: "Test Server".to_string(),
            nic_mbps: Some(1000),
        }
    }

    #[test]
    fn test_T_hello_fields_unit_service_body() {
        let service = LocalService::new(&config());
        let hello = service.hello();
        assert_eq!(hello.protocol, PROTOCOL_VERSION);
        assert_eq!(hello.server_id, "0123456789abcdef0123456789abcdef");
        assert_eq!(hello.name.as_deref(), Some("Test Server"));
        assert_eq!(hello.capabilities, vec!["download", "ping"]);
        assert_eq!(hello.limits.min_bytes, MIN_BYTES);
        assert_eq!(hello.limits.max_bytes, MAX_BYTES);
        assert_eq!(hello.limits.default_bytes, DEFAULT_BYTES);
        assert_eq!(hello.nic_mbps, Some(1000));
    }

    #[test]
    fn test_T_ping_unit_monotonic() {
        let service = LocalService::new(&config());
        let first = service.ping();
        let second = service.ping();
        let third = service.ping();
        assert!(first.ok && second.ok && third.ok);
        assert!(first.server_time_ms <= second.server_time_ms);
        assert!(second.server_time_ms <= third.server_time_ms);
        assert!(service.now_ms() >= third.server_time_ms);
    }

    #[test]
    fn test_T_download_default_unit_service_download() {
        let service = LocalService::new(&config());
        let download = service.download(None).expect("default download");
        assert_eq!(download.bytes, DEFAULT_BYTES);
        let total: usize = download.chunks.flatten().count();
        assert_eq!(total, DEFAULT_BYTES);
    }

    #[test]
    fn test_T_download_reject_unit_service_error_mapping() {
        let service = LocalService::new(&config());
        let error = service
            .download(Some("bytes=abc"))
            .expect_err("malformed bytes rejected");
        assert_eq!(error.0, ErrorCode::BadRequest);
        assert_eq!(error.1, crate::protocol::MSG_MALFORMED_BYTES);
        let duplicate = service
            .download(Some("bytes=1024&bytes=1024"))
            .expect_err("duplicate bytes rejected");
        assert_eq!(duplicate.1, crate::protocol::MSG_DUPLICATE_BYTES);
    }
}
