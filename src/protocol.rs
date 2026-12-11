//! Wire literals, byte parsing, the deterministic payload generator and the
//! error-code mapping.
//!
//! Everything the HTTP layer puts on the wire is defined here so the literals of
//! `INTERFACE.md` §4–§5 and §15.1 live in one place and can be asserted without
//! a socket. The module has no transport dependency.

use serde::Serialize;

/// Protocol version carried by `X-Mapfi-Protocol` and the JSON bodies.
pub const PROTOCOL_VERSION: u32 = 1;

/// Smallest body `download` ever emits.
pub const MIN_BYTES: usize = 1_024;
/// Largest body `download` ever emits.
pub const MAX_BYTES: usize = 64 * 1024 * 1024;
/// Body size when `bytes` is absent.
pub const DEFAULT_BYTES: usize = 8 * 1024 * 1024;
/// Recommended warm-up burst advertised in `hello.limits`.
pub const WARMUP_BYTES: usize = 1024 * 1024;

/// xorshift64* seed; every request restarts from it.
pub const PAYLOAD_SEED: u64 = 0x9E37_79B9_7F4A_7C15;
/// xorshift64* multiplier.
pub const PAYLOAD_MUL: u64 = 0x2545_F491_4F6C_DD1D;

/// `bytes` values larger than this many digits do not match the contract regex.
pub const MAX_BYTES_DIGITS: usize = 10;

/// Chunk size used when streaming a download body.
pub const CHUNK_BYTES: usize = 64 * 1024;

/// Capabilities advertised by this binary, lexicographically sorted and never
/// including `upload`.
pub const CAPABILITIES: [&str; 2] = ["download", "ping"];

/// Message used for a `bytes` value that does not match `^[0-9]{1,10}$`.
pub const MSG_MALFORMED_BYTES: &str = "bytes must match ^[0-9]{1,10}$";
/// Message used when `bytes` appears more than once.
pub const MSG_DUPLICATE_BYTES: &str = "bytes must appear at most once";

/// Limits block of the `hello` response.
#[derive(Debug, Clone, Serialize)]
pub struct Limits {
    pub min_bytes: usize,
    pub max_bytes: usize,
    pub default_bytes: usize,
    pub warmup_bytes: usize,
}

impl Limits {
    /// The limits this binary advertises.
    pub const fn advertised() -> Self {
        Self {
            min_bytes: MIN_BYTES,
            max_bytes: MAX_BYTES,
            default_bytes: DEFAULT_BYTES,
            warmup_bytes: WARMUP_BYTES,
        }
    }
}

/// `GET /v1/hello` body.
#[derive(Debug, Clone, Serialize)]
pub struct HelloResponse {
    pub protocol: u32,
    pub server_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub capabilities: Vec<&'static str>,
    pub limits: Limits,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nic_mbps: Option<u32>,
    pub server_time_ms: i64,
}

/// `GET /v1/ping` body.
#[derive(Debug, Clone, Serialize)]
pub struct PingResponse {
    pub ok: bool,
    pub server_time_ms: i64,
}

/// Status/code pairs of `INTERFACE.md` §5.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    BadRequest,
    NotFound,
    MethodNotAllowed,
    /// Reserved by `INTERFACE.md` §5: this binary clamps instead of rejecting,
    /// so the pair exists only for the mapping and is never emitted.
    #[allow(dead_code)]
    PayloadTooLarge,
    UnsupportedVersion,
    Internal,
    Busy,
}

impl ErrorCode {
    /// The `code` string of the error envelope.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BadRequest => "bad_request",
            Self::NotFound => "not_found",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::PayloadTooLarge => "payload_too_large",
            Self::UnsupportedVersion => "unsupported_version",
            Self::Internal => "internal",
            Self::Busy => "busy",
        }
    }

    /// The HTTP status of the pair.
    pub const fn http_status(self) -> u16 {
        match self {
            Self::BadRequest => 400,
            Self::NotFound => 404,
            Self::MethodNotAllowed => 405,
            Self::PayloadTooLarge => 413,
            Self::UnsupportedVersion => 426,
            Self::Internal => 500,
            Self::Busy => 503,
        }
    }

    /// Closed message table; every string is short, ASCII and carries no path,
    /// stack trace, IP or client data.
    pub const fn message(self) -> &'static str {
        match self {
            Self::BadRequest => MSG_MALFORMED_BYTES,
            Self::NotFound => "not found",
            Self::MethodNotAllowed => "method not allowed",
            Self::PayloadTooLarge => "payload too large",
            Self::UnsupportedVersion => "unsupported protocol version",
            Self::Internal => "internal error",
            Self::Busy => "too many concurrent downloads",
        }
    }
}

/// Inner object of the error envelope.
#[derive(Debug, Clone, Serialize)]
pub struct ApiErrorBody {
    pub code: &'static str,
    pub message: &'static str,
    pub protocol: u32,
}

/// The one error envelope every non-2xx response carries.
#[derive(Debug, Clone, Serialize)]
pub struct ErrorResponse {
    pub error: ApiErrorBody,
}

impl ErrorResponse {
    /// Builds the envelope for a status/code pair with an explicit closed-table
    /// message.
    pub fn new(code: ErrorCode, message: &'static str) -> Self {
        Self {
            error: ApiErrorBody {
                code: code.as_str(),
                message,
                protocol: PROTOCOL_VERSION,
            },
        }
    }
}

/// Why a `bytes` query value was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BytesError {
    /// `bytes` appeared more than once.
    Duplicate,
    /// `bytes` did not match `^[0-9]{1,10}$`.
    Malformed,
}

impl BytesError {
    /// Envelope code for this rejection.
    pub const fn code(self) -> ErrorCode {
        ErrorCode::BadRequest
    }

    /// Envelope message for this rejection.
    pub const fn message(self) -> &'static str {
        match self {
            Self::Duplicate => MSG_DUPLICATE_BYTES,
            Self::Malformed => MSG_MALFORMED_BYTES,
        }
    }
}

/// Parses the raw query string of `/v1/download` in the contract's order:
/// absent → default, duplicate → `400`, regex mismatch → `400`, otherwise clamp.
/// Query keys other than `bytes` are ignored.
pub fn parse_bytes(query: Option<&str>) -> Result<usize, BytesError> {
    let Some(query) = query else {
        return Ok(DEFAULT_BYTES);
    };

    let mut value: Option<&str> = None;
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, raw) = match pair.split_once('=') {
            Some((key, value)) => (key, value),
            None => (pair, ""),
        };
        if key != "bytes" {
            continue;
        }
        if value.is_some() {
            return Err(BytesError::Duplicate);
        }
        value = Some(raw);
    }

    let Some(raw) = value else {
        return Ok(DEFAULT_BYTES);
    };
    if !is_decimal(raw) {
        return Err(BytesError::Malformed);
    }
    let parsed: u64 = raw.parse().map_err(|_| BytesError::Malformed)?;
    Ok((parsed as usize).clamp(MIN_BYTES, MAX_BYTES))
}

fn is_decimal(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= MAX_BYTES_DIGITS
        && raw.bytes().all(|byte| byte.is_ascii_digit())
}

/// xorshift64* state; one instance per request.
#[derive(Debug, Clone, Copy)]
pub struct PayloadGenerator {
    state: u64,
}

impl Default for PayloadGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl PayloadGenerator {
    /// A generator reset to the contract seed.
    pub fn new() -> Self {
        Self {
            state: PAYLOAD_SEED,
        }
    }

    /// One 64-bit step of the generator.
    pub fn next_u64(&mut self) -> u64 {
        let mut state = self.state;
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        self.state = state;
        state.wrapping_mul(PAYLOAD_MUL)
    }
}

/// Stream of the deterministic body in [`CHUNK_BYTES`] chunks.
#[derive(Debug, Clone)]
pub struct PayloadStream {
    generator: PayloadGenerator,
    remaining: usize,
}

impl PayloadStream {
    /// A stream that yields exactly `bytes` payload bytes in total.
    pub fn new(bytes: usize) -> Self {
        Self {
            generator: PayloadGenerator::new(),
            remaining: bytes,
        }
    }
}

impl Iterator for PayloadStream {
    type Item = Vec<u8>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let take = self.remaining.min(CHUNK_BYTES);
        let mut chunk = Vec::with_capacity(take);
        while chunk.len() < take {
            let word = self.generator.next_u64().to_le_bytes();
            let need = (take - chunk.len()).min(word.len());
            chunk.extend_from_slice(&word[..need]);
        }
        self.remaining -= take;
        Some(chunk)
    }
}

/// The full deterministic body of `bytes` bytes (seed reset, little-endian,
/// truncated to length).
///
/// The streaming path drives [`PayloadStream`]; this reference implementation is
/// the contract's `payload(n)` helper and the golden-vector oracle.
#[allow(dead_code)]
pub fn payload(bytes: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes);
    for chunk in PayloadStream::new(bytes) {
        out.extend_from_slice(&chunk);
    }
    out
}

#[cfg(test)]
mod tests {
    // Test names carry their Testing Plan row id verbatim (T-<row>), so the
    // convention is deliberate at this scope.
    #![allow(non_snake_case)]

    use super::*;
    use sha2::{Digest, Sha256};

    fn sha256_hex(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    #[test]
    fn test_T_download_exact_unit_golden_payloads() {
        assert_eq!(
            sha256_hex(&payload(16)),
            "adb3b5aefd00c0cf514656dfc4a42f0e59b245b7e9f59af6c237d0e1b76e7617"
        );
        assert_eq!(
            sha256_hex(&payload(MIN_BYTES)),
            "2c4419c3928dfa611bb704708ec327c7f940e147cd6326e76a76663b8db28e07"
        );
        assert_eq!(
            sha256_hex(&payload(DEFAULT_BYTES)),
            "52e635b324646a8e70a328efa85a66e9ba26bfb32022615e28748983c94cef67"
        );
    }

    #[test]
    fn test_T_download_reset_unit_stream_matches_full_payload() {
        for n in [1_usize, 7, 8, 9, MIN_BYTES, CHUNK_BYTES * 2 + 3] {
            let streamed: Vec<u8> = PayloadStream::new(n).flatten().collect();
            assert_eq!(streamed.len(), n);
            assert_eq!(streamed, payload(n));
        }
        let mut stream = PayloadStream::new(MIN_BYTES);
        let first = stream.next().expect("one chunk");
        assert_eq!(first.len(), MIN_BYTES);
        assert!(stream.next().is_none());
    }

    #[test]
    fn test_T_download_reject_unit_malformed_values() {
        for raw in ["", "abc", "-1", "1e6", "1.0", "99999999999", "1_0", "+5"] {
            let query = format!("bytes={raw}");
            assert_eq!(
                parse_bytes(Some(&query)),
                Err(BytesError::Malformed),
                "value {raw:?} must be rejected"
            );
        }
        assert_eq!(parse_bytes(Some("bytes")), Err(BytesError::Malformed));
    }

    #[test]
    fn test_T_download_dup_unit_duplicate_values() {
        assert_eq!(
            parse_bytes(Some("bytes=1024&bytes=1024")),
            Err(BytesError::Duplicate)
        );
        assert_eq!(
            parse_bytes(Some("bytes=1024&bytes=abc")),
            Err(BytesError::Duplicate)
        );
    }

    #[test]
    fn test_T_download_default_unit_absent_and_other_keys() {
        assert_eq!(parse_bytes(None), Ok(DEFAULT_BYTES));
        assert_eq!(parse_bytes(Some("")), Ok(DEFAULT_BYTES));
        assert_eq!(parse_bytes(Some("other=1&bytes=1024")), Ok(MIN_BYTES));
        assert_eq!(parse_bytes(Some("other=1")), Ok(DEFAULT_BYTES));
        assert_eq!(parse_bytes(Some("bytesx=1")), Ok(DEFAULT_BYTES));
    }

    #[test]
    fn test_T_download_clamp_unit_bounds() {
        assert_eq!(parse_bytes(Some("bytes=1")), Ok(MIN_BYTES));
        assert_eq!(parse_bytes(Some("bytes=0")), Ok(MIN_BYTES));
        assert_eq!(parse_bytes(Some("bytes=1023")), Ok(MIN_BYTES));
        assert_eq!(parse_bytes(Some("bytes=1024")), Ok(MIN_BYTES));
        assert_eq!(parse_bytes(Some("bytes=9999999999")), Ok(MAX_BYTES));
        assert_eq!(parse_bytes(Some("bytes=0000001024")), Ok(MIN_BYTES));
    }

    #[test]
    fn test_T_parse_order_unit_left_to_right() {
        // step 1: absent
        assert_eq!(parse_bytes(None), Ok(DEFAULT_BYTES));
        // step 2: duplicate is checked before the value is inspected
        assert_eq!(
            parse_bytes(Some("bytes=duplicate-me&bytes=1")),
            Err(BytesError::Duplicate)
        );
        // step 3: regex before parsing
        assert_eq!(
            parse_bytes(Some("bytes=99999999999")),
            Err(BytesError::Malformed)
        );
        // step 4: clamp, never reject an in-regex value
        assert_eq!(parse_bytes(Some("bytes=9999999999")), Ok(MAX_BYTES));
        // step 5: other keys ignored
        assert_eq!(parse_bytes(Some("bytes=1024&bytes_extra=1")), Ok(MIN_BYTES));
    }

    #[test]
    fn test_T_error_envelope_internal_unit() {
        let envelope = ErrorResponse::new(ErrorCode::Internal, ErrorCode::Internal.message());
        assert_eq!(envelope.error.code, "internal");
        assert_eq!(envelope.error.protocol, 1);
        let json = serde_json::to_value(&envelope).expect("serializes");
        assert_eq!(
            json,
            serde_json::json!({
                "error": {"code": "internal", "message": "internal error", "protocol": 1}
            })
        );
        assert_eq!(ErrorCode::Internal.http_status(), 500);
    }

    #[test]
    fn test_T_error_envelope_413_reserved() {
        assert_eq!(ErrorCode::PayloadTooLarge.http_status(), 413);
        assert_eq!(ErrorCode::PayloadTooLarge.as_str(), "payload_too_large");
    }

    #[test]
    fn test_T_error_message_unit_closed_table() {
        for code in [
            ErrorCode::BadRequest,
            ErrorCode::NotFound,
            ErrorCode::MethodNotAllowed,
            ErrorCode::PayloadTooLarge,
            ErrorCode::UnsupportedVersion,
            ErrorCode::Internal,
            ErrorCode::Busy,
        ] {
            let message = code.message();
            assert!(message.is_ascii(), "{message:?} must be ASCII");
            assert!(!message.is_empty() && message.len() <= 64);
            assert!(!message.contains('/'), "{message:?} must not carry a path");
            assert!(!message.contains("  "));
        }
        for message in [MSG_MALFORMED_BYTES, MSG_DUPLICATE_BYTES] {
            assert!(message.is_ascii());
            assert!(!message.contains('/'));
        }
    }

    #[test]
    fn test_T_error_echo_unit_envelope_protocol() {
        let envelope = ErrorResponse::new(ErrorCode::Busy, ErrorCode::Busy.message());
        assert_eq!(envelope.error.protocol, PROTOCOL_VERSION);
        let json = serde_json::to_string(&envelope).expect("serializes");
        assert!(json.starts_with(r#"{"error":{"code":"busy""#));
    }

    #[test]
    fn test_T_hello_fields_unit_capabilities_sorted() {
        let mut sorted = CAPABILITIES;
        sorted.sort_unstable();
        assert_eq!(sorted, CAPABILITIES);
        assert!(!CAPABILITIES.contains(&"upload"));
        assert_eq!(Limits::advertised().min_bytes, MIN_BYTES);
        assert_eq!(Limits::advertised().max_bytes, MAX_BYTES);
        assert_eq!(Limits::advertised().default_bytes, DEFAULT_BYTES);
        assert_eq!(Limits::advertised().warmup_bytes, WARMUP_BYTES);
    }

    #[test]
    fn test_T_hello_content_length_unit_optional_fields() {
        let hello = HelloResponse {
            protocol: PROTOCOL_VERSION,
            server_id: "0".repeat(32),
            name: None,
            capabilities: CAPABILITIES.to_vec(),
            limits: Limits::advertised(),
            nic_mbps: None,
            server_time_ms: 1,
        };
        let json = serde_json::to_value(&hello).expect("serializes");
        assert!(json.get("name").is_none(), "absent name is omitted");
        assert!(json.get("nic_mbps").is_none(), "absent nic_mbps is omitted");
        assert_eq!(json["protocol"], 1);
    }
}
