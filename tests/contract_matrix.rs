//! The server-side contract cases the existing suites do not assert, plus the
//! golden-vector wiring rows and the cross-OS matrix's workflow contract.
//!
//! `tests/conformance.rs` and `tests/selftest_discovery.rs` stay authoritative
//! for the cases they already drive; this binary adds the rows that were not
//! yet asserted — the `INTERFACE.md` §15.1/§15.2 goldens through the real
//! binary, the warm-up/limits and stream cases, the `all_ok` verdict of the
//! real `selftest` CLI, and the CI matrix rows. Every wiring case starts the
//! built `mapfi-server` binary and speaks HTTP/1.1 over a real socket; no
//! handler is called in-process.

// Test names carry their Testing Plan row id verbatim (T-<row>).
#![allow(non_snake_case)]

mod common;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use common::golden;

const BIN: &str = env!("CARGO_BIN_EXE_mapfi-server");
const PROTOCOL_HEADER: &str = "x-mapfi-protocol";
const JSON_TYPE: &str = "application/json; charset=utf-8";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------- temp dirs

struct TempTree {
    path: PathBuf,
}

impl TempTree {
    fn new(tag: &str) -> Self {
        let unique = format!(
            "mapfi-contract-{tag}-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

impl std::ops::Deref for TempTree {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

// ------------------------------------------------------------ server fixture

struct Server {
    child: Child,
    stderr: Option<BufReader<ChildStderr>>,
    addr: SocketAddr,
    startup: String,
    _home: TempTree,
}

fn base_command(home: &Path) -> Command {
    let mut command = Command::new(BIN);
    command.env_clear();
    command.env("HOME", home);
    command.env("XDG_CONFIG_HOME", home.join("xdg"));
    // Keep the coverage profile destination so the instrumented child process
    // writes its own profile; without it the run silently loses coverage.
    if let Ok(profile) = std::env::var("LLVM_PROFILE_FILE") {
        command.env("LLVM_PROFILE_FILE", profile);
    }
    command.stdin(Stdio::null());
    command
}

fn run_cli(args: &[&str], env: &[(&str, &str)], home: &Path) -> std::process::Output {
    let mut command = base_command(home);
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in env {
        command.env(key, value);
    }
    command.output().expect("run mapfi-server")
}

fn start_server(home: TempTree, env: &[(&str, &str)]) -> Server {
    let config = home.join("config.toml");
    let mut command = base_command(&home);
    command
        .arg("serve")
        .arg("--config")
        .arg(&config)
        .arg("--port")
        .arg("0")
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    for (key, value) in env {
        command.env(key, value);
    }
    let mut child = command.spawn().expect("spawn mapfi-server serve");
    let stderr = child.stderr.take().expect("stderr piped");
    let mut reader = BufReader::new(stderr);

    let mut captured = String::new();
    let startup = loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).expect("read startup line");
        if read == 0 {
            panic!("server exited before reporting its listener: {captured}");
        }
        captured.push_str(&line);
        if line.contains("listening on ") {
            break line;
        }
        assert!(
            captured.len() < 4096,
            "no startup line within the first lines: {captured}"
        );
    };
    let marker = "listening on ";
    let index = startup
        .find(marker)
        .expect("the startup line carries the bound address");
    let addr = startup[index + marker.len()..]
        .trim()
        .parse()
        .expect("the startup line carries ip:port");

    Server {
        child,
        stderr: Some(reader),
        addr,
        startup,
        _home: home,
    }
}

impl Server {
    fn loopback(&self) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), self.addr.port())
    }

    fn connect(&self) -> Conn {
        Conn::connect(self.loopback())
    }

    fn stop(&mut self) -> String {
        terminate(&mut self.child);
        let mut rest = String::new();
        if let Some(mut reader) = self.stderr.take() {
            let _ = reader.read_to_string(&mut rest);
        }
        format!("{}{rest}", self.startup)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        terminate(&mut self.child);
    }
}

/// Stops a serving child the way an operator would: SIGINT drains and exits 0.
#[cfg(unix)]
fn terminate(child: &mut Child) {
    let pid = child.id() as libc::pid_t;
    // SAFETY: the pid belongs to the child this test spawned and the call has
    // no memory-safety preconditions.
    unsafe {
        libc::kill(pid, libc::SIGINT);
    }
    let _ = child.wait();
}

#[cfg(not(unix))]
fn terminate(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

// --------------------------------------------------------------- raw client

struct Response {
    status: u16,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl Response {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).expect("JSON body")
    }
}

struct Conn {
    reader: BufReader<TcpStream>,
}

impl Conn {
    fn connect(addr: SocketAddr) -> Self {
        let stream = TcpStream::connect(addr).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(120)))
            .expect("read timeout");
        Self {
            reader: BufReader::new(stream),
        }
    }

    fn send(&mut self, method: &str, path: &str) {
        let request =
            format!("{method} {path} HTTP/1.1\r\nHost: mapfi.test\r\nX-Mapfi-Protocol: 1\r\n\r\n");
        self.reader
            .get_mut()
            .write_all(request.as_bytes())
            .expect("write request");
    }

    fn read_head(&mut self) -> Response {
        let mut line = String::new();
        self.reader.read_line(&mut line).expect("read status line");
        assert!(
            line.starts_with("HTTP/1.1 "),
            "expected a status line, got {line:?}"
        );
        let status: u16 = line
            .split(' ')
            .nth(1)
            .expect("status code")
            .parse()
            .expect("numeric status");
        let mut headers = BTreeMap::new();
        loop {
            let mut header = String::new();
            self.reader
                .read_line(&mut header)
                .expect("read header line");
            let text = header.trim_end();
            if text.is_empty() {
                break;
            }
            if let Some((name, value)) = text.split_once(':') {
                headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
            }
        }
        Response {
            status,
            headers,
            body: Vec::new(),
        }
    }

    fn read_response(&mut self) -> Response {
        let mut response = self.read_head();
        let length = response
            .header("content-length")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        let mut body = vec![0_u8; length];
        self.reader.read_exact(&mut body).expect("read body");
        response.body = body;
        response
    }

    fn get(&mut self, path: &str) -> Response {
        self.send("GET", path);
        self.read_response()
    }
}

// ----------------------------------------------------------- workflow file

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_repo_file(relative: &str) -> String {
    let path = manifest_dir().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// One job of `.github/workflows/ci.yml`, from its two-space `  name:` line to
/// the next job header.
fn job<'a>(workflow: &'a str, name: &str) -> &'a str {
    let header = format!("  {name}:");
    let mut offset = 0_usize;
    let mut start = None;
    for line in workflow.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == header {
            start = Some(offset);
            break;
        }
        offset += line.len();
    }
    let start = start.unwrap_or_else(|| panic!("the workflow defines the {name} job"));
    let body = &workflow[start..];
    let mut offset = 0_usize;
    let mut end = body.len();
    for (index, line) in body.split_inclusive('\n').enumerate() {
        if index > 0 {
            let trimmed = line.trim_end_matches(['\r', '\n']);
            let is_job_header = trimmed.starts_with("  ")
                && !trimmed.starts_with("   ")
                && !trimmed.starts_with("  #")
                && trimmed.ends_with(':');
            if is_job_header {
                end = offset;
                break;
            }
        }
        offset += line.len();
    }
    &body[..end]
}

// --------------------------------------------------------------- golden rows

#[test]
fn test_T_golden_payload() {
    // T-golden-payload: the §15.1 rows at or above `min_bytes`, downloaded from
    // the real binary. The 16-byte row is generator-level only (the wire clamps
    // it to 1 KiB) and is asserted by `src/protocol.rs`'s unit test.
    let mut server = start_server(TempTree::new("golden-payload"), &[]);
    let mut conn = server.connect();
    for case in golden::golden_payload_cases()
        .iter()
        .filter(|(_, length, _)| *length >= golden::GOLDEN_MIN_BYTES)
    {
        let path = format!("/v1/download?bytes={}", case.1);
        let download = conn.get(&path);
        assert_eq!(download.status, 200, "{path}");
        assert_eq!(
            download.header("content-length"),
            Some(case.1.to_string().as_str()),
            "{path} declares its payload length"
        );
        let comparison = golden::expand_case(case);
        assert_eq!(
            golden::compare_body(&comparison, &download.body),
            Ok(()),
            "the {} byte body matches the §15.1 vector",
            case.1
        );
    }
    let _ = server.stop();
}

#[test]
fn test_T_golden_json() {
    // T-golden-json: the §15.2 canonical hello and error bodies plus the §15.3
    // unknown-path case, against a temp config; `server_time_ms` is the only
    // masked field and the protocol header is echoed on success and on errors.
    let home = TempTree::new("golden-json");
    let env = [
        ("MAPFI_SERVER_ID", golden::GOLDEN_SERVER_ID),
        ("MAPFI_NAME", golden::GOLDEN_NAME),
        ("MAPFI_NIC_MBPS", "1000"),
    ];
    let mut server = start_server(home, &env);
    let mut conn = server.connect();
    let (hello_golden, error_golden) = golden::golden_hello_error();

    let hello = conn.get("/v1/hello");
    assert_eq!(hello.status, 200);
    assert_eq!(hello.header("content-type"), Some(JSON_TYPE));
    assert_eq!(hello.header(PROTOCOL_HEADER), Some("1"));
    assert_eq!(
        hello.header("content-length"),
        Some(hello.body.len().to_string().as_str()),
        "the declared length is the emitted length"
    );
    assert_eq!(
        hello.body.len(),
        258,
        "the canonical hello is the 258-byte §4.1 body"
    );
    assert_eq!(
        golden::compare_hello(hello_golden, &hello.body),
        Ok(()),
        "the hello body matches §15.2 up to server_time_ms"
    );
    let value = hello.json();
    assert_eq!(value["protocol"], serde_json::json!(1));
    assert_eq!(
        value["capabilities"],
        serde_json::json!(["download", "ping"]),
        "capabilities are the sorted v1 set"
    );
    assert_eq!(value["nic_mbps"], serde_json::json!(1000));
    assert_eq!(
        value["limits"]["warmup_bytes"],
        serde_json::json!(golden::GOLDEN_WARMUP_BYTES)
    );

    // The bad_request envelope is the §15.2 error literal, field order included.
    let bad = conn.get("/v1/download?bytes=abc");
    assert_eq!(bad.status, 400);
    assert_eq!(bad.header(PROTOCOL_HEADER), Some("1"));
    assert_eq!(
        golden::compare_exact_json(error_golden, &bad.body),
        Ok(()),
        "the error body matches the §15.2 literal"
    );
    assert_eq!(
        bad.body,
        golden::GOLDEN_ERROR_JSON.as_bytes(),
        "the envelope is emitted in the published order"
    );

    // The §15.3 unknown-path case, and no new endpoint is accepted: the
    // reserved `upload` path stays unknown on every method.
    let unknown = conn.get("/v1/nope");
    assert_eq!(unknown.status, 404);
    assert_eq!(
        unknown.json()["error"]["code"],
        serde_json::json!("not_found")
    );
    assert_eq!(unknown.header(PROTOCOL_HEADER), Some("1"));
    for method in ["GET", "POST"] {
        conn.send(method, "/v1/upload");
        let upload = conn.read_response();
        assert_eq!(upload.status, 404, "{method} /v1/upload stays unknown");
        assert_eq!(
            upload.json()["error"]["code"],
            serde_json::json!("not_found")
        );
    }
    let _ = server.stop();
}

#[test]
fn test_T_warmup_streams() {
    // T-warmup-streams: §15.3 T-19, T-20 and the server half of T-24.
    // `warmup_bytes` lives inside `limits`; `nic_mbps` is a separate top-level
    // informational field, not a limit.
    let mut server = start_server(
        TempTree::new("warmup-streams"),
        &[("MAPFI_NIC_MBPS", "1000")],
    );
    let mut conn = server.connect();

    let hello = conn.get("/v1/hello").json();
    assert_eq!(
        hello["limits"]["warmup_bytes"],
        serde_json::json!(golden::GOLDEN_WARMUP_BYTES),
        "the warm-up size is advertised inside limits"
    );
    assert_eq!(
        hello["nic_mbps"],
        serde_json::json!(1000),
        "nic_mbps is advertised at the top level"
    );
    assert!(
        hello["limits"].get("nic_mbps").is_none(),
        "nic_mbps is not a limit"
    );

    // T-20: a 1 MiB warm-up then the measured 8 MiB download, one connection.
    let warmup = conn.get("/v1/download?bytes=1048576");
    assert_eq!(warmup.status, 200, "the warm-up download succeeds");
    assert_eq!(warmup.body.len(), golden::GOLDEN_WARMUP_BYTES);
    let measured = conn.get("/v1/download?bytes=8388608");
    assert_eq!(measured.status, 200, "the measured download succeeds");
    let measured_case = golden::expand_case(
        golden::golden_payload_cases()
            .iter()
            .find(|(_, length, _)| *length == golden::GOLDEN_DEFAULT_BYTES)
            .expect("the 8 MiB row"),
    );
    assert_eq!(golden::compare_body(&measured_case, &measured.body), Ok(()));

    // T-24 (server half): four concurrent downloads are accepted.
    let mut accepted = Vec::new();
    for index in 0..4 {
        let mut download = server.connect();
        download.send("GET", "/v1/download?bytes=67108864");
        let head = download.read_head();
        assert_eq!(head.status, 200, "download {index} is accepted");
        accepted.push(download);
    }
    drop(accepted);
    let _ = server.stop();
}

#[test]
fn test_T_wiring_binary() {
    // T-wiring-binary: every wiring case is driven through the real binary and
    // a real socket, and `selftest` is invoked as a CLI, never in-process.
    let mut server = start_server(TempTree::new("wiring-binary"), &[]);
    assert_ne!(server.addr.port(), 0, "the binary reports its bound port");
    assert!(
        server.startup.contains("listening on 0.0.0.0:"),
        "startup line: {}",
        server.startup
    );
    let mut conn = server.connect();
    assert_eq!(conn.get("/v1/hello").status, 200);
    assert_eq!(conn.get("/v1/ping").status, 200);
    let download = conn.get("/v1/download?bytes=1024");
    assert_eq!(download.status, 200);
    assert_eq!(download.body.len(), golden::GOLDEN_MIN_BYTES);

    let home = TempTree::new("wiring-selftest");
    let output = run_cli(&["selftest"], &[], &home);
    assert!(
        output.status.success(),
        "selftest exits 0; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is one JSON object");
    assert_eq!(report["protocol"], serde_json::json!(1));
    assert_eq!(report["ok"], serde_json::json!(true));
    assert_eq!(report["all_ok"], serde_json::json!(true));
    let _ = server.stop();
}

#[test]
fn test_T_upstream_wiring() {
    // T-upstream-wiring: the real `selftest` report consumes the protocol-core
    // probes and the mDNS discovery state (no stub), and its `all_ok` field is
    // exactly the report-level verdict recomputed from the checks.
    let home = TempTree::new("upstream-wiring");
    let output = run_cli(
        &["selftest"],
        &[
            ("MAPFI_SERVER_ID", golden::GOLDEN_SERVER_ID),
            ("MAPFI_NAME", golden::GOLDEN_NAME),
        ],
        &home,
    );
    assert!(
        output.status.success(),
        "selftest exits 0; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is one JSON object");
    let checks = report["checks"].as_array().expect("checks array");

    // The protocol-core probes ran for real: hello, ping and both downloads.
    for name in [
        "hello.status",
        "hello.headers",
        "hello.fields",
        "ping.status",
        "ping.fields",
        "download.status",
        "download.headers",
        "download.length",
        "download.hash",
        "download.hash-1k",
        "txt",
    ] {
        let check = checks
            .iter()
            .find(|check| check["name"] == serde_json::json!(name))
            .unwrap_or_else(|| panic!("the {name} check is reported"));
        assert_eq!(check["ok"], serde_json::json!(true), "check {name}");
    }

    // The mDNS upstream state is one of its two real outcomes, never a stub.
    let discovery = checks
        .iter()
        .find(|check| check["name"] == serde_json::json!("discovery"))
        .expect("the discovery entry is reported");
    let detail = discovery["detail"].as_str().expect("detail is a string");
    assert!(
        detail.is_empty() || detail.starts_with("degraded:"),
        "discovery reports its observed state: {detail:?}"
    );
    assert_eq!(discovery["ok"], serde_json::json!(true));

    // `all_ok` restates the verdict: every check ok and discovery present/ok.
    let all_checks_ok = checks
        .iter()
        .all(|check| check["ok"] == serde_json::json!(true));
    let discovery_ok = discovery["ok"] == serde_json::json!(true);
    let recomputed = all_checks_ok && discovery_ok;
    assert_eq!(
        report["all_ok"],
        serde_json::json!(recomputed),
        "all_ok is recomputed from the checks"
    );
    assert_eq!(report["all_ok"], report["ok"], "the two verdicts agree");
    assert_eq!(report["ok"], serde_json::json!(true));
}

// ------------------------------------------------------------- CI matrix rows

#[test]
fn test_T_ci_tier1() {
    // T-ci-tier1: one unmodified tree, the rule's gates, the golden fixtures,
    // the real-socket record assertion and all-ok on every Tier-1 target.
    let workflow = read_repo_file(".github/workflows/ci.yml");
    let tier1 = job(&workflow, "tier1");

    assert!(tier1.contains("fail-fast: false"));
    for target in [
        "x86_64-unknown-linux-gnu",
        "x86_64-unknown-linux-musl",
        "aarch64-unknown-linux-gnu",
        "x86_64-apple-darwin",
        "aarch64-apple-darwin",
        "x86_64-pc-windows-msvc",
    ] {
        assert!(tier1.contains(target), "Tier-1 includes {target}");
    }
    assert!(
        !tier1.contains("continue-on-error"),
        "no Tier-1 target may fail without failing the matrix"
    );
    for gate in [
        "cargo fetch --locked",
        "cargo clippy --workspace --all-targets --all-features -- -D warnings",
        "cargo fmt --all -- --check",
        "cargo check --workspace --all-targets --all-features --locked",
        "cargo test --workspace --locked --quiet",
        "cargo llvm-cov --workspace --locked --json --output-path coverage.json --fail-under-lines 80",
    ] {
        assert!(tier1.contains(gate), "Tier-1 runs the gate: {gate}");
    }
    // The same fixture everywhere: the whole suite, no test-name filter and no
    // skip path, so the golden vectors and the record assertion run on each OS.
    assert!(tier1.contains("cargo test --workspace --locked --quiet"));
    for filter in ["--test ", "--exact", "--skip", "--ignored"] {
        assert!(
            !tier1.contains(filter),
            "Tier-1 selects no subset of the suite ({filter})"
        );
    }
    assert!(
        tier1.contains("MAPFI_REQUIRE_MDNS"),
        "the record assertion fails rather than skips when the group is unavailable"
    );
    // Real-socket smoke on loopback plus the CLI selftest and the all-ok verdict.
    assert!(tier1.contains("curl"));
    assert!(tier1.contains("x-mapfi-protocol: 1"));
    assert!(tier1.contains("127.0.0.1"), "the smoke uses loopback HTTP");
    assert!(tier1.contains("\"$bin\" selftest"));
    assert!(tier1.contains("report.get(\"all_ok\") is True"));
    // One source tree: a single checkout and the same shell on every OS.
    assert_eq!(
        tier1.matches("uses: actions/checkout@v4").count(),
        1,
        "one checkout feeds the whole matrix"
    );
    assert!(tier1.contains("shell: bash"));
}

#[test]
fn test_T_ci_tier2() {
    // T-ci-tier2: the BSD jobs are best effort and still attempt build, unit
    // tests and the restricted start.
    let workflow = read_repo_file(".github/workflows/ci.yml");
    let tier2 = job(&workflow, "tier2");

    assert!(
        tier2.contains("continue-on-error: true"),
        "a Tier-2 failure cannot fail the matrix"
    );
    for target in [
        "x86_64-unknown-freebsd",
        "x86_64-unknown-netbsd",
        "x86_64-unknown-openbsd",
    ] {
        assert!(tier2.contains(target), "Tier-2 includes {target}");
    }
    assert!(tier2.contains("cross build --workspace --locked"));
    assert!(tier2.contains("cross test --workspace --locked"));
    assert!(tier2.contains("sock.bind((\"0.0.0.0\", 5353))"));
    assert!(
        !tier2.contains("setsockopt") && !tier2.contains("set_reuse"),
        "the holder binds without SO_REUSEADDR/SO_REUSEPORT"
    );
    let holder = tier2
        .find("sock.bind((\"0.0.0.0\", 5353))")
        .expect("the restricted start holds UDP 5353");
    let server = tier2
        .find("serve --port 0")
        .expect("the restricted start launches the binary");
    assert!(holder < server, "UDP 5353 is held before the binary starts");
    assert!(tier2.contains("discovery[\"detail\"].startswith(\"degraded:\")"));
    assert!(tier2.contains("report[\"ok\"] is True"));
}

#[test]
fn test_T_ci_restricted_host() {
    // T-ci-restricted-host: a plain bind on 0.0.0.0:5353 without the reuse
    // options, before the binary starts; the binary stays up serving HTTP and
    // the selftest discovery entry reports degraded.
    let workflow = read_repo_file(".github/workflows/ci.yml");
    let restricted = job(&workflow, "restricted-host");

    assert!(restricted.contains("runs-on: ubuntu-22.04"));
    assert!(restricted.contains("sock.bind((\"0.0.0.0\", 5353))"));
    assert!(
        !restricted.contains("setsockopt") && !restricted.contains("set_reuse"),
        "the holder binds without SO_REUSEADDR/SO_REUSEPORT"
    );
    let holder = restricted
        .find("sock.bind((\"0.0.0.0\", 5353))")
        .expect("UDP 5353 is held");
    let server = restricted
        .find("\"$bin\" serve --port 0")
        .expect("the binary is started");
    assert!(holder < server, "the port is held before the binary starts");

    // The binary is still alive and answering HTTP while the port is held.
    assert!(restricted.contains("curl"));
    assert!(restricted.contains("kill -0 \"$server\""));
    assert!(restricted.contains("\"$bin\" selftest"));
    // And its discovery entry is a passing, degraded entry.
    assert!(restricted.contains("discovery[\"ok\"] is True"));
    assert!(restricted.contains("discovery[\"detail\"].startswith(\"degraded:\")"));
    assert!(restricted.contains("report[\"ok\"] is True"));
}

#[test]
fn test_T_ci_win_smoke() {
    // T-ci-win-smoke: the Windows x86_64 smoke uses loopback HTTP and the CLI
    // selftest with no firewall rule and no elevation.
    let workflow = read_repo_file(".github/workflows/ci.yml");
    let windows = job(&workflow, "windows-smoke");

    assert!(windows.contains("runs-on: windows-2022"));
    assert!(
        windows.contains("shell: bash"),
        "the gates run under Git Bash"
    );
    assert!(
        windows.contains("127.0.0.1"),
        "the smoke uses loopback HTTP"
    );
    assert!(windows.contains("x-mapfi-protocol: 1"));
    assert!(windows.contains("\"$bin\" selftest"));
    assert!(windows.contains("report.get(\"all_ok\") is True"));
    assert!(windows.contains("report[\"ok\"] is True"));
    for forbidden in ["netsh", "advfirewall", "New-NetFirewallRule", "runas"] {
        assert!(
            !windows.contains(forbidden),
            "the Windows smoke creates no firewall rule and needs no elevation ({forbidden})"
        );
    }
}

#[test]
fn test_T_rust_gates() {
    // T-rust-gates: the workflow runs the rule's own gate commands, and the
    // committed manifest is the one they assume.
    let workflow = read_repo_file(".github/workflows/ci.yml");
    for gate in [
        "env-verify",
        "cargo fetch --locked",
        "cargo clippy --workspace --all-targets --all-features -- -D warnings",
        "cargo fmt --all -- --check",
        "cargo check --workspace --all-targets --all-features --locked",
        "cargo test --workspace --locked --quiet",
        "cargo llvm-cov --workspace --locked --json --output-path coverage.json --fail-under-lines 80",
    ] {
        assert!(workflow.contains(gate), "the workflow runs {gate}");
    }

    let manifest = read_repo_file("Cargo.toml");
    assert!(manifest.contains("edition = \"2021\""));
    assert!(manifest.contains("rust-version = \"1.85\""));
    assert!(manifest.contains("name = \"mapfi-server\""));
    let lockfile = read_repo_file("Cargo.lock");
    assert!(
        lockfile.contains("name = \"mapfi-server\""),
        "Cargo.lock covers the crate for the --locked gates"
    );
}

#[test]
fn test_T_coverage() {
    // T-coverage: the coverage gate is the rule's, over the same workspace-wide
    // fixture run, with the rule's overall and per-file floors.
    let workflow = read_repo_file(".github/workflows/ci.yml");
    assert!(workflow.contains("--fail-under-lines 80"));
    assert!(workflow.contains("THRESHOLD = 70.0"));
    assert!(workflow.contains("--output-path coverage.json"));
    // One fixture: coverage runs the whole workspace suite, not a subset.
    assert!(workflow.contains("cargo llvm-cov --workspace --locked --json"));
    for subset in ["cargo llvm-cov --test ", "cargo llvm-cov --lib"] {
        assert!(
            !workflow.contains(subset),
            "coverage feeds from the same fixture run ({subset})"
        );
    }
    // The rule's gitignore patterns keep the report and profiles out of the tree.
    let gitignore = read_repo_file(".gitignore");
    for pattern in ["/target/", "coverage.json", "*.profraw"] {
        assert!(gitignore.contains(pattern), ".gitignore covers {pattern}");
    }
}
