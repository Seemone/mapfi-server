//! Black-box discovery checks: the real `mapfi-server` binary publishes its
//! records, withdraws them on shutdown and reports TXT construction and
//! multicast capability in the selftest JSON report.
//!
//! Each test names the row it implements (`T-<row>` → `test_T_<row>`). The
//! tests that talk to the group bind UDP 5353 with `SO_REUSEADDR` plus
//! `SO_REUSEPORT` and hold no exclusive port, so the system mDNS daemon and
//! the other tests in this binary can run alongside them.

// Test names carry their Testing Plan row id verbatim (T-<row>).
#![allow(non_snake_case)]

use std::io::{BufRead, BufReader, Read};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, Socket, Type};

const BIN: &str = env!("CARGO_BIN_EXE_mapfi-server");
const MDNS_PORT: u16 = 5353;
const MDNS_V4_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const TYPE_SRV: u16 = 33;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let unique = format!(
            "mapfi-discovery-{tag}-{}-{}",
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

fn base_command(home: &Path) -> Command {
    let mut command = Command::new(BIN);
    command.env_clear();
    command.env("HOME", home);
    command.env("XDG_CONFIG_HOME", home.join("xdg"));
    if let Ok(profile) = std::env::var("LLVM_PROFILE_FILE") {
        command.env("LLVM_PROFILE_FILE", profile);
    }
    command.stdin(Stdio::null());
    command
}

fn run_cli(args: &[&str], home: &Path) -> std::process::Output {
    let mut command = base_command(home);
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.output().expect("run mapfi-server")
}

fn selftest_report(home: &Path) -> serde_json::Value {
    let output = run_cli(&["selftest"], home);
    assert!(
        output.status.success(),
        "selftest exits 0; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("stdout is one JSON object")
}

fn check<'a>(report: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    report["checks"]
        .as_array()
        .expect("checks array")
        .iter()
        .find(|entry| entry["name"] == serde_json::json!(name))
        .unwrap_or_else(|| panic!("the {name} entry is reported"))
}

#[test]
fn test_T_selftest_active() {
    let home = TempDir::new("active");
    let report = selftest_report(&home);
    let discovery = check(&report, "discovery");
    assert_eq!(discovery["ok"], serde_json::json!(true));
    let detail = discovery["detail"].as_str().expect("detail is a string");
    if detail.starts_with("degraded:") {
        // ENV-007: this gate host cannot complete the observation, so the row
        // is recorded as skipped with that reason.
        eprintln!("skipped (ENV-007): {detail}");
        return;
    }
    assert_eq!(detail, "", "an active capability observation is silent");
    assert_eq!(report["ok"], serde_json::json!(true));
}

#[test]
fn test_T_selftest_txt() {
    let home = TempDir::new("txt");
    let report = selftest_report(&home);
    let txt = check(&report, "txt");
    assert_eq!(txt["ok"], serde_json::json!(true), "the txt check passes");
    assert_eq!(txt["detail"], serde_json::json!(""));

    let names: Vec<String> = report["checks"]
        .as_array()
        .expect("checks array")
        .iter()
        .map(|entry| {
            entry["name"]
                .as_str()
                .expect("check name is a string")
                .to_string()
        })
        .collect();
    let expected = [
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
        "discovery",
        "txt",
    ];
    assert_eq!(names, expected, "the pre-existing entries keep their order");
}

struct Live {
    child: Child,
    stderr: Option<BufReader<ChildStderr>>,
    startup: String,
    _home: TempDir,
}

fn start_serve(home: TempDir, port: u16) -> Live {
    let config = home.join("config.toml");
    let mut command = base_command(&home);
    command
        .arg("serve")
        .arg("--port")
        .arg(port.to_string())
        .arg("--config")
        .arg(&config)
        .arg("--name")
        .arg("MapFi Lifecycle")
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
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
    Live {
        child,
        stderr: Some(reader),
        startup,
        _home: home,
    }
}

fn startup_port(line: &str) -> u16 {
    let marker = "listening on ";
    let index = line
        .find(marker)
        .expect("the startup line carries the address");
    line[index + marker.len()..]
        .trim()
        .parse::<SocketAddr>()
        .expect("the startup line carries ip:port")
        .port()
}

#[cfg(unix)]
fn interrupt(child: &mut Child) -> std::process::ExitStatus {
    let pid = child.id() as libc::pid_t;
    // SAFETY: the pid belongs to the child this test spawned and the call has
    // no memory-safety preconditions.
    unsafe {
        libc::kill(pid, libc::SIGINT);
    }
    child.wait().expect("the child exits")
}

#[cfg(not(unix))]
fn interrupt(child: &mut Child) -> std::process::ExitStatus {
    let _ = child.kill();
    child.wait().expect("the child exits")
}

impl Live {
    fn stop(mut self) -> (String, std::process::ExitStatus) {
        let status = interrupt(&mut self.child);
        let mut rest = String::new();
        if let Some(mut reader) = self.stderr.take() {
            let _ = reader.read_to_string(&mut rest);
        }
        (format!("{}{rest}", self.startup), status)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = interrupt(&mut self.child);
    }
}

/// An observer of the mDNS group that coexists with the system daemon.
fn observer() -> Option<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).ok()?;
    socket.set_reuse_address(true).ok()?;
    socket.set_reuse_port(true).ok()?;
    let address = SocketAddr::from((Ipv4Addr::UNSPECIFIED, MDNS_PORT));
    socket.bind(&address.into()).ok()?;
    let mut joined = false;
    for name in ["lo0", "en0"] {
        let ip = local_address(name);
        let Some(ip) = ip else { continue };
        if socket.join_multicast_v4(&MDNS_V4_GROUP, &ip).is_ok() {
            joined = true;
        }
    }
    if !joined {
        return None;
    }
    let socket: UdpSocket = socket.into();
    socket
        .set_read_timeout(Some(Duration::from_millis(200)))
        .ok()?;
    Some(socket)
}

fn local_address(interface: &str) -> Option<Ipv4Addr> {
    let output = Command::new("ifconfig").arg(interface).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let line = line.trim_start();
        if let Some(rest) = line.strip_prefix("inet ") {
            if let Some(value) = rest.split_whitespace().next() {
                return value.parse().ok();
            }
        }
    }
    None
}

#[derive(Debug, Clone)]
struct Answer {
    name: String,
    rtype: u16,
    ttl: u32,
    rdata: Vec<u8>,
}

fn read_u16(bytes: &[u8], position: &mut usize) -> Option<u16> {
    let slice = bytes.get(*position..*position + 2)?;
    *position += 2;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], position: &mut usize) -> Option<u32> {
    let slice = bytes.get(*position..*position + 4)?;
    *position += 4;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn decode_name(bytes: &[u8], position: &mut usize) -> Option<String> {
    let mut labels = Vec::new();
    let mut cursor = *position;
    let mut jumped = false;
    for _ in 0..128 {
        let length = *bytes.get(cursor)? as usize;
        if length == 0 {
            if !jumped {
                *position = cursor + 1;
            }
            return Some(format!("{}.", labels.join(".")));
        }
        if length & 0xc0 == 0xc0 {
            let low = *bytes.get(cursor + 1)? as usize;
            let offset = ((length & 0x3f) << 8) | low;
            if !jumped {
                *position = cursor + 2;
                jumped = true;
            }
            cursor = offset;
            continue;
        }
        let start = cursor + 1;
        let end = start + length;
        labels.push(String::from_utf8_lossy(bytes.get(start..end)?).into_owned());
        cursor = end;
    }
    None
}

/// Returns `(is_response, answers)` for a DNS message.
fn parse_message(bytes: &[u8]) -> Option<(bool, Vec<Answer>)> {
    if bytes.len() < 12 {
        return None;
    }
    let flags = u16::from_be_bytes([bytes[2], bytes[3]]);
    let questions = u16::from_be_bytes([bytes[4], bytes[5]]);
    let answers = u16::from_be_bytes([bytes[6], bytes[7]]);
    let mut position = 12;
    for _ in 0..questions {
        decode_name(bytes, &mut position)?;
        read_u16(bytes, &mut position)?;
        read_u16(bytes, &mut position)?;
    }
    let mut parsed = Vec::new();
    for _ in 0..answers {
        let name = decode_name(bytes, &mut position)?;
        let rtype = read_u16(bytes, &mut position)?;
        let _class = read_u16(bytes, &mut position)?;
        let ttl = read_u32(bytes, &mut position)?;
        let length = read_u16(bytes, &mut position)? as usize;
        let rdata = bytes.get(position..position + length)?.to_vec();
        position += length;
        parsed.push(Answer {
            name,
            rtype,
            ttl,
            rdata,
        });
    }
    Some((flags & 0x8000 != 0, parsed))
}

fn srv_port(answer: &Answer) -> Option<u16> {
    if answer.rtype != TYPE_SRV || answer.rdata.len() < 6 {
        return None;
    }
    Some(u16::from_be_bytes([answer.rdata[4], answer.rdata[5]]))
}

fn free_tcp_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("an ephemeral port");
    listener.local_addr().expect("bound address").port()
}

#[test]
fn test_T_responder_lifecycle() {
    let Some(observer) = observer() else {
        eprintln!("skipped (ENV-007): the mDNS group cannot be joined on this host");
        return;
    };
    let home = TempDir::new("lifecycle");
    let requested = free_tcp_port();
    let live = start_serve(home, requested);
    let printed = startup_port(&live.startup);
    assert_eq!(
        printed, requested,
        "the startup line carries the bound port"
    );

    let mut buffer = [0u8; 9000];
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut announced = false;
    while Instant::now() < deadline {
        let Ok((size, _from)) = observer.recv_from(&mut buffer) else {
            continue;
        };
        let Some((is_response, answers)) = parse_message(&buffer[..size]) else {
            continue;
        };
        if !is_response {
            continue;
        }
        if answers.iter().any(|answer| {
            srv_port(answer) == Some(printed) && answer.name.ends_with("_mapfi-probe._tcp.local.")
        }) {
            announced = true;
            break;
        }
    }
    assert!(
        announced,
        "an announcement carries SRV for the bound port {printed}"
    );

    let (stderr, status) = live.stop();
    assert!(status.success(), "SIGINT exits 0; stderr: {stderr}");

    let mut withdrew = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let Ok((size, _)) = observer.recv_from(&mut buffer) else {
            continue;
        };
        let Some((is_response, answers)) = parse_message(&buffer[..size]) else {
            continue;
        };
        if !is_response || answers.is_empty() {
            continue;
        }
        if answers
            .iter()
            .filter_map(srv_port)
            .any(|port| port == printed)
            && answers
                .iter()
                .filter(|answer| answer.rtype == TYPE_SRV)
                .all(|answer| answer.ttl == 0)
        {
            withdrew = true;
            break;
        }
    }
    assert!(withdrew, "a goodbye withdraws the SRV record at TTL 0");
}
