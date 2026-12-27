//! Command surface: argument parsing, listener lifecycle, the selftest probes
//! and the JSON conformance report.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use bytes::Bytes;
use clap::{Args, Parser, Subcommand};
use http_body_util::BodyExt;
use hyper::client::conn::http1::SendRequest;
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::config::{self, Config, Overrides};
use crate::discovery::{self, MulticastStatus};
use crate::http::{
    self, AppState, CONTENT_TYPE_JSON, CONTENT_TYPE_OCTETS, HEADER_VALUE, PROTOCOL_HEADER,
};
use crate::protocol::{DEFAULT_BYTES, MAX_BYTES, MIN_BYTES, PROTOCOL_VERSION, WARMUP_BYTES};
use crate::service::{LocalService, ProbeService};

/// Process name used by every diagnostic line.
pub const BIN_NAME: &str = "mapfi-server";

#[derive(Debug, Parser)]
#[command(
    name = "mapfi-server",
    version,
    about = "MapFi measurement server: v1 HTTP protocol core, config and selftest",
    args_override_self = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Serve the v1 HTTP protocol core.
    Serve(ServeArgs),
    /// Start an ephemeral listener, exercise the endpoints and print a JSON report.
    Selftest(SelftestArgs),
}

#[derive(Debug, Args)]
struct ServeArgs {
    /// Path of the config file.
    #[arg(long, value_name = "PATH")]
    config: Option<PathBuf>,
    /// TCP port to bind; 0 asks the OS for an ephemeral port.
    #[arg(long, value_name = "N")]
    port: Option<String>,
    /// Display name advertised in hello.
    #[arg(long, value_name = "TEXT")]
    name: Option<String>,
    /// Stable server identity, 32 lowercase hex characters.
    #[arg(long = "server-id", value_name = "ID")]
    server_id: Option<String>,
    /// Informational wired NIC speed; 0 omits the field.
    #[arg(long = "nic-mbps", value_name = "N")]
    nic_mbps: Option<String>,
}

#[derive(Debug, Args)]
struct SelftestArgs {
    /// Path of the config file.
    #[arg(long, value_name = "PATH")]
    config: Option<PathBuf>,
}

/// Parses the command line and runs one command; the returned value is the
/// process exit status.
pub fn run() -> i32 {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return parse_failure(error),
    };
    match cli.command {
        Some(Command::Serve(args)) => serve_command(args),
        Some(Command::Selftest(args)) => selftest_command(args),
        None => {
            let mut command = <Cli as clap::CommandFactory>::command();
            eprintln!("{}", command.render_usage());
            2
        }
    }
}

fn parse_failure(error: clap::Error) -> i32 {
    use clap::error::ErrorKind;
    match error.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
            let _ = error.print();
            0
        }
        kind => {
            eprintln!("{BIN_NAME}: {}", short_clap_message(kind));
            2
        }
    }
}

fn short_clap_message(kind: clap::error::ErrorKind) -> &'static str {
    use clap::error::ErrorKind;
    match kind {
        ErrorKind::UnknownArgument => "unknown option",
        ErrorKind::InvalidValue
        | ErrorKind::NoEquals
        | ErrorKind::TooManyValues
        | ErrorKind::TooFewValues
        | ErrorKind::WrongNumberOfValues => "invalid or missing option value",
        _ => "invalid command line",
    }
}

fn serve_command(args: ServeArgs) -> i32 {
    let overrides = Overrides {
        config: args.config,
        port: args.port,
        name: args.name,
        server_id: args.server_id,
        nic_mbps: args.nic_mbps,
    };
    let config = match config::load_config(&overrides) {
        Ok(config) => config,
        Err(error) => return startup_failure(&error.to_string()),
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => return startup_failure(&error.to_string()),
    };
    runtime.block_on(serve(config))
}

fn selftest_command(args: SelftestArgs) -> i32 {
    let overrides = Overrides {
        config: args.config,
        ..Overrides::default()
    };
    let config = match config::load_config(&overrides) {
        Ok(config) => config,
        Err(error) => return startup_failure(&error.to_string()),
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => return startup_failure(&error.to_string()),
    };
    runtime.block_on(selftest(config))
}

fn startup_failure(message: &str) -> i32 {
    eprintln!("{BIN_NAME}: {message}");
    2
}

async fn serve(config: Config) -> i32 {
    // Install the signal handlers before the listener exists so a signal that
    // arrives right after startup is drained instead of killing the process.
    let shutdown = install_shutdown();
    let listener = match TcpListener::bind((Ipv4Addr::UNSPECIFIED, config.port)).await {
        Ok(listener) => listener,
        Err(error) => {
            return startup_failure(&format!("cannot bind port {}: {error}", config.port))
        }
    };
    let address = match listener.local_addr() {
        Ok(address) => address,
        Err(_) => return startup_failure("cannot read the bound address"),
    };
    eprintln!("{BIN_NAME}: listening on {address}");

    // The listener's actual port is what SRV advertises, and a responder that
    // cannot start its thread never fails the server.
    let mut responder = match discovery::run_responder(address.port(), discovery_identity(&config))
    {
        Ok(responder) => Some(responder),
        Err(error) => {
            eprintln!("error: {BIN_NAME}: cannot start the mDNS responder: {error}");
            None
        }
    };

    let service: Arc<dyn ProbeService> = Arc::new(LocalService::new(&config));
    let state = Arc::new(AppState::new(service));
    let mut stopping = shutdown.clone();
    let serving = tokio::spawn(http::serve(listener, state, shutdown));

    // Orderly handoff: wait for the signal, send the goodbye, then let the
    // HTTP side drain its connections.
    let _ = stopping.changed().await;
    if let Some(responder) = responder.as_mut() {
        responder.shutdown();
    }
    let _ = serving.await;
    0
}

fn discovery_identity(config: &Config) -> discovery::Identity {
    let default_name = config::sanitize_name(&gethostname::gethostname().to_string_lossy());
    let name = if config.name == default_name {
        None
    } else {
        Some(config.name.clone())
    };
    discovery::Identity {
        server_id: config.server_id.clone(),
        name,
    }
}

fn install_shutdown() -> watch::Receiver<bool> {
    let (sender, receiver) = watch::channel(false);
    let mut ctrlc_sender = Some(sender.clone());
    let _ = ctrlc::set_handler(move || {
        if let Some(sender) = ctrlc_sender.take() {
            let _ = sender.send(true);
        }
    });
    #[cfg(unix)]
    {
        let term_sender = sender.clone();
        tokio::spawn(async move {
            use tokio::signal::unix::{signal, SignalKind};
            if let Ok(mut term) = signal(SignalKind::terminate()) {
                term.recv().await;
                let _ = term_sender.send(true);
            }
        });
    }
    drop(sender);
    receiver
}

async fn selftest(config: Config) -> i32 {
    let listener = match TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await {
        Ok(listener) => listener,
        Err(error) => return startup_failure(&format!("cannot bind an ephemeral port: {error}")),
    };
    let port = match listener.local_addr() {
        Ok(address) => address.port(),
        Err(_) => return startup_failure("cannot read the bound address"),
    };

    let identity = discovery_identity(&config);
    let multicast = discovery::observe_multicast();
    let txt = discovery::records::build_txt(&identity, identity.name.as_deref());

    let service: Arc<dyn ProbeService> = Arc::new(LocalService::new(&config));
    let state = Arc::new(AppState::new(service));
    let (sender, receiver) = watch::channel(false);
    let server = tokio::spawn(http::serve(listener, state, receiver));

    let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    let mut observations = probe_all(address).await;
    observations.discovery = multicast;
    observations.txt = txt;
    let report = build_selftest_report(&observations, &GOLDEN);

    let _ = sender.send(true);
    if server.await.is_err() {
        return startup_failure("selftest listener failed");
    }

    match serde_json::to_string(&report) {
        Ok(json) => println!("{json}"),
        Err(_) => return startup_failure("cannot serialize the conformance report"),
    }
    selftest_exit_code(&report)
}

/// Every expected digest the conformance report compares against.
#[derive(Debug, Clone, Copy)]
pub struct ExpectedDigests {
    pub default_sha256: &'static str,
    pub min_sha256: &'static str,
}

/// `INTERFACE.md` §15.1 golden digests.
pub const GOLDEN: ExpectedDigests = ExpectedDigests {
    default_sha256: "52e635b324646a8e70a328efa85a66e9ba26bfb32022615e28748983c94cef67",
    min_sha256: "2c4419c3928dfa611bb704708ec327c7f940e147cd6326e76a76663b8db28e07",
};

/// One observed HTTP response, reduced to what the report checks.
#[derive(Debug, Clone)]
pub struct Observed {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

impl Observed {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    fn content_length(&self) -> Option<u64> {
        self.header("content-length").and_then(|v| v.parse().ok())
    }

    fn digest(&self) -> String {
        hex::encode(Sha256::digest(&self.body))
    }
}

/// Raw observations of one selftest run.
#[derive(Debug, Clone)]
pub struct Observations {
    pub hello: Result<Observed, String>,
    pub pings: Vec<Result<Observed, String>>,
    pub download_default: Result<Observed, String>,
    pub download_min: Result<Observed, String>,
    /// Runtime multicast capability of this host, observed without a peer.
    pub discovery: MulticastStatus,
    /// The TXT strings of this run's identity, built without a socket.
    pub txt: Vec<String>,
}

impl Observations {
    fn unreachable(detail: &str) -> Self {
        Self {
            hello: Err(detail.to_string()),
            pings: vec![Err(detail.to_string())],
            download_default: Err(detail.to_string()),
            download_min: Err(detail.to_string()),
            discovery: MulticastStatus::degraded("not observed"),
            txt: Vec::new(),
        }
    }
}

/// One conformance check of the report.
#[derive(Debug, Clone, Serialize)]
pub struct SelftestCheck {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
}

/// The JSON report printed by `mapfi-server selftest`.
#[derive(Debug, Clone, Serialize)]
pub struct SelftestReport {
    pub protocol: u32,
    pub ok: bool,
    /// The report-level verdict restated as a predicate (`F-SCM-all-ok`): true
    /// exactly when every `checks[].ok` is true and a `discovery` entry is
    /// present and ok. A degraded discovery entry is a passing entry, so it
    /// keeps this true; only a failing or absent entry clears it.
    pub all_ok: bool,
    pub checks: Vec<SelftestCheck>,
}

/// Recomputes the report-level verdict from its parts.
///
/// `discovery` is the report's `discovery` entry when one is present. The
/// report always emits it, so `all_ok` equals [`SelftestReport::ok`] for a real
/// run; the parameter exists so the absent case — which no real report emits —
/// can be exercised on a synthetic `checks` vector.
pub fn all_ok(checks: &[SelftestCheck], discovery: Option<&SelftestCheck>) -> bool {
    checks.iter().all(|check| check.ok) && discovery.is_some_and(|entry| entry.ok)
}

/// Process exit status of a selftest run: `0` exactly when the report is ok.
pub fn selftest_exit_code(report: &SelftestReport) -> i32 {
    if report.ok {
        0
    } else {
        1
    }
}

/// Builds the report from raw observations and an expected-digest table.
pub fn build_selftest_report(
    observed: &Observations,
    expected: &ExpectedDigests,
) -> SelftestReport {
    let checks = vec![
        hello_status(observed),
        hello_headers(observed),
        hello_fields(observed),
        ping_status(observed),
        ping_fields(observed),
        download_status(observed),
        download_headers(observed),
        download_length(observed),
        download_hash(observed, expected),
        download_min_hash(observed, expected),
        discovery::degraded_status(observed.discovery.ok, &observed.discovery.reason),
        txt_check(&observed.txt),
    ];
    let ok = checks.iter().all(|check| check.ok);
    let discovery = checks.iter().find(|check| check.name == "discovery");
    let all_ok = all_ok(&checks, discovery);
    SelftestReport {
        protocol: PROTOCOL_VERSION,
        ok,
        all_ok,
        checks,
    }
}

/// The `txt` entry: the TXT strings of this identity in the golden order,
/// asserted without opening a socket (`F-SMR-selftest-txt`).
fn txt_check(txt: &[String]) -> SelftestCheck {
    match validate_txt(txt) {
        Ok(()) => outcome("txt", true, ""),
        Err(detail) => outcome("txt", false, &detail),
    }
}

fn validate_txt(txt: &[String]) -> Result<(), String> {
    if txt.len() != 3 && txt.len() != 4 {
        return Err("TXT does not carry three or four strings".to_string());
    }
    if txt[0] != discovery::records::TXT_V {
        return Err("TXT does not start with v=1".to_string());
    }
    let Some(id) = txt[1].strip_prefix("id=") else {
        return Err("TXT does not carry id second".to_string());
    };
    let id_ok = id.len() == 32
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if !id_ok {
        return Err("TXT id is not 32 lowercase hex characters".to_string());
    }
    if txt[2] != discovery::records::TXT_PROTO {
        return Err("TXT does not carry proto third".to_string());
    }
    if txt.len() == 4 {
        let Some(name) = txt[3].strip_prefix("name=") else {
            return Err("TXT does not carry name fourth".to_string());
        };
        if name.is_empty()
            || name.len() > discovery::records::INSTANCE_MAX
            || name.chars().any(char::is_control)
        {
            return Err("TXT name is empty, over-long or carries a control character".to_string());
        }
    }
    if discovery::records::txt_size(txt) >= discovery::records::TXT_MAX {
        return Err("TXT total size is not under 400 bytes".to_string());
    }
    Ok(())
}

fn observed_or_detail(
    result: &Result<Observed, String>,
    name: &'static str,
) -> Result<Observed, SelftestCheck> {
    result.clone().map_err(|detail| SelftestCheck {
        name,
        ok: false,
        detail,
    })
}

fn hello_status(observed: &Observations) -> SelftestCheck {
    let name = "hello.status";
    match observed_or_detail(&observed.hello, name) {
        Ok(response) => outcome(name, response.status == 200, "status was not 200"),
        Err(failed) => failed,
    }
}

fn hello_headers(observed: &Observations) -> SelftestCheck {
    let name = "hello.headers";
    let response = match observed_or_detail(&observed.hello, name) {
        Ok(response) => response,
        Err(failed) => return failed,
    };
    let ok = response.header("content-type") == Some(CONTENT_TYPE_JSON)
        && response.header("cache-control") == Some("no-store")
        && response.header(PROTOCOL_HEADER) == Some(HEADER_VALUE)
        && response.content_length() == Some(response.body.len() as u64);
    outcome(name, ok, "hello headers do not match the contract")
}

fn hello_fields(observed: &Observations) -> SelftestCheck {
    let name = "hello.fields";
    let response = match observed_or_detail(&observed.hello, name) {
        Ok(response) => response,
        Err(failed) => return failed,
    };
    match check_hello_fields(&response.body) {
        Ok(()) => outcome(name, true, ""),
        Err(detail) => outcome(name, false, &detail),
    }
}

fn ping_status(observed: &Observations) -> SelftestCheck {
    let name = "ping.status";
    let all_ok = observed.pings.len() == 3
        && observed
            .pings
            .iter()
            .all(|result| matches!(result, Ok(response) if response.status == 200));
    outcome(name, all_ok, "three 200 responses are required")
}

fn ping_fields(observed: &Observations) -> SelftestCheck {
    let name = "ping.fields";
    let mut previous: Option<i64> = None;
    for result in &observed.pings {
        let Ok(response) = result else {
            return outcome(name, false, "a ping request failed");
        };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&response.body) else {
            return outcome(name, false, "a ping body is not JSON");
        };
        if value["ok"] != serde_json::Value::Bool(true) {
            return outcome(name, false, "ping ok is not true");
        }
        let Some(time) = value["server_time_ms"].as_i64() else {
            return outcome(name, false, "server_time_ms is missing");
        };
        if let Some(previous) = previous {
            if time < previous {
                return outcome(name, false, "server_time_ms decreased");
            }
        }
        previous = Some(time);
    }
    outcome(name, previous.is_some(), "no ping was observed")
}

fn download_status(observed: &Observations) -> SelftestCheck {
    let name = "download.status";
    match observed_or_detail(&observed.download_default, name) {
        Ok(response) => outcome(name, response.status == 200, "status was not 200"),
        Err(failed) => failed,
    }
}

fn download_headers(observed: &Observations) -> SelftestCheck {
    let name = "download.headers";
    let response = match observed_or_detail(&observed.download_default, name) {
        Ok(response) => response,
        Err(failed) => return failed,
    };
    let ok = response.header("content-type") == Some(CONTENT_TYPE_OCTETS)
        && response.header("cache-control") == Some("no-store")
        && response.header(PROTOCOL_HEADER) == Some(HEADER_VALUE)
        && response.header("content-encoding").is_none()
        && response.content_length() == Some(response.body.len() as u64);
    outcome(name, ok, "download headers do not match the contract")
}

fn download_length(observed: &Observations) -> SelftestCheck {
    let name = "download.length";
    match observed_or_detail(&observed.download_default, name) {
        Ok(response) => outcome(
            name,
            response.body.len() == DEFAULT_BYTES,
            "the default body is not 8388608 bytes",
        ),
        Err(failed) => failed,
    }
}

fn download_hash(observed: &Observations, expected: &ExpectedDigests) -> SelftestCheck {
    let name = "download.hash";
    match observed_or_detail(&observed.download_default, name) {
        Ok(response) => outcome(
            name,
            response.digest() == expected.default_sha256,
            "the default body digest does not match the golden vector",
        ),
        Err(failed) => failed,
    }
}

fn download_min_hash(observed: &Observations, expected: &ExpectedDigests) -> SelftestCheck {
    let name = "download.hash-1k";
    match observed_or_detail(&observed.download_min, name) {
        Ok(response) => outcome(
            name,
            response.body.len() == MIN_BYTES && response.digest() == expected.min_sha256,
            "the minimum body digest does not match the golden vector",
        ),
        Err(failed) => failed,
    }
}

fn outcome(name: &'static str, ok: bool, failure: &str) -> SelftestCheck {
    SelftestCheck {
        name,
        ok,
        detail: if ok {
            String::new()
        } else {
            failure.to_string()
        },
    }
}

fn check_hello_fields(body: &[u8]) -> Result<(), String> {
    let value: serde_json::Value =
        serde_json::from_slice(body).map_err(|_| "body is not JSON".to_string())?;
    if value["protocol"].as_u64() != Some(u64::from(PROTOCOL_VERSION)) {
        return Err("protocol is not 1".to_string());
    }
    let id = value["server_id"]
        .as_str()
        .ok_or_else(|| "server_id is missing".to_string())?;
    let id_ok = id.len() == 32
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if !id_ok {
        return Err("server_id is not 32 lowercase hex characters".to_string());
    }
    let name = value["name"].as_str().unwrap_or_default();
    if name.is_empty() || name.chars().count() > 63 {
        return Err("name is empty or longer than 63 characters".to_string());
    }
    let capabilities: Vec<&str> = value["capabilities"]
        .as_array()
        .map(|entries| entries.iter().filter_map(|entry| entry.as_str()).collect())
        .unwrap_or_default();
    if capabilities != ["download", "ping"] {
        return Err("capabilities are not the sorted v1 set".to_string());
    }
    let limits = &value["limits"];
    for (key, expected) in [
        ("min_bytes", MIN_BYTES),
        ("max_bytes", MAX_BYTES),
        ("default_bytes", DEFAULT_BYTES),
        ("warmup_bytes", WARMUP_BYTES),
    ] {
        if limits[key].as_u64() != Some(expected as u64) {
            return Err(format!("limits.{key} does not match"));
        }
    }
    Ok(())
}

struct ProbeClient {
    sender: SendRequest<http_body_util::Full<Bytes>>,
    _driver: JoinHandle<()>,
}

impl ProbeClient {
    async fn connect(address: SocketAddr) -> Result<Self, String> {
        let stream = TcpStream::connect(address)
            .await
            .map_err(|error| error.to_string())?;
        let (sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|error| error.to_string())?;
        let driver = tokio::spawn(async move {
            let _ = connection.await;
        });
        Ok(Self {
            sender,
            _driver: driver,
        })
    }

    async fn get(&mut self, path: &str) -> Result<Observed, String> {
        let request = Request::builder()
            .method(Method::GET)
            .uri(path)
            .header(PROTOCOL_HEADER, HEADER_VALUE)
            .body(http_body_util::Full::new(Bytes::new()))
            .map_err(|error| error.to_string())?;
        // The connection may still be finishing the previous response; a request
        // sent before it is ready again fails at once.
        self.sender
            .ready()
            .await
            .map_err(|error| error.to_string())?;
        let response = self
            .sender
            .send_request(request)
            .await
            .map_err(|error| error.to_string())?;
        let status = response.status().as_u16();
        let mut headers = BTreeMap::new();
        for (name, value) in response.headers() {
            headers.insert(
                name.as_str().to_ascii_lowercase(),
                value.to_str().unwrap_or_default().to_string(),
            );
        }
        let body = response
            .into_body()
            .collect()
            .await
            .map_err(|error| error.to_string())?
            .to_bytes()
            .to_vec();
        Ok(Observed {
            status,
            headers,
            body,
        })
    }
}

async fn probe_all(address: SocketAddr) -> Observations {
    let mut client = match ProbeClient::connect(address).await {
        Ok(client) => client,
        Err(error) => return Observations::unreachable(&error),
    };
    let hello = client.get("/v1/hello").await;
    let mut pings = Vec::new();
    for _ in 0..3 {
        pings.push(client.get("/v1/ping").await);
    }
    let download_default = client.get("/v1/download").await;
    let download_min = client.get("/v1/download?bytes=1024").await;
    Observations {
        hello,
        pings,
        download_default,
        download_min,
        discovery: MulticastStatus::degraded("not observed"),
        txt: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    // Test names carry their Testing Plan row id verbatim (T-<row>), so the
    // convention is deliberate at this scope.
    #![allow(non_snake_case)]

    use super::*;
    use crate::protocol::{HelloResponse, Limits, PingResponse};

    fn hello_body() -> Vec<u8> {
        let hello = HelloResponse {
            protocol: PROTOCOL_VERSION,
            server_id: "0123456789abcdef0123456789abcdef".to_string(),
            name: Some("Selftest".to_string()),
            capabilities: vec!["download", "ping"],
            limits: Limits::advertised(),
            nic_mbps: Some(1000),
            server_time_ms: 1,
        };
        serde_json::to_vec(&hello).expect("hello serializes")
    }

    fn ping_body(time: i64) -> Vec<u8> {
        serde_json::to_vec(&PingResponse {
            ok: true,
            server_time_ms: time,
        })
        .expect("ping serializes")
    }

    fn response(status: u16, headers: &[(&str, String)], body: Vec<u8>) -> Observed {
        let mut map = BTreeMap::new();
        for (name, value) in headers {
            map.insert(name.to_ascii_lowercase(), value.clone());
        }
        Observed {
            status,
            headers: map,
            body,
        }
    }

    fn download_headers(body: &[u8]) -> Vec<(&'static str, String)> {
        vec![
            ("content-type", CONTENT_TYPE_OCTETS.to_string()),
            ("cache-control", "no-store".to_string()),
            (PROTOCOL_HEADER, HEADER_VALUE.to_string()),
            ("content-length", body.len().to_string()),
        ]
    }

    fn healthy_observations() -> Observations {
        let hello = hello_body();
        let hello_headers = vec![
            ("content-type", CONTENT_TYPE_JSON.to_string()),
            ("cache-control", "no-store".to_string()),
            (PROTOCOL_HEADER, HEADER_VALUE.to_string()),
            ("content-length", hello.len().to_string()),
        ];
        let default_body = crate::protocol::payload(DEFAULT_BYTES);
        let min_body = crate::protocol::payload(MIN_BYTES);
        Observations {
            hello: Ok(response(200, &hello_headers, hello)),
            pings: (1..=3)
                .map(|time| Ok(response(200, &[], ping_body(time))))
                .collect(),
            download_default: Ok(response(
                200,
                &download_headers(&default_body),
                default_body,
            )),
            download_min: Ok(response(200, &download_headers(&min_body), min_body)),
            discovery: MulticastStatus::active(),
            txt: healthy_txt(),
        }
    }

    fn healthy_txt() -> Vec<String> {
        discovery::records::build_txt(
            &discovery::Identity {
                server_id: "0123456789abcdef0123456789abcdef".to_string(),
                name: Some("Study NUC".to_string()),
            },
            Some("Study NUC"),
        )
    }

    #[test]
    fn test_T_selftest_fail_unit_wrong_digest() {
        let observed = healthy_observations();
        let wrong = ExpectedDigests {
            default_sha256: "0000000000000000000000000000000000000000000000000000000000000000",
            min_sha256: GOLDEN.min_sha256,
        };
        let failed = build_selftest_report(&observed, &wrong);
        assert!(!failed.ok);
        let hash = failed
            .checks
            .iter()
            .find(|check| check.name == "download.hash")
            .expect("download.hash is reported");
        assert!(!hash.ok);
        assert!(!hash.detail.is_empty());
        assert_eq!(selftest_exit_code(&failed), 1);

        let passed = build_selftest_report(&observed, &GOLDEN);
        assert!(passed.ok, "checks: {:?}", passed.checks);
        assert_eq!(selftest_exit_code(&passed), 0);
        assert_eq!(passed.checks.len(), 12);
        assert!(passed.checks.iter().all(|check| check.detail.is_empty()));
    }

    #[test]
    fn test_T_selftest_fail_unit_unreachable_listener() {
        let observed = Observations::unreachable("connection refused");
        let report = build_selftest_report(&observed, &GOLDEN);
        assert!(!report.ok);
        assert_eq!(selftest_exit_code(&report), 1);
        let http_checks: Vec<&SelftestCheck> = report
            .checks
            .iter()
            .filter(|check| check.name != "discovery" && check.name != "txt")
            .collect();
        assert_eq!(http_checks.len(), 10);
        assert!(
            http_checks.iter().all(|check| !check.ok),
            "checks: {:?}",
            report.checks
        );
        assert!(
            report
                .checks
                .iter()
                .any(|check| check.detail == "connection refused"),
            "checks: {:?}",
            report.checks
        );
    }

    #[test]
    fn test_T_selftest_json_unit_failing_check_still_prints_full_object() {
        let observed = healthy_observations();
        let wrong = ExpectedDigests {
            default_sha256: "zzz",
            min_sha256: GOLDEN.min_sha256,
        };
        let report = build_selftest_report(&observed, &wrong);
        let json = serde_json::to_value(&report).expect("report serializes");
        assert_eq!(json["protocol"], 1);
        assert_eq!(json["ok"], false);
        assert_eq!(json["checks"].as_array().map(Vec::len), Some(12));
        for check in json["checks"].as_array().expect("checks array") {
            assert!(check["name"].is_string());
            assert!(check["ok"].is_boolean());
            assert!(check["detail"].is_string());
        }
    }

    #[test]
    fn test_T_selftest_json_unit_check_names_are_stable() {
        let report = build_selftest_report(&healthy_observations(), &GOLDEN);
        let names: Vec<&str> = report.checks.iter().map(|check| check.name).collect();
        assert_eq!(
            names,
            vec![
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
            ]
        );
    }

    #[test]
    fn test_T_selftest_degraded() {
        let mut observed = healthy_observations();
        observed.discovery = MulticastStatus::degraded("bind udp 5353: address already in use");
        let report = build_selftest_report(&observed, &GOLDEN);

        let discovery = report
            .checks
            .iter()
            .find(|check| check.name == "discovery")
            .expect("the discovery entry is reported");
        assert!(discovery.ok, "a degraded mode is a passing check");
        assert!(
            discovery
                .detail
                .starts_with("degraded: bind udp 5353: address already in use"),
            "the detail names the reason: {}",
            discovery.detail
        );
        assert!(
            report.ok,
            "the top-level verdict stays true: {:?}",
            report.checks
        );
        assert_eq!(selftest_exit_code(&report), 0);
        assert_eq!(report.checks.len(), 12);

        observed.discovery = MulticastStatus::active();
        let active = build_selftest_report(&observed, &GOLDEN);
        let discovery = active
            .checks
            .iter()
            .find(|check| check.name == "discovery")
            .expect("the discovery entry is reported");
        assert!(discovery.ok);
        assert!(discovery.detail.is_empty(), "active carries no diagnostic");
    }

    #[test]
    fn test_T_selftest_txt_unit_txt_check_rejects_a_broken_order() {
        let mut observed = healthy_observations();
        observed.txt = vec!["proto=http/1.1".to_string(), "v=1".to_string()];
        let report = build_selftest_report(&observed, &GOLDEN);
        let txt = report
            .checks
            .iter()
            .find(|check| check.name == "txt")
            .expect("the txt entry is reported");
        assert!(!txt.ok);
        assert!(!report.ok);

        let healthy = build_selftest_report(&healthy_observations(), &GOLDEN);
        let txt = healthy
            .checks
            .iter()
            .find(|check| check.name == "txt")
            .expect("the txt entry is reported");
        assert!(txt.ok);
        assert!(txt.detail.is_empty());
    }

    #[test]
    fn test_T_hello_fields_unit_report_rejects_bad_hello() {
        let mut observed = healthy_observations();
        observed.hello = Ok(response(
            200,
            &[
                ("content-type", CONTENT_TYPE_JSON.to_string()),
                ("cache-control", "no-store".to_string()),
                (PROTOCOL_HEADER, HEADER_VALUE.to_string()),
            ],
            br#"{"protocol":1,"server_id":"nope","name":"x","capabilities":["ping","download"],"limits":{"min_bytes":1024,"max_bytes":1,"default_bytes":1,"warmup_bytes":1}}"#.to_vec(),
        ));
        let report = build_selftest_report(&observed, &GOLDEN);
        assert!(!report.ok);
        let fields = report
            .checks
            .iter()
            .find(|check| check.name == "hello.fields")
            .expect("hello.fields is reported");
        assert!(!fields.ok);
    }

    #[test]
    fn test_T_ping_unit_report_rejects_decreasing_time() {
        let mut observed = healthy_observations();
        observed.pings = vec![
            Ok(response(200, &[], ping_body(10))),
            Ok(response(200, &[], ping_body(9))),
            Ok(response(200, &[], ping_body(11))),
        ];
        let report = build_selftest_report(&observed, &GOLDEN);
        assert!(!report.ok);
        let fields = report
            .checks
            .iter()
            .find(|check| check.name == "ping.fields")
            .expect("ping.fields is reported");
        assert!(!fields.ok);
    }

    #[test]
    fn test_T_upstream_wiring_unit_all_ok_restates_the_verdict() {
        let healthy = build_selftest_report(&healthy_observations(), &GOLDEN);
        assert!(healthy.all_ok, "a green report is all-ok");
        assert_eq!(healthy.all_ok, healthy.ok, "the two verdicts agree");
        let discovery = healthy
            .checks
            .iter()
            .find(|check| check.name == "discovery")
            .cloned()
            .expect("the real report always carries discovery");
        assert_eq!(all_ok(&healthy.checks, Some(&discovery)), healthy.ok);

        // A failing check clears the verdict.
        let mut failing = healthy.checks.clone();
        let ping = failing
            .iter_mut()
            .find(|check| check.name == "ping.status")
            .expect("ping.status is reported");
        ping.ok = false;
        assert!(!all_ok(&failing, Some(&discovery)));
        let failed = build_selftest_report(
            &healthy_observations(),
            &ExpectedDigests {
                default_sha256: "0000000000000000000000000000000000000000000000000000000000000000",
                min_sha256: GOLDEN.min_sha256,
            },
        );
        assert!(!failed.all_ok);
        assert_eq!(failed.all_ok, failed.ok);

        // A degraded discovery entry is a passing entry and keeps the verdict.
        let mut degraded_observations = healthy_observations();
        degraded_observations.discovery =
            MulticastStatus::degraded("bind udp 5353: address already in use");
        let degraded = build_selftest_report(&degraded_observations, &GOLDEN);
        let entry = degraded
            .checks
            .iter()
            .find(|check| check.name == "discovery")
            .expect("discovery is reported");
        assert!(entry.ok);
        assert!(entry.detail.starts_with("degraded:"));
        assert!(all_ok(&degraded.checks, Some(entry)));
        assert!(degraded.all_ok, "a degraded mode is not a matrix failure");

        // An absent discovery entry cannot be all-ok (no real report emits it).
        assert!(!all_ok(&healthy.checks, None));
    }
}
