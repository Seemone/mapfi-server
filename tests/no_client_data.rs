//! RQ-SRV-022: after a full endpoints-and-selftest run the config file, stdout
//! and stderr, and the disk hold no measurement or client data and no new file
//! beyond the stable server id. The binary writes no log file.
//!
//! Every case runs the same full run once over a real binary: `serve` on an
//! ephemeral port driving hello, three pings and the default download, then
//! `mapfi-server selftest` as a CLI. The child's working directory is an
//! isolated temp directory, so `target/`, `coverage.json` and `*.profraw` stay
//! outside the compared tree.

// Test names carry their Testing Plan row id verbatim (T-<row>).
#![allow(non_snake_case)]

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_mapfi-server");
const PROTOCOL_HEADER: &str = "x-mapfi-protocol";
/// The §15.1 full-body digests: a byte count or digest in a log would mean the
/// download was traced.
const GOLDEN_DIGESTS: [&str; 2] = [
    "52e635b324646a8e70a328efa85a66e9ba26bfb32022615e28748983c94cef67",
    "2c4419c3928dfa611bb704708ec327c7f940e147cd6326e76a76663b8db28e07",
];

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempTree {
    path: PathBuf,
}

impl TempTree {
    fn new(tag: &str) -> Self {
        let unique = format!(
            "mapfi-no-data-{tag}-{}-{}",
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

/// Every path below `root`, relative and `/`-separated, files and directories.
fn snapshot(root: &Path) -> BTreeSet<String> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeSet<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(relative);
            if path.is_dir() {
                walk(root, &path, out);
            }
        }
    }
    let mut entries = BTreeSet::new();
    walk(root, root, &mut entries);
    entries
}

/// What one full run wrote and the tree snapshots around it.
struct FullRun {
    /// Keeps the run's temp tree alive for as long as its snapshots are read.
    _root: TempTree,
    config_path: PathBuf,
    config_dir_before: BTreeSet<String>,
    config_dir_after: BTreeSet<String>,
    work_dir_before: BTreeSet<String>,
    work_dir_after: BTreeSet<String>,
    /// Everything `serve` and the CLI `selftest` wrote to stdout and stderr.
    output: String,
    selftest_stdout: String,
}

fn env_pairs(root: &Path, config_path: &Path) -> Vec<(String, String)> {
    let mut pairs = vec![
        ("HOME".to_string(), root.to_string_lossy().to_string()),
        (
            "XDG_CONFIG_HOME".to_string(),
            root.join("xdg").to_string_lossy().to_string(),
        ),
        (
            "MAPFI_CONFIG".to_string(),
            config_path.to_string_lossy().to_string(),
        ),
    ];
    if let Ok(profile) = std::env::var("LLVM_PROFILE_FILE") {
        pairs.push(("LLVM_PROFILE_FILE".to_string(), profile));
    }
    pairs
}

fn apply_env(command: &mut Command, env: &[(String, String)]) {
    command.env_clear();
    for (key, value) in env {
        command.env(key, value);
    }
    command.stdin(Stdio::null());
}

struct Session {
    reader: BufReader<ChildStderr>,
    child: Child,
}

impl Session {
    fn stop(&mut self) -> (String, String) {
        terminate(&mut self.child);
        let mut stderr = String::new();
        let _ = self.reader.read_to_string(&mut stderr);
        let mut stdout = String::new();
        if let Some(mut pipe) = self.child.stdout.take() {
            let _ = pipe.read_to_string(&mut stdout);
        }
        (stderr, stdout)
    }
}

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

/// One full run: serve every endpoint, then the CLI selftest, around tree
/// snapshots. The child's working directory is an isolated empty directory.
fn full_run(tag: &str) -> FullRun {
    let root = TempTree::new(tag);
    let config_dir = root.join("config");
    let work_dir = root.join("work");
    std::fs::create_dir_all(&config_dir).expect("config dir");
    std::fs::create_dir_all(&work_dir).expect("work dir");
    let config_path = config_dir.join("config.toml");
    let env = env_pairs(&root, &config_path);

    let mut command = Command::new(BIN);
    apply_env(&mut command, &env);
    command
        .arg("serve")
        .arg("--port")
        .arg("0")
        .current_dir(&work_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn mapfi-server serve");
    let stderr = child.stderr.take().expect("stderr piped");
    let mut session = Session {
        reader: BufReader::new(stderr),
        child,
    };

    let mut startup = String::new();
    loop {
        let mut line = String::new();
        let read = session
            .reader
            .read_line(&mut line)
            .expect("read startup line");
        if read == 0 {
            panic!("server exited before reporting its listener: {startup}");
        }
        startup.push_str(&line);
        if line.contains("listening on ") {
            break;
        }
        assert!(startup.len() < 4096, "no startup line: {startup}");
    }
    let marker = "listening on ";
    let addr: SocketAddr = startup[startup.find(marker).expect("address") + marker.len()..]
        .trim()
        .parse()
        .expect("ip:port");

    // Baseline: the config file exists (the stable id was created at startup).
    let config_dir_before = snapshot(&config_dir);
    let work_dir_before = snapshot(&work_dir);

    // A full pass over the endpoints on one keep-alive connection.
    let mut stream = TcpStream::connect(addr).expect("connect");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(120)))
        .expect("read timeout");
    let mut responses = Vec::new();
    for path in [
        "/v1/hello",
        "/v1/ping",
        "/v1/ping",
        "/v1/ping",
        "/v1/download",
        "/v1/download?bytes=1024",
    ] {
        let request =
            format!("GET {path} HTTP/1.1\r\nHost: mapfi.test\r\nX-Mapfi-Protocol: 1\r\n\r\n");
        stream.write_all(request.as_bytes()).expect("write request");
        let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
        let mut line = String::new();
        reader.read_line(&mut line).expect("status line");
        assert!(line.starts_with("HTTP/1.1 200"), "{path} answered {line:?}");
        let mut length = 0_usize;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).expect("header line");
            let text = header.trim_end();
            if text.is_empty() {
                break;
            }
            if let Some((name, value)) = text.split_once(':') {
                if name.trim().eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().expect("numeric length");
                }
                if name.trim().eq_ignore_ascii_case(PROTOCOL_HEADER) {
                    assert_eq!(value.trim(), "1", "every response echoes the protocol");
                }
            }
        }
        let mut body = vec![0_u8; length];
        reader.read_exact(&mut body).expect("body");
        responses.push(length);
    }
    assert!(responses[0] > 0, "hello answered a body");
    assert_eq!(
        responses[4], 8_388_608,
        "the full run downloads the default payload"
    );

    // The CLI selftest is part of the full run.
    let mut command = Command::new(BIN);
    apply_env(&mut command, &env);
    command
        .arg("selftest")
        .current_dir(&work_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let selftest = command.output().expect("run mapfi-server selftest");
    assert!(
        selftest.status.success(),
        "selftest exits 0; stderr: {}",
        String::from_utf8_lossy(&selftest.stderr)
    );

    let config_dir_after = snapshot(&config_dir);
    let work_dir_after = snapshot(&work_dir);
    let (stderr, stdout) = session.stop();
    let output = format!(
        "{startup}{stderr}{}{}{}",
        stdout,
        String::from_utf8_lossy(&selftest.stdout),
        String::from_utf8_lossy(&selftest.stderr)
    );

    FullRun {
        _root: root,
        config_path,
        config_dir_before,
        config_dir_after,
        work_dir_before,
        work_dir_after,
        output,
        selftest_stdout: String::from_utf8_lossy(&selftest.stdout).to_string(),
    }
}

fn assert_no_measurement_data(text: &str) {
    for digest in GOLDEN_DIGESTS {
        assert!(
            !text.contains(digest),
            "no downloaded payload digest appears in the run's output"
        );
    }
    for marker in ["bytes=", "GET /v1", "8388608", "127.0.0.1"] {
        assert!(
            !text.contains(marker),
            "no request or client identity appears ({marker})"
        );
    }
}

#[test]
fn test_T_no_data_config() {
    let run = full_run("config");
    assert_eq!(
        run.config_dir_before, run.config_dir_after,
        "the config directory gains no file"
    );
    assert_eq!(
        run.config_dir_after,
        BTreeSet::from(["config.toml".to_string()]),
        "only the config file is written under the config directory"
    );

    let text = std::fs::read_to_string(&run.config_path).expect("the config file exists");
    let parsed: toml::Value = toml::from_str(&text).expect("the config file is TOML");
    let table: BTreeMap<&str, &toml::Value> = parsed
        .as_table()
        .expect("config table")
        .iter()
        .map(|(key, value)| (key.as_str(), value))
        .collect();
    assert_eq!(
        table.keys().copied().collect::<Vec<_>>(),
        vec!["server_id"],
        "only the stable server id is persisted"
    );
    let id = table["server_id"].as_str().expect("server_id is a string");
    assert_eq!(id.len(), 32, "the stable id is 32 hex characters");
    assert!(
        id.bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "the stable id is lowercase hex: {id}"
    );
    for marker in ["bytes", "download", "127.0.0.1", "hash", "csv"] {
        assert!(
            !text.to_lowercase().contains(marker),
            "the config holds no measurement or client data ({marker})"
        );
    }
    // The selftest report carries check names and details, never a payload.
    assert_no_measurement_data(&run.selftest_stdout);
}

#[test]
fn test_T_no_data_logs() {
    let run = full_run("logs");
    assert_no_measurement_data(&run.output);
    assert!(
        !run.output.to_lowercase().contains("csv"),
        "no measurement export appears in the output"
    );
    // The binary writes no log file: the config directory holds the config and
    // the isolated working directory stays empty.
    assert_eq!(
        run.config_dir_after,
        BTreeSet::from(["config.toml".to_string()]),
        "no log file lands beside the config"
    );
    assert!(
        run.work_dir_after.is_empty(),
        "no log file lands in the working directory: {:?}",
        run.work_dir_after
    );
    // Every diagnostic line is ASCII and free of the payload hash; the one long
    // line is the selftest report, which carries check names and no payload.
    for line in run.output.lines().filter(|line| !line.trim().is_empty()) {
        assert!(line.is_ascii(), "diagnostics are ASCII: {line}");
        if !line.trim_start().starts_with("{\"protocol\"") {
            assert!(line.len() <= 200, "diagnostics are short: {line}");
        }
    }
    let report: serde_json::Value =
        serde_json::from_str(run.selftest_stdout.trim()).expect("stdout is one JSON object");
    assert_eq!(report["protocol"], serde_json::json!(1));
    assert!(
        run.output.contains("listening on "),
        "the startup line is the log"
    );
}

#[test]
fn test_T_no_data_disk() {
    let run = full_run("disk");
    assert_eq!(
        run.work_dir_before, run.work_dir_after,
        "the isolated working directory gains no artefact"
    );
    assert!(
        run.work_dir_after.is_empty(),
        "no new file appears beside the binary: {:?}",
        run.work_dir_after
    );
    assert_eq!(
        run.config_dir_before, run.config_dir_after,
        "the only persisted artefact is the stable server id's config file"
    );
    assert_eq!(
        run.config_dir_after,
        BTreeSet::from(["config.toml".to_string()])
    );
    for relative in run.work_dir_after.iter().chain(run.config_dir_after.iter()) {
        for forbidden in ["target/", "coverage.json", ".profraw", ".log"] {
            assert!(
                !relative.contains(forbidden),
                "build and coverage artefacts stay outside the compared tree ({relative})"
            );
        }
    }
}

#[test]
fn test_T_win_doc() {
    // T-win-doc: the first-run guide names UDP 5353 and the advertised TCP
    // port and gives a user-level allow path with no elevation.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/windows-first-run.md");
    let guide = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));

    assert!(guide.contains("5353"), "the guide names UDP 5353");
    assert!(guide.contains("UDP 5353"), "the guide names UDP explicitly");
    assert!(
        guide.contains("8787"),
        "the guide names the advertised TCP port"
    );
    assert!(
        guide
            .to_lowercase()
            .contains("allow an app through windows firewall"),
        "the allow path is the user-level Windows Firewall dialog"
    );
    let lowered = guide.to_lowercase();
    assert!(
        [
            "no administrator",
            "no elevation",
            "without elevation",
            "no admin",
        ]
        .iter()
        .any(|marker| lowered.contains(marker)),
        "the guide states that no elevation is needed"
    );
    assert!(
        guide.to_lowercase().contains("unreachable"),
        "the guide states what declining the allow leaves"
    );
    assert!(
        guide.contains("manual entry"),
        "the guide covers manual entry explicitly"
    );
    // Declining the allow blocks the TCP port too, so manual entry cannot help;
    // manual entry/HTTP-only is the separate UDP-5353-unavailable mode.
    assert!(
        guide.to_lowercase().contains("does not work"),
        "the guide says manual entry does not work around a blocked port"
    );
    assert!(
        guide.to_lowercase().contains("udp 5353 unavailable"),
        "manual entry/HTTP-only is reserved for the UDP-5353-unavailable mode"
    );
    // No privileged step is documented.
    for forbidden in [
        "run as administrator",
        "netsh",
        "advfirewall",
        "elevated prompt",
        "must be installed as an administrator",
    ] {
        assert!(
            !guide.to_lowercase().contains(forbidden),
            "the guide documents no privileged step ({forbidden})"
        );
    }
}
