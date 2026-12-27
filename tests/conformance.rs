//! Wire conformance tests: every row of `implementation.md`'s Testing Plan is
//! exercised against the real `mapfi-server` binary.
//!
//! Each test names the row it implements (`T-<row>` → `test_T_<row>`). Servers
//! are spawned with an isolated `HOME`, an OS-assigned port and a fresh config,
//! so tests are independent and run in parallel. No test sleeps or asserts on
//! wall-clock time.

// Test names carry their Testing Plan row id verbatim (T-<row>).
#![allow(non_snake_case)]

#[path = "common/process.rs"]
mod process;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

const BIN: &str = env!("CARGO_BIN_EXE_mapfi-server");
const JSON_TYPE: &str = "application/json; charset=utf-8";
const PROTOCOL_HEADER: &str = "x-mapfi-protocol";
const GOLDEN_1K: &str = "2c4419c3928dfa611bb704708ec327c7f940e147cd6326e76a76663b8db28e07";
const GOLDEN_8M: &str = "52e635b324646a8e70a328efa85a66e9ba26bfb32022615e28748983c94cef67";
const MIN_BYTES: usize = 1024;
const MAX_BYTES: usize = 64 * 1024 * 1024;
const DEFAULT_BYTES: usize = 8 * 1024 * 1024;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------- temp dirs

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let unique = format!(
            "mapfi-server-test-{tag}-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

// ------------------------------------------------------------ server fixture

struct Live {
    child: Child,
    stderr: Option<BufReader<ChildStderr>>,
    addr: SocketAddr,
    startup: String,
    _home: TempDir,
}

fn base_command(home: &Path) -> Command {
    let mut command = Command::new(BIN);
    process::isolate(&mut command);
    command.env("HOME", home);
    command.env("XDG_CONFIG_HOME", home.join("xdg"));
    // Windows takes its default config folder from the system, not from the
    // environment, so the tests would share the real one.
    #[cfg(windows)]
    command.env("MAPFI_CONFIG", home.join("config.toml"));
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

fn start_serve(home: TempDir, args: &[&str], env: &[(&str, &str)]) -> Live {
    let mut command = base_command(&home);
    command
        .arg("serve")
        .args(args)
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

    let addr = parse_startup_address(&startup);
    Live {
        child,
        stderr: Some(reader),
        addr,
        startup,
        _home: home,
    }
}

fn parse_startup_address(line: &str) -> SocketAddr {
    let marker = "listening on ";
    let index = line
        .find(marker)
        .expect("startup line carries the bound address");
    line[index + marker.len()..]
        .trim()
        .parse()
        .expect("startup line carries ip:port")
}

impl Live {
    fn loopback(&self) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), self.addr.port())
    }

    fn connect(&self) -> Conn {
        Conn::connect(self.loopback())
    }

    /// Stops the process and returns every stderr byte it wrote.
    fn stop(&mut self) -> String {
        process::stop(&mut self.child);
        let mut rest = String::new();
        if let Some(mut reader) = self.stderr.take() {
            let _ = reader.read_to_string(&mut rest);
        }
        format!("{}{}", self.startup, rest)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        process::stop(&mut self.child);
    }
}

// --------------------------------------------------------------- raw client

struct Http {
    status: u16,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl Http {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).expect("JSON body")
    }

    fn digest(&self) -> String {
        hex::encode(Sha256::digest(&self.body))
    }
}

struct Conn {
    reader: BufReader<TcpStream>,
}

impl Conn {
    fn connect(addr: SocketAddr) -> Self {
        let stream = TcpStream::connect(addr).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(60)))
            .expect("read timeout");
        Self {
            reader: BufReader::new(stream),
        }
    }

    fn send(&mut self, method: &str, path: &str, extra: &[(&str, &str)], protocol: bool) {
        let mut request = format!("{method} {path} HTTP/1.1\r\nHost: mapfi.test\r\n");
        let overridden = extra
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("x-mapfi-protocol"));
        if protocol && !overridden {
            request.push_str("X-Mapfi-Protocol: 1\r\n");
        }
        for (name, value) in extra {
            request.push_str(name);
            request.push_str(": ");
            request.push_str(value);
            request.push_str("\r\n");
        }
        request.push_str("\r\n");
        self.reader
            .get_mut()
            .write_all(request.as_bytes())
            .expect("write request");
    }

    fn read_head(&mut self) -> Http {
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
        Http {
            status,
            headers,
            body: Vec::new(),
        }
    }

    fn read_response(&mut self) -> Http {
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

    fn request(&mut self, method: &str, path: &str) -> Http {
        self.send(method, path, &[], true);
        self.read_response()
    }

    fn request_with(&mut self, method: &str, path: &str, extra: &[(&str, &str)]) -> Http {
        self.send(method, path, extra, true);
        self.read_response()
    }

    fn request_without_protocol(&mut self, path: &str) -> Http {
        self.send("GET", path, &[], false);
        self.read_response()
    }

    fn head(&mut self, path: &str) -> Http {
        self.send("HEAD", path, &[], true);
        self.read_head()
    }
}

// ------------------------------------------------------------------ helpers

fn server_id_of(response: &Http) -> String {
    response
        .json()
        .get("server_id")
        .and_then(|value| value.as_str())
        .expect("hello carries server_id")
        .to_string()
}

fn is_server_id(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn free_ports(count: usize) -> Vec<u16> {
    let mut held = Vec::new();
    let mut ports = Vec::new();
    for _ in 0..count {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind probe");
        ports.push(listener.local_addr().expect("probe address").port());
        held.push(listener);
    }
    drop(held);
    ports
}

fn non_empty_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .collect()
}

fn assert_one_short_ascii_line(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr).to_string();
    let lines = non_empty_lines(&text);
    assert_eq!(lines.len(), 1, "stderr must be one line, got {text:?}");
    assert!(lines[0].is_ascii(), "line must be ASCII: {text:?}");
    assert!(lines[0].len() <= 160, "line must be short: {text:?}");
    text
}

fn assert_no_panic(stderr: &[u8]) {
    let text = String::from_utf8_lossy(stderr).to_lowercase();
    assert!(!text.contains("panicked at"), "must not panic: {text}");
    assert!(!text.contains("backtrace"), "must not dump a trace: {text}");
}

#[cfg(target_os = "macos")]
fn default_config_path(home: &Path) -> PathBuf {
    home.join("Library")
        .join("Application Support")
        .join("mapfi")
        .join("config.toml")
}

#[cfg(target_os = "linux")]
fn default_config_path(home: &Path) -> PathBuf {
    home.join("xdg").join("mapfi").join("config.toml")
}

fn assert_error_envelope(response: &Http, expected_status: u16, expected_code: &str) {
    assert_eq!(response.status, expected_status);
    assert_eq!(response.header("content-type"), Some(JSON_TYPE));
    assert_eq!(response.header(PROTOCOL_HEADER), Some("1"));
    let value = response.json();
    let error = value.get("error").expect("error envelope");
    assert_eq!(error["code"], serde_json::json!(expected_code));
    assert_eq!(error["protocol"], serde_json::json!(1));
    let message = error["message"].as_str().expect("envelope message");
    assert!(!message.is_empty());
    assert!(message.is_ascii());
}

fn download_error(response: &Http, expected_code: &str) {
    assert_error_envelope(response, 400, expected_code);
    let message = response.json()["error"]["message"]
        .as_str()
        .expect("message")
        .to_string();
    assert!(message.len() <= 64, "message must be short: {message}");
    assert!(
        !message.contains('/'),
        "message must carry no path: {message}"
    );
    assert!(
        !message.contains("127.0.0.1"),
        "message must carry no IP: {message}"
    );
}

// -------------------------------------------------------------------- tests

#[test]
fn test_T_cfg_path() {
    let home_a = TempDir::new("cfg-path-a");
    let file_a = home_a.path.join("a.toml");
    let home_b = TempDir::new("cfg-path-b");
    let file_b = home_b.path.join("b.toml");
    std::fs::write(&file_b, "port = 0\nname = \"from-env-path\"\n").expect("seed env config");

    // --config beats $MAPFI_CONFIG.
    let mut live = start_serve(
        home_a,
        &[
            "--config",
            file_a.to_str().expect("utf8 path"),
            "--port",
            "0",
        ],
        &[("MAPFI_CONFIG", file_b.to_str().expect("utf8 path"))],
    );
    let hello = live.connect().request("GET", "/v1/hello");
    assert_eq!(hello.status, 200);
    assert_ne!(hello.json()["name"], serde_json::json!("from-env-path"));
    assert!(file_a.exists(), "--config path is the file this run read");
    let _ = live.stop();

    // With only $MAPFI_CONFIG set the loader reads that file.
    let mut live = start_serve(
        home_b,
        &[],
        &[("MAPFI_CONFIG", file_b.to_str().expect("utf8 path"))],
    );
    let hello = live.connect().request("GET", "/v1/hello");
    assert_eq!(hello.json()["name"], serde_json::json!("from-env-path"));
    let _ = live.stop();

    // Unset, an isolated HOME resolves [[F-SRV-config-path]].
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let home_c = TempDir::new("cfg-path-default");
        let expected = default_config_path(&home_c.path);
        let mut live = start_serve(home_c, &["--port", "0"], &[]);
        assert_eq!(live.connect().request("GET", "/v1/hello").status, 200);
        let _ = live.stop();
        assert!(
            expected.exists(),
            "the default config path must be created: {}",
            expected.display()
        );

        let home_d = TempDir::new("cfg-path-default-seeded");
        let seeded = default_config_path(&home_d.path);
        std::fs::create_dir_all(seeded.parent().expect("parent")).expect("config dir");
        std::fs::write(
            &seeded,
            format!(
                "port = 0\nserver_id = \"{}\"\nname = \"from-default-path\"\n",
                "a".repeat(32)
            ),
        )
        .expect("seed default config");
        let mut live = start_serve(home_d, &[], &[]);
        let hello = live.connect().request("GET", "/v1/hello");
        assert_eq!(
            hello.json()["name"],
            serde_json::json!("from-default-path"),
            "the default path is read"
        );
        let _ = live.stop();
    }
}

#[test]
fn test_T_cfg_precedence() {
    let ports = free_ports(3);
    let (cli_port, env_port, file_port) = (ports[0], ports[1], ports[2]);
    let file_id = "a".repeat(32);
    let env_id = "b".repeat(32);
    let cli_id = "c".repeat(32);
    let config = format!(
        "port = {file_port}\nname = \"from-file\"\nserver_id = \"{file_id}\"\nnic_mbps = 111\n"
    );

    let home = TempDir::new("precedence-1");
    let path = home.path.join("precedence.toml");
    std::fs::write(&path, &config).expect("seed config");
    let cli_port_text = cli_port.to_string();
    let mut live = start_serve(
        home,
        &[
            "--config",
            path.to_str().expect("utf8 path"),
            "--port",
            &cli_port_text,
            "--name",
            "from-cli",
            "--server-id",
            &cli_id,
            "--nic-mbps",
            "333",
        ],
        &[
            ("MAPFI_PORT", &env_port.to_string()),
            ("MAPFI_NAME", "from-env"),
            ("MAPFI_SERVER_ID", &env_id),
            ("MAPFI_NIC_MBPS", "222"),
        ],
    );
    assert_eq!(live.addr.port(), cli_port, "the flag-supplied port wins");
    let hello = live.connect().request("GET", "/v1/hello");
    assert_eq!(hello.status, 200);
    assert_eq!(hello.json()["name"], serde_json::json!("from-cli"));
    assert_eq!(hello.json()["server_id"], serde_json::json!(cli_id));
    assert_eq!(hello.json()["nic_mbps"], serde_json::json!(333));
    let _ = live.stop();

    let home = TempDir::new("precedence-2");
    let path = home.path.join("precedence.toml");
    std::fs::write(&path, &config).expect("seed config");
    let mut live = start_serve(
        home,
        &["--config", path.to_str().expect("utf8 path")],
        &[
            ("MAPFI_PORT", &env_port.to_string()),
            ("MAPFI_NAME", "from-env"),
            ("MAPFI_SERVER_ID", &env_id),
            ("MAPFI_NIC_MBPS", "222"),
        ],
    );
    assert_eq!(live.addr.port(), env_port, "environment beats the file");
    let hello = live.connect().request("GET", "/v1/hello");
    assert_eq!(hello.json()["name"], serde_json::json!("from-env"));
    assert_eq!(hello.json()["server_id"], serde_json::json!(env_id));
    assert_eq!(hello.json()["nic_mbps"], serde_json::json!(222));
    let _ = live.stop();

    let home = TempDir::new("precedence-3");
    let path = home.path.join("precedence.toml");
    std::fs::write(&path, &config).expect("seed config");
    let mut live = start_serve(home, &["--config", path.to_str().expect("utf8 path")], &[]);
    assert_eq!(live.addr.port(), file_port, "the file beats the defaults");
    let hello = live.connect().request("GET", "/v1/hello");
    assert_eq!(hello.json()["name"], serde_json::json!("from-file"));
    assert_eq!(hello.json()["server_id"], serde_json::json!(file_id));
    assert_eq!(hello.json()["nic_mbps"], serde_json::json!(111));
    let _ = live.stop();
}

#[test]
fn test_T_cli_surface() {
    let home = TempDir::new("cli-surface");

    let help = run_cli(&["--help"], &[], &home);
    assert!(help.status.success(), "--help exits 0");
    let text = String::from_utf8_lossy(&help.stdout).to_lowercase();
    assert!(text.contains("usage"), "help prints usage: {text}");
    assert!(text.contains("serve"));
    assert!(text.contains("selftest"));

    let bare = run_cli(&[], &[], &home);
    assert!(!bare.status.success(), "bare invocation exits non-zero");
    assert!(String::from_utf8_lossy(&bare.stderr)
        .to_lowercase()
        .contains("usage"));

    let unknown = run_cli(&["serve", "--nope"], &[], &home);
    assert!(!unknown.status.success());
    assert_one_short_ascii_line(&unknown.stderr);
    assert_no_panic(&unknown.stderr);

    let missing = run_cli(&["serve", "--port"], &[], &home);
    assert!(!missing.status.success());
    assert_one_short_ascii_line(&missing.stderr);
    assert_no_panic(&missing.stderr);

    let mut live = start_serve(TempDir::new("cli-surface-0"), &["--port=0"], &[]);
    assert_ne!(live.addr.port(), 0, "--port=0 reports the bound port");
    assert!(
        live.startup.contains("0.0.0.0:"),
        "startup line: {}",
        live.startup
    );
    let _ = live.stop();

    let mut live = start_serve(
        TempDir::new("cli-surface-https"),
        &["--port", "8081", "--port=0"],
        &[],
    );
    assert_ne!(
        live.addr.port(),
        0,
        "a repeated option takes its last value"
    );
    assert_ne!(live.addr.port(), 8081);
    let _ = live.stop();

    let home = TempDir::new("cli-surface-config");
    let path = home.path.join("cli.toml");
    std::fs::write(&path, "port = 0\nname = \"cli-config\"\n").expect("seed config");
    let mut live = start_serve(home, &["--config", path.to_str().expect("utf8 path")], &[]);
    let hello = live.connect().request("GET", "/v1/hello");
    assert_eq!(hello.json()["name"], serde_json::json!("cli-config"));
    let _ = live.stop();
}

#[test]
fn test_T_bind_addr() {
    let Some(address) = host_ipv4() else {
        eprintln!("skipped: this host exposes no non-loopback IPv4 address");
        return;
    };
    let mut live = start_serve(TempDir::new("bind-addr"), &["--port", "0"], &[]);
    let target = SocketAddr::new(IpAddr::V4(address), live.addr.port());
    let mut conn = Conn::connect(target);
    let hello = conn.request("GET", "/v1/hello");
    assert_eq!(hello.status, 200, "the listener is not loopback-only");
    let _ = live.stop();
}

fn host_ipv4() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(address) if !address.is_loopback() => Some(address),
        _ => None,
    }
}

#[test]
fn test_T_cfg_stable_id() {
    let home = TempDir::new("stable-id");
    let path = home.path.join("identity.toml");
    let path_text = path.to_str().expect("utf8 path").to_string();

    let mut live = start_serve(
        TempDir::new("stable-id-1"),
        &["--config", &path_text, "--port", "0"],
        &[],
    );
    let first = server_id_of(&live.connect().request("GET", "/v1/hello"));
    assert!(is_server_id(&first), "generated id: {first}");
    let _ = live.stop();

    let mut live = start_serve(
        TempDir::new("stable-id-2"),
        &["--config", &path_text, "--port", "0"],
        &[],
    );
    let second = server_id_of(&live.connect().request("GET", "/v1/hello"));
    assert_eq!(first, second, "the id is stable across restarts");
    let _ = live.stop();

    std::fs::remove_file(&path).expect("delete config");
    let mut live = start_serve(
        TempDir::new("stable-id-3"),
        &["--config", &path_text, "--port", "0"],
        &[],
    );
    let third = server_id_of(&live.connect().request("GET", "/v1/hello"));
    assert!(is_server_id(&third));
    assert_ne!(first, third, "deleting the config creates a new identity");
    let _ = live.stop();

    let supplied = "d".repeat(32);
    let mut live = start_serve(
        TempDir::new("stable-id-4"),
        &[
            "--config",
            &path_text,
            "--server-id",
            &supplied,
            "--port",
            "0",
        ],
        &[],
    );
    let fourth = server_id_of(&live.connect().request("GET", "/v1/hello"));
    assert_eq!(fourth, supplied, "a supplied id applies to that run");
    let _ = live.stop();

    let mut live = start_serve(
        TempDir::new("stable-id-5"),
        &["--config", &path_text, "--port", "0"],
        &[],
    );
    let fifth = server_id_of(&live.connect().request("GET", "/v1/hello"));
    assert_eq!(fifth, third, "a supplied id is not written back");
    let _ = live.stop();
}

#[test]
fn test_T_cfg_fields() {
    let mut live = start_serve(
        TempDir::new("cfg-fields"),
        &["--port", "0", "--name", "Test Server", "--nic-mbps", "0"],
        &[],
    );
    assert_ne!(
        live.addr.port(),
        0,
        "the startup line reports an ephemeral port"
    );
    assert!(
        live.startup.contains("listening on 0.0.0.0:"),
        "{}",
        live.startup
    );
    let hello = live.connect().request("GET", "/v1/hello");
    let value = hello.json();
    assert_eq!(value["name"], serde_json::json!("Test Server"));
    assert!(
        value.get("nic_mbps").is_none(),
        "nic_mbps 0 omits the field"
    );
    let id = value["server_id"].as_str().expect("server_id");
    assert!(is_server_id(id), "server_id shape: {id}");
    let _ = live.stop();

    let mut live = start_serve(
        TempDir::new("cfg-fields-nic"),
        &["--port", "0", "--nic-mbps", "1000"],
        &[],
    );
    let hello = live.connect().request("GET", "/v1/hello");
    assert_eq!(hello.json()["nic_mbps"], serde_json::json!(1000));
    let _ = live.stop();
}

#[test]
fn test_T_cfg_bad_value() {
    let home = TempDir::new("cfg-bad");

    let env_port = run_cli(&["serve"], &[("MAPFI_PORT", "abc")], &home);
    assert!(!env_port.status.success(), "MAPFI_PORT=abc must fail");
    assert_one_short_ascii_line(&env_port.stderr);
    assert_no_panic(&env_port.stderr);

    let home_file = TempDir::new("cfg-bad-file");
    let path = home_file.path.join("bad.toml");
    std::fs::write(&path, "port = -1\n").expect("seed bad port");
    let bad_file = run_cli(
        &["serve", "--config", path.to_str().expect("utf8 path")],
        &[],
        &home_file,
    );
    assert!(!bad_file.status.success(), "port = -1 must fail");
    assert_one_short_ascii_line(&bad_file.stderr);
    assert_no_panic(&bad_file.stderr);

    let long_name = "n".repeat(64);
    let bad_name = run_cli(
        &["serve", "--name", &long_name],
        &[],
        &TempDir::new("cfg-bad-name"),
    );
    assert!(!bad_name.status.success(), "a 64-character name must fail");
    assert_one_short_ascii_line(&bad_name.stderr);
    assert_no_panic(&bad_name.stderr);

    let bad_id = run_cli(
        &["serve", "--server-id", "not-a-server-id"],
        &[],
        &TempDir::new("cfg-bad-id"),
    );
    assert!(!bad_id.status.success(), "a malformed server_id must fail");
    assert_one_short_ascii_line(&bad_id.stderr);
    assert_no_panic(&bad_id.stderr);

    let bad_nic = run_cli(
        &["serve"],
        &[("MAPFI_NIC_MBPS", "100001")],
        &TempDir::new("cfg-bad-nic"),
    );
    assert!(!bad_nic.status.success(), "nic_mbps 100001 must fail");
    assert_one_short_ascii_line(&bad_nic.stderr);
    assert_no_panic(&bad_nic.stderr);
}

#[cfg(unix)]
#[test]
fn test_T_cfg_mode() {
    use std::os::unix::fs::PermissionsExt;

    let home = TempDir::new("cfg-mode");
    let path = home.path.join("nested").join("config.toml");
    let mut live = start_serve(home, &["--config", path.to_str().expect("utf8 path")], &[]);
    let mode = std::fs::metadata(&path)
        .expect("config exists")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "first-run config mode is 0600");
    let _ = live.stop();
}

#[cfg(not(unix))]
#[test]
fn test_T_cfg_mode() {
    eprintln!("skipped: POSIX file modes are not observable on this OS");
}

#[test]
fn test_T_cfg_no_client_data() {
    let home = TempDir::new("no-client-data");
    let config_path = home.path.join("config.toml");
    let mut live = start_serve(
        home,
        &[
            "--config",
            config_path.to_str().expect("utf8 path"),
            "--port",
            "0",
        ],
        // A name of its own: a clash with a server of another test is logged.
        &[("MAPFI_NAME", "No Client Data")],
    );
    let mut conn = live.connect();
    assert_eq!(conn.request("GET", "/v1/hello").status, 200);
    assert_eq!(conn.request("GET", "/v1/ping").status, 200);
    let download = conn.request("GET", "/v1/download?bytes=1024");
    assert_eq!(download.status, 200);
    let logs = live.stop();

    let text = std::fs::read_to_string(&config_path).expect("config file written");
    let parsed: toml::Value = toml::from_str(&text).expect("config is TOML");
    let allowed: BTreeSet<&str> = ["port", "server_id", "name", "nic_mbps"]
        .into_iter()
        .collect();
    let keys: BTreeSet<&str> = parsed
        .as_table()
        .expect("config table")
        .keys()
        .map(String::as_str)
        .collect();
    assert!(
        keys.is_subset(&allowed),
        "config holds only config keys, got {keys:?}"
    );
    assert!(!text.contains("127.0.0.1"));
    assert!(!text.contains("bytes"));

    assert!(
        !logs.contains("127.0.0.1"),
        "no client identity in logs: {logs}"
    );
    assert_eq!(
        non_empty_lines(&logs).len(),
        1,
        "only the startup line is logged: {logs}"
    );
}

#[test]
fn test_T_hello_fields() {
    let mut live = start_serve(TempDir::new("hello"), &["--port", "0"], &[]);
    let mut conn = live.connect();
    let hello = conn.request("GET", "/v1/hello");
    assert_eq!(hello.status, 200);
    assert_eq!(hello.header("content-type"), Some(JSON_TYPE));
    assert_eq!(hello.header("cache-control"), Some("no-store"));
    assert_eq!(hello.header(PROTOCOL_HEADER), Some("1"));

    let value = hello.json();
    assert_eq!(value["protocol"], serde_json::json!(1));
    let id = value["server_id"].as_str().expect("server_id");
    assert!(is_server_id(id), "server_id: {id}");
    let name = value["name"].as_str().expect("name");
    assert!(!name.is_empty());
    assert!(name.chars().count() <= 63, "name: {name}");

    let capabilities: Vec<&str> = value["capabilities"]
        .as_array()
        .expect("capabilities array")
        .iter()
        .map(|entry| entry.as_str().expect("capability string"))
        .collect();
    assert_eq!(capabilities, vec!["download", "ping"], "sorted, no upload");
    let mut sorted = capabilities.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, capabilities);

    let limits = &value["limits"];
    assert_eq!(limits["min_bytes"], serde_json::json!(MIN_BYTES));
    assert_eq!(limits["max_bytes"], serde_json::json!(MAX_BYTES));
    assert_eq!(limits["default_bytes"], serde_json::json!(DEFAULT_BYTES));
    assert_eq!(limits["warmup_bytes"], serde_json::json!(1_048_576));
    assert!(value["server_time_ms"].is_i64());
    let _ = live.stop();
}

#[test]
fn test_T_hello_content_length() {
    let mut live = start_serve(TempDir::new("hello-length"), &["--port", "0"], &[]);
    let hello = live.connect().request("GET", "/v1/hello");
    let declared: usize = hello
        .header("content-length")
        .expect("content-length present")
        .parse()
        .expect("numeric content-length");
    assert_eq!(
        declared,
        hello.body.len(),
        "declared length is the emitted length"
    );
    let _ = live.stop();
}

#[test]
fn test_T_ping() {
    let mut live = start_serve(TempDir::new("ping"), &["--port", "0"], &[]);
    let mut conn = live.connect();
    let mut previous: Option<i64> = None;
    for _ in 0..3 {
        let ping = conn.request("GET", "/v1/ping");
        assert_eq!(ping.status, 200);
        let value = ping.json();
        assert_eq!(value["ok"], serde_json::json!(true));
        let time = value["server_time_ms"].as_i64().expect("server_time_ms");
        if let Some(previous) = previous {
            assert!(time >= previous, "server_time_ms is non-decreasing");
        }
        previous = Some(time);
    }
    let _ = live.stop();
}

#[test]
fn test_T_download_default() {
    let mut live = start_serve(TempDir::new("download-default"), &["--port", "0"], &[]);
    let mut conn = live.connect();
    let download = conn.request("GET", "/v1/download");
    assert_eq!(download.status, 200);
    assert_eq!(download.header("content-length"), Some("8388608"));
    assert_eq!(download.body.len(), DEFAULT_BYTES);
    assert_eq!(download.digest(), GOLDEN_8M);
    let _ = live.stop();
}

#[test]
fn test_T_download_exact() {
    // The 16-byte golden vector is not reachable over the wire: RQ-SRV-003
    // clamps every in-regex value to at least `min_bytes`, so `bytes=16` is
    // answered with the 1 KiB body. The 16-byte vector itself is asserted by
    // the `payload` unit test, and the wire contract asserted here is the clamp.
    let mut live = start_serve(TempDir::new("download-exact"), &["--port", "0"], &[]);
    let download = live.connect().request("GET", "/v1/download?bytes=16");
    assert_eq!(download.status, 200);
    assert_eq!(download.body.len(), MIN_BYTES);
    assert_eq!(download.digest(), GOLDEN_1K);
    let _ = live.stop();
}

#[test]
fn test_T_download_clamp() {
    let mut live = start_serve(TempDir::new("download-clamp"), &["--port", "0"], &[]);
    let mut conn = live.connect();

    let below = conn.request("GET", "/v1/download?bytes=1");
    assert_eq!(below.status, 200);
    assert_eq!(below.body.len(), MIN_BYTES);
    assert_eq!(below.digest(), GOLDEN_1K);

    conn.send("GET", "/v1/download?bytes=9999999999", &[], true);
    let above = conn.read_head();
    assert_eq!(above.status, 200);
    assert_eq!(above.header("content-length"), Some("67108864"));
    drop(conn);
    let _ = live.stop();
}

#[test]
fn test_T_download_reject() {
    let mut live = start_serve(TempDir::new("download-reject"), &["--port", "0"], &[]);
    let mut conn = live.connect();
    let rejected = conn.request("GET", "/v1/download?bytes=99999999999");
    download_error(&rejected, "bad_request");
    let _ = live.stop();
}

#[test]
fn test_T_download_dup() {
    let mut live = start_serve(TempDir::new("download-dup"), &["--port", "0"], &[]);
    let mut conn = live.connect();
    let duplicate = conn.request("GET", "/v1/download?bytes=1024&bytes=2048");
    download_error(&duplicate, "bad_request");
    let _ = live.stop();
}

#[test]
fn test_T_parse_order() {
    let mut live = start_serve(TempDir::new("parse-order"), &["--port", "0"], &[]);
    let mut conn = live.connect();

    // step 1: absent → default
    let absent = conn.request("GET", "/v1/download");
    assert_eq!(absent.header("content-length"), Some("8388608"));

    // step 2: duplicate → 400
    let duplicate = conn.request("GET", "/v1/download?bytes=1&bytes=2");
    download_error(&duplicate, "bad_request");

    // step 3: regex mismatch → 400 (before any clamping)
    let long = conn.request("GET", "/v1/download?bytes=99999999999");
    download_error(&long, "bad_request");
    let text = conn.request("GET", "/v1/download?bytes=abc");
    download_error(&text, "bad_request");

    // step 4: in-regex out-of-range values clamp
    conn.send("GET", "/v1/download?bytes=9999999999", &[], true);
    let clamped_high = conn.read_head();
    assert_eq!(clamped_high.header("content-length"), Some("67108864"));
    drop(conn);

    let mut conn = live.connect();
    let clamped_low = conn.request("GET", "/v1/download?bytes=0000001024");
    assert_eq!(clamped_low.body.len(), MIN_BYTES);
    assert_eq!(clamped_low.digest(), GOLDEN_1K);

    // step 5: other query keys are ignored
    let ignored = conn.request("GET", "/v1/download?bytes=1024&other=1");
    assert_eq!(ignored.status, 200);
    assert_eq!(ignored.body.len(), MIN_BYTES);
    let _ = live.stop();
}

#[test]
fn test_T_download_reset() {
    let mut live = start_serve(TempDir::new("download-reset"), &["--port", "0"], &[]);
    let mut conn = live.connect();
    let first = conn.request("GET", "/v1/download?bytes=1024");
    let second = conn.request("GET", "/v1/download?bytes=1024");
    assert_eq!(first.status, 200);
    assert_eq!(second.status, 200);
    assert_eq!(second.body, first.body, "the generator reseeds per request");
    assert_eq!(second.digest(), GOLDEN_1K);
    let _ = live.stop();
}

#[test]
fn test_T_download_headers() {
    let mut live = start_serve(TempDir::new("download-headers"), &["--port", "0"], &[]);
    let download = live.connect().request("GET", "/v1/download?bytes=1024");
    assert_eq!(download.status, 200);
    assert_eq!(
        download.header("content-type"),
        Some("application/octet-stream")
    );
    assert_eq!(download.header("cache-control"), Some("no-store"));
    assert_eq!(download.header(PROTOCOL_HEADER), Some("1"));
    assert_eq!(download.header("content-length"), Some("1024"));
    assert!(download.header("content-encoding").is_none());
    assert!(download.header("transfer-encoding").is_none());
    let _ = live.stop();
}

#[test]
fn test_T_download_caps() {
    let mut live = start_serve(TempDir::new("download-caps"), &["--port", "0"], &[]);
    let mut first_cap = Vec::new();
    for _ in 0..4 {
        let mut conn = live.connect();
        conn.send("GET", "/v1/download?bytes=67108864", &[], true);
        let head = conn.read_head();
        assert_eq!(head.status, 200, "the first four downloads start");
        // The body is deliberately not read: the stream stays in flight.
        first_cap.push(conn);
    }
    let busy = live.connect().request("GET", "/v1/download?bytes=67108864");
    assert_error_envelope(&busy, 503, "busy");
    drop(first_cap);
    let _ = live.stop();
}

#[test]
fn test_T_download_no_logging() {
    let mut live = start_serve(
        TempDir::new("download-no-logging"),
        &["--port", "0"],
        // A name of its own: a clash with a server of another test is logged.
        &[("MAPFI_NAME", "Download No Logging")],
    );
    let download = live.connect().request("GET", "/v1/download?bytes=1024");
    assert_eq!(download.status, 200);
    let logs = live.stop();
    assert!(!logs.contains("127.0.0.1"), "no client identity: {logs}");
    assert_eq!(
        non_empty_lines(&logs).len(),
        1,
        "only the startup line is logged: {logs}"
    );
    for line in non_empty_lines(&logs) {
        assert!(
            !line.contains("bytes="),
            "no request byte count is logged: {line}"
        );
    }
}

#[test]
fn test_T_keepalive() {
    let mut live = start_serve(TempDir::new("keepalive"), &["--port", "0"], &[]);
    let mut conn = live.connect();
    assert_eq!(conn.request("GET", "/v1/hello").status, 200);
    assert_eq!(conn.request("GET", "/v1/ping").status, 200);
    assert_eq!(conn.request("GET", "/v1/ping").status, 200);
    let download = conn.request("GET", "/v1/download?bytes=1024");
    assert_eq!(download.status, 200);
    assert_eq!(download.body.len(), MIN_BYTES);
    assert_eq!(conn.request("GET", "/v1/ping").status, 200);
    let _ = live.stop();
}

#[test]
fn test_T_client_conns() {
    let mut live = start_serve(TempDir::new("client-conns"), &["--port", "0"], &[]);
    let mut first = live.connect();
    let mut second = live.connect();
    for _ in 0..3 {
        assert_eq!(first.request("GET", "/v1/ping").status, 200);
        assert_eq!(second.request("GET", "/v1/ping").status, 200);
    }
    assert_eq!(first.request("GET", "/v1/download?bytes=1024").status, 200);
    assert_eq!(second.request("GET", "/v1/download?bytes=1024").status, 200);
    assert_eq!(first.request("GET", "/v1/ping").status, 200);
    assert_eq!(second.request("GET", "/v1/ping").status, 200);
    let _ = live.stop();
}

#[cfg(unix)]
#[test]
fn test_T_shutdown_signal() {
    let mut live = start_serve(TempDir::new("shutdown"), &["--port", "0"], &[]);
    let mut conn = live.connect();
    conn.send("GET", "/v1/download?bytes=8388608", &[], true);
    let head = conn.read_head();
    assert_eq!(head.status, 200);

    let pid = live.child.id() as libc::pid_t;
    // SAFETY: sending SIGINT to the child this test owns; the call has no
    // memory-safety preconditions.
    let sent = unsafe { libc::kill(pid, libc::SIGINT) };
    assert_eq!(sent, 0, "SIGINT delivered");
    let status = live.child.wait().expect("wait for exit");
    assert_eq!(status.code(), Some(0), "SIGINT exits 0");

    assert!(
        TcpStream::connect_timeout(&live.loopback(), Duration::from_secs(2)).is_err(),
        "the port accepts no new connection"
    );
    let mut drained = Vec::new();
    let _ = conn.reader.get_mut().read_to_end(&mut drained);
    // The process is gone, so the in-flight connection has been closed; reading
    // it to EOF terminates rather than blocking.
}

#[cfg(not(unix))]
#[test]
fn test_T_shutdown_signal() {
    eprintln!("skipped: this test signals the process with SIGINT");
}

#[test]
fn test_T_error_envelope() {
    let mut live = start_serve(TempDir::new("errors"), &["--port", "0"], &[]);
    let mut conn = live.connect();

    let bad = conn.request("GET", "/v1/download?bytes=abc");
    assert_error_envelope(&bad, 400, "bad_request");
    let missing = conn.request_without_protocol("/v1/hello");
    assert_error_envelope(&missing, 426, "unsupported_version");
    let unsupported = conn.request_with("GET", "/v1/hello", &[("X-Mapfi-Protocol", "2")]);
    assert_error_envelope(&unsupported, 426, "unsupported_version");
    let not_found = conn.request("GET", "/v1/nope");
    assert_error_envelope(&not_found, 404, "not_found");
    let method = conn.request("POST", "/v1/ping");
    assert_error_envelope(&method, 405, "method_not_allowed");

    for status in [
        bad.status,
        missing.status,
        unsupported.status,
        not_found.status,
        method.status,
    ] {
        assert_ne!(status, 413, "413 is reserved and never emitted");
    }
    let _ = live.stop();
}

#[test]
fn test_T_error_message() {
    let mut live = start_serve(TempDir::new("error-message"), &["--port", "0"], &[]);
    let error = live.connect().request("GET", "/v1/download?bytes=abc");
    download_error(&error, "bad_request");
    let _ = live.stop();
}

#[test]
fn test_T_error_echo() {
    let mut live = start_serve(TempDir::new("error-echo"), &["--port", "0"], &[]);
    let mut conn = live.connect();
    let responses = [
        conn.request("GET", "/v1/download?bytes=1e6"),
        conn.request("GET", "/v1/nope"),
        conn.request("PUT", "/v1/hello"),
        conn.request_without_protocol("/v1/ping"),
    ];
    for response in responses {
        assert!(
            response.status >= 400,
            "expected an error, got {}",
            response.status
        );
        assert_eq!(
            response.header(PROTOCOL_HEADER),
            Some("1"),
            "every error echoes the protocol header"
        );
    }
    let _ = live.stop();
}

#[test]
fn test_T_method_path() {
    let mut live = start_serve(TempDir::new("method-path"), &["--port", "0"], &[]);
    let mut conn = live.connect();

    let unknown = conn.request("GET", "/v1/nope");
    assert_error_envelope(&unknown, 404, "not_found");
    let trailing = conn.request("GET", "/v1/download/");
    assert_error_envelope(&trailing, 404, "not_found");
    let post = conn.request("POST", "/v1/ping");
    assert_error_envelope(&post, 405, "method_not_allowed");
    assert_eq!(post.header("allow"), Some("GET"));
    let put = conn.request("PUT", "/v1/hello");
    assert_error_envelope(&put, 405, "method_not_allowed");
    assert_eq!(put.header("allow"), Some("GET"));
    let _ = live.stop();
}

#[test]
fn test_T_head() {
    let mut live = start_serve(TempDir::new("head"), &["--port", "0"], &[]);
    let mut conn = live.connect();

    let get = conn.request("GET", "/v1/hello");
    assert_eq!(get.status, 200);
    let body_length = get.body.len();

    let head = conn.head("/v1/hello");
    assert_eq!(head.status, 200);
    assert_eq!(head.header("content-type"), get.header("content-type"));
    assert_eq!(head.header("cache-control"), get.header("cache-control"));
    assert_eq!(head.header(PROTOCOL_HEADER), Some("1"));
    assert_eq!(
        head.header("content-length"),
        Some(body_length.to_string().as_str())
    );

    // Nothing followed the head: the very next response on the same connection
    // still parses from a status line.
    let ping = conn.request("GET", "/v1/ping");
    assert_eq!(ping.status, 200);
    assert_eq!(ping.header(PROTOCOL_HEADER), Some("1"));
    let _ = live.stop();
}

#[test]
fn test_T_selftest_json() {
    let home = TempDir::new("selftest");
    let output = run_cli(&["selftest"], &[], &home);
    assert!(
        output.status.success(),
        "selftest exits 0; stdout: {}; stderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is one JSON object");
    assert_eq!(report["protocol"], serde_json::json!(1));
    assert_eq!(report["ok"], serde_json::json!(true));
    let checks = report["checks"].as_array().expect("checks array");
    let names: Vec<&str> = checks
        .iter()
        .map(|check| check["name"].as_str().expect("check name"))
        .collect();
    for required in [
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
    ] {
        assert!(names.contains(&required), "missing check {required}");
        let check = checks
            .iter()
            .find(|check| check["name"] == serde_json::json!(required))
            .expect("check present");
        assert_eq!(check["ok"], serde_json::json!(true), "check {required}");
        assert_eq!(check["detail"], serde_json::json!(""));
    }
    let download_hash = checks
        .iter()
        .find(|check| check["name"] == serde_json::json!("download.hash"))
        .expect("download.hash");
    assert_eq!(download_hash["ok"], serde_json::json!(true));
    let download_1k = checks
        .iter()
        .find(|check| check["name"] == serde_json::json!("download.hash-1k"))
        .expect("download.hash-1k");
    assert_eq!(download_1k["ok"], serde_json::json!(true));
}

#[test]
fn test_T_gates() {
    // The gate commands themselves are run by the apply pipeline; this row
    // asserts the declared toolchain baseline those gates depend on.
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let text = std::fs::read_to_string(&manifest).expect("Cargo.toml is readable");
    assert!(text.contains("edition = \"2021\""), "edition 2021");
    assert!(text.contains("rust-version = \"1.85\""), "MSRV 1.85");
    assert!(text.contains("name = \"mapfi-server\""));
    let lockfile = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.lock");
    assert!(
        lockfile.exists(),
        "Cargo.lock is committed for --locked gates"
    );
    let lock = std::fs::read_to_string(&lockfile).expect("Cargo.lock is readable");
    assert!(
        lock.contains("name = \"mapfi-server\""),
        "lock covers the crate"
    );
}

// ------------------------------------------------- server-side contract rows

#[test]
fn test_T_bytes() {
    // §15.3 T-04…T-10: the byte parsing rules of §4.3 against the real binary.
    let mut live = start_serve(TempDir::new("row-bytes"), &["--port", "0"], &[]);
    let mut conn = live.connect();

    // T-04: absent → the 8 MiB default, with the §15.1 full-body digest.
    let default = conn.request("GET", "/v1/download");
    assert_eq!(default.status, 200);
    assert_eq!(default.header("content-length"), Some("8388608"));
    assert_eq!(default.body.len(), DEFAULT_BYTES);
    assert_eq!(default.digest(), GOLDEN_8M);

    // T-05: bytes=16 is clamped to the 1 KiB minimum (§4.3 step 5), not served
    // as 16 bytes; the 16-byte vector itself is generator-level only.
    let sixteen = conn.request("GET", "/v1/download?bytes=16");
    assert_eq!(sixteen.status, 200);
    assert_eq!(sixteen.body.len(), MIN_BYTES);
    assert_eq!(sixteen.digest(), GOLDEN_1K);

    // T-06: bytes=1 is clamped to 1024.
    let one = conn.request("GET", "/v1/download?bytes=1");
    assert_eq!(one.status, 200);
    assert_eq!(one.body.len(), MIN_BYTES);
    assert_eq!(one.digest(), GOLDEN_1K);
    assert_eq!(one.header("content-length"), Some("1024"));

    // T-07: eleven digits fail the regex and are rejected, never clamped.
    let overflow = conn.request("GET", "/v1/download?bytes=99999999999");
    download_error(&overflow, "bad_request");

    // T-08: ten digits above the maximum clamp to max_bytes.
    conn.send("GET", "/v1/download?bytes=9999999999", &[], true);
    let clamped = conn.read_head();
    assert_eq!(clamped.status, 200);
    assert_eq!(clamped.header("content-length"), Some("67108864"));
    assert_eq!(
        clamped.header("content-type"),
        Some("application/octet-stream")
    );
    drop(conn);

    // T-09: a duplicate bytes value is a bad request.
    let mut conn = live.connect();
    let duplicate = conn.request("GET", "/v1/download?bytes=1024&bytes=2048");
    download_error(&duplicate, "bad_request");

    // T-10: every malformed shape is a bad request with the closed message.
    for value in ["-1", "abc", "1e6"] {
        let path = format!("/v1/download?bytes={value}");
        let malformed = conn.request("GET", &path);
        download_error(&malformed, "bad_request");
        assert_eq!(
            malformed.json()["error"]["message"],
            serde_json::json!("bytes must match ^[0-9]{1,10}$")
        );
    }
    let _ = live.stop();
}

#[test]
fn test_T_status() {
    // §15.3 T-02, T-11…T-13: version handling, unknown paths, wrong methods and
    // the concurrent-download cap, with the §5 envelope on every failure.
    let mut live = start_serve(TempDir::new("row-status"), &["--port", "0"], &[]);
    let mut conn = live.connect();

    // T-02: a hello without the header is answered 426 by this binary.
    let missing = conn.request_without_protocol("/v1/hello");
    assert_error_envelope(&missing, 426, "unsupported_version");
    assert_eq!(missing.header(PROTOCOL_HEADER), Some("1"));
    assert_eq!(
        missing.json()["error"]["protocol"],
        serde_json::json!(1),
        "the envelope carries the frozen protocol version"
    );

    // T-11: an unknown path is 404 not_found.
    let unknown = conn.request("GET", "/v1/nope");
    assert_error_envelope(&unknown, 404, "not_found");

    // T-12: a wrong method on a known path is 405 + Allow: GET.
    let method = conn.request("POST", "/v1/ping");
    assert_error_envelope(&method, 405, "method_not_allowed");
    assert_eq!(method.header("allow"), Some("GET"));

    // T-13: four downloads are accepted and the fifth is 503 busy.
    let mut held = Vec::new();
    for _ in 0..4 {
        let mut download = live.connect();
        download.send("GET", "/v1/download?bytes=67108864", &[], true);
        let head = download.read_head();
        assert_eq!(head.status, 200, "one of the first four starts");
        held.push(download);
    }
    let busy = live.connect().request("GET", "/v1/download?bytes=67108864");
    assert_error_envelope(&busy, 503, "busy");
    drop(held);
    let _ = live.stop();
}

#[test]
fn test_T_hello_ping() {
    // §15.3 T-01 and T-03: the hello schema and three pings on one connection.
    let server_id = "abcdef0123456789abcdef0123456789";
    let mut live = start_serve(
        TempDir::new("row-hello-ping"),
        &["--port", "0"],
        &[
            ("MAPFI_SERVER_ID", server_id),
            ("MAPFI_NAME", "Study NUC"),
            ("MAPFI_NIC_MBPS", "1000"),
        ],
    );
    let mut conn = live.connect();

    // T-01: 200, schema-valid, header echoed, server_id equal to TXT `id`
    // (the identity the responder publishes, supplied here through the config).
    let hello = conn.request("GET", "/v1/hello");
    assert_eq!(hello.status, 200);
    assert_eq!(hello.header(PROTOCOL_HEADER), Some("1"));
    assert_eq!(hello.header("content-type"), Some(JSON_TYPE));
    let value = hello.json();
    assert_eq!(value["protocol"], serde_json::json!(1));
    assert_eq!(value["server_id"], serde_json::json!(server_id));
    assert_eq!(value["name"], serde_json::json!("Study NUC"));
    assert_eq!(
        value["capabilities"],
        serde_json::json!(["download", "ping"]),
        "capabilities are sorted and carry no upload"
    );
    for (key, expected) in [
        ("min_bytes", 1024),
        ("max_bytes", 67108864),
        ("default_bytes", 8388608),
        ("warmup_bytes", 1048576),
    ] {
        assert_eq!(value["limits"][key], serde_json::json!(expected));
    }
    assert!(value["server_time_ms"].is_i64());

    // T-03: three pings on the same connection, each 200/ok, non-decreasing.
    let mut previous: Option<i64> = None;
    for index in 0..3 {
        let ping = conn.request("GET", "/v1/ping");
        assert_eq!(ping.status, 200, "ping {index} is 200");
        let body = ping.json();
        assert_eq!(body["ok"], serde_json::json!(true));
        let time = body["server_time_ms"].as_i64().expect("server_time_ms");
        if let Some(previous) = previous {
            assert!(time >= previous, "server_time_ms is non-decreasing");
        }
        previous = Some(time);
    }
    let _ = live.stop();
}
