//! The shared golden fixture: `INTERFACE.md` §15.1 payload rows and the §15.2
//! canonical hello/error JSON.
//!
//! # Why the values are transcribed
//!
//! This package has no library target, so an integration test cannot import the
//! generator or the response structs from `src/`; integration-test files also
//! cannot import one another. The values below are therefore the published
//! contract itself, and `T-golden-provenance` binds every one of them back to
//! the literal that `INTERFACE.md` §15 publishes, so a drift in either
//! direction fails.
//!
//! # Dead-code allowance
//!
//! The module is compiled into every test binary that declares `mod common;`,
//! and each binary uses a different subset of the fixture (the golden-vector
//! binary checks the fixture, the contract binary drives bytes and JSON with
//! it); the entries unused by one binary are used by the other.

#![allow(dead_code)]

use serde_json::Value;
use sha2::{Digest, Sha256};

/// Protocol version frozen by the contract (`INTERFACE.md` §7, §15.4).
pub const GOLDEN_PROTOCOL: u32 = 1;
/// `server_id` of the §15.2 hello golden and of the §15.2 TXT strings.
pub const GOLDEN_SERVER_ID: &str = "4f3a9c8e1d214a3bb1f0d2e6c7a59b01";
/// Display name of the §15.2 hello golden and TXT strings.
pub const GOLDEN_NAME: &str = "Study NUC";
/// Informational NIC speed of the §15.2 hello golden.
pub const GOLDEN_NIC_MBPS: u32 = 1000;
/// `limits.min_bytes` of `INTERFACE.md` §4.1.
pub const GOLDEN_MIN_BYTES: usize = 1024;
/// `limits.max_bytes` of `INTERFACE.md` §4.1.
pub const GOLDEN_MAX_BYTES: usize = 67_108_864;
/// `limits.default_bytes` of `INTERFACE.md` §4.1.
pub const GOLDEN_DEFAULT_BYTES: usize = 8_388_608;
/// `limits.warmup_bytes` of `INTERFACE.md` §4.1 and §6.2.
pub const GOLDEN_WARMUP_BYTES: usize = 1_048_576;

/// §15.2 canonical `hello` body, exactly as published.
pub const GOLDEN_HELLO_JSON: &str = "{\"protocol\":1,\"server_id\":\"4f3a9c8e1d214a3bb1f0d2e6c7a59b01\",\"name\":\"Study NUC\",\"capabilities\":[\"download\",\"ping\"],\"limits\":{\"min_bytes\":1024,\"max_bytes\":67108864,\"default_bytes\":8388608,\"warmup_bytes\":1048576},\"nic_mbps\":1000,\"server_time_ms\":1733445600123}";

/// §15.2 canonical `error` envelope, exactly as published.
pub const GOLDEN_ERROR_JSON: &str = "{\"error\":{\"code\":\"bad_request\",\"message\":\"bytes must match ^[0-9]{1,10}$\",\"protocol\":1}}";

/// §15.2 TXT strings, in the order they must appear on the wire.
pub const GOLDEN_TXT: [&str; 4] = [
    "v=1",
    "id=4f3a9c8e1d214a3bb1f0d2e6c7a59b01",
    "proto=http/1.1",
    "name=Study NUC",
];

/// §15.1 rows as `(first bytes hex, payload length, SHA-256 of full body)`.
const PAYLOAD_CASES: [(&str, usize, &str); 3] = [
    (
        "7a48219ae2b3830d679dfef1794cc454",
        16,
        "adb3b5aefd00c0cf514656dfc4a42f0e59b245b7e9f59af6c237d0e1b76e7617",
    ),
    (
        "7a48219ae2b3830d679dfef1794cc454780e7a0042f345a87947798a870b6e7d",
        1024,
        "2c4419c3928dfa611bb704708ec327c7f940e147cd6326e76a76663b8db28e07",
    ),
    (
        "7a48219ae2b3830d679dfef1794cc454780e7a0042f345a87947798a870b6e7d",
        8_388_608,
        "52e635b324646a8e70a328efa85a66e9ba26bfb32022615e28748983c94cef67",
    ),
];

/// The §15.1 payload rows, compactly: opening bytes hex, payload length and
/// full-body SHA-256. The 16-byte row is the generator-level vector; the rows
/// at or above `min_bytes` are the ones reachable through the binary.
pub fn golden_payload_cases() -> &'static [(&'static str, usize, &'static str)] {
    &PAYLOAD_CASES
}

/// The §15.2 canonical bodies: `(hello, error)`.
pub fn golden_hello_error() -> (&'static str, &'static str) {
    (GOLDEN_HELLO_JSON, GOLDEN_ERROR_JSON)
}

/// One compact §15.1 row expanded to its comparison form: the expected opening
/// bytes, the payload length and the full-body digest. Expanding a row decodes
/// the published opening hex and never generates payload bytes, so no assertion
/// reimplements the generator under test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    pub opening: Vec<u8>,
    pub length: usize,
    pub sha256: String,
}

/// Expands a compact fixture row into the comparison form.
///
/// # Panics
///
/// Panics only when the compiled-in fixture itself carries non-hex opening bytes
/// — a programmer error in this module, unreachable from test input.
pub fn expand_case(case: &(&'static str, usize, &'static str)) -> Comparison {
    Comparison {
        opening: hex::decode(case.0).expect("the fixture opening bytes are hex"),
        length: case.1,
        sha256: case.2.to_string(),
    }
}

/// SHA-256 of `bytes` as lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Compares one body with an expanded vector: length first, then the opening
/// bytes, then the full-body digest. Returns the first difference as text.
pub fn compare_body(expected: &Comparison, body: &[u8]) -> Result<(), String> {
    if body.len() != expected.length {
        return Err(format!(
            "payload length {} does not equal the golden {}",
            body.len(),
            expected.length
        ));
    }
    let opening = &body[..expected.opening.len().min(body.len())];
    if opening != expected.opening.as_slice() {
        return Err(format!(
            "opening bytes {} do not equal the golden {}",
            hex::encode(opening),
            hex::encode(&expected.opening)
        ));
    }
    let digest = sha256_hex(body);
    if digest != expected.sha256 {
        return Err(format!(
            "full-body sha256 {digest} does not equal the golden {}",
            expected.sha256
        ));
    }
    Ok(())
}

/// Compares a parsed JSON body with a golden literal: same value, ignoring
/// whitespace as `INTERFACE.md` §15.2 allows for canonical compact JSON.
pub fn compare_exact_json(golden: &str, actual: &[u8]) -> Result<(), String> {
    let expected: Value =
        serde_json::from_str(golden).map_err(|error| format!("golden JSON: {error}"))?;
    let observed: Value = serde_json::from_slice(actual)
        .map_err(|error| format!("observed body is not JSON: {error}"))?;
    if expected != observed {
        return Err(format!(
            "observed JSON {observed} does not equal the golden {expected}"
        ));
    }
    Ok(())
}

/// Compares a `hello` body with the §15.2 golden. `server_time_ms` is the only
/// masked field; every other field — and the emitted field order — must match
/// the golden byte for byte.
pub fn compare_hello(golden: &str, actual: &[u8]) -> Result<(), String> {
    let expected: Value =
        serde_json::from_str(golden).map_err(|error| format!("golden hello: {error}"))?;
    let observed: Value = serde_json::from_slice(actual)
        .map_err(|error| format!("observed hello is not JSON: {error}"))?;
    let expected = expected
        .as_object()
        .ok_or_else(|| "golden hello is not an object".to_string())?;
    let observed_map = observed
        .as_object()
        .ok_or_else(|| "observed hello is not an object".to_string())?;

    let expected_keys: Vec<&String> = expected.keys().collect();
    let observed_keys: Vec<&String> = observed_map.keys().collect();
    if expected_keys != observed_keys {
        return Err(format!(
            "hello fields {observed_keys:?} do not equal the golden {expected_keys:?}"
        ));
    }
    for (key, value) in expected {
        if key == "server_time_ms" {
            if !observed_map[key].is_i64() {
                return Err("hello.server_time_ms is not an integer".to_string());
            }
            continue;
        }
        if observed_map[key] != *value {
            return Err(format!(
                "hello.{key} is {} not the golden {value}",
                observed_map[key]
            ));
        }
    }

    // The published body is the canonical compact form in the declared field
    // order; assert the emitted bytes match it up to the masked value.
    let marker = "\"server_time_ms\":";
    let prefix_end = golden
        .find(marker)
        .ok_or_else(|| "golden hello carries no server_time_ms".to_string())?;
    if !actual.starts_with(golden[..prefix_end].as_bytes()) {
        return Err("hello bytes differ from the golden before server_time_ms".to_string());
    }
    let golden_tail = &golden[prefix_end + marker.len()..];
    let golden_digits = golden_tail.trim_end_matches('}').len();
    let observed_tail = &actual[prefix_end + marker.len()..];
    let digits_end = observed_tail
        .iter()
        .position(|byte| *byte == b'}')
        .ok_or_else(|| "observed hello does not terminate server_time_ms".to_string())?;
    let digits = &observed_tail[..digits_end];
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return Err("observed server_time_ms is not an unsigned integer".to_string());
    }
    if observed_tail[digits_end..] != *golden_tail[golden_digits..].as_bytes() {
        return Err("hello bytes differ from the golden after server_time_ms".to_string());
    }
    Ok(())
}
