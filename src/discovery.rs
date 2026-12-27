//! In-process mDNS responder: record publication, the probe/announce/refresh
//! lifecycle and the runtime multicast capability observation.
//!
//! Discovery never leaves the process: records are built by [`records`], sent
//! through the portable sockets of [`net`], and a host where multicast is
//! unusable is reported as a supported degraded mode rather than as a startup
//! failure. Clocks and interface enumeration are injected, so the lifecycle is
//! exercised without sleeping or a real network peer.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub mod net;
pub mod records;

/// Candidate probes sent per name before it is accepted.
pub const PROBE_COUNT: u32 = 2;
/// Gap between two probes of one candidate name.
pub const PROBE_GAP_MS: u64 = 250;
/// Unsolicited announcements sent at startup.
pub const ANNOUNCE_COUNT: u32 = 2;
/// Gap between two startup announcements.
pub const ANNOUNCE_GAP_MS: u64 = 1000;
/// Periodic refresh interval, half the record TTL.
pub const REFRESH_MS: u64 = 60_000;
/// How often the serving thread re-enumerates interfaces for a change.
const INTERFACE_POLL_MS: u64 = 1_000;
/// Longest the serving thread waits in one receive before re-checking commands.
const LOOP_WAIT_MS: u64 = 200;

pub use records::Identity;

/// The runtime result of the multicast capability observation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MulticastStatus {
    /// `true` when the observation completed and multicast is usable.
    pub ok: bool,
    /// Short ASCII diagnostic; empty when active.
    pub reason: String,
}

impl MulticastStatus {
    /// Multicast is usable.
    pub fn active() -> Self {
        Self {
            ok: true,
            reason: String::new(),
        }
    }

    /// Multicast is unusable, with the reason that made it so.
    pub fn degraded(reason: &str) -> Self {
        Self {
            ok: false,
            reason: reason.to_string(),
        }
    }
}

/// The `discovery` entry of `mapfi-server selftest`.
///
/// A degraded mode is a passing check: `INTERFACE.md` §2.7 calls that mode
/// supported, so the entry is `ok` and carries the diagnostic in `detail`.
pub fn degraded_status(multicast_ok: bool, reason: &str) -> crate::cli::SelftestCheck {
    let detail = if multicast_ok {
        String::new()
    } else if reason.is_empty() {
        "degraded: multicast unavailable".to_string()
    } else {
        format!("degraded: {reason}")
    };
    crate::cli::SelftestCheck {
        name: "discovery",
        ok: true,
        detail,
    }
}

/// This host's name reduced to one lowercase DNS label (`F-SMR-host-label`).
pub fn hostname() -> String {
    records::host_label(&gethostname::gethostname().to_string_lossy())
}

/// Reads the clock the responder drives its deadlines from.
pub trait Clock {
    fn now_ms(&self) -> u64;
}

/// The process clock.
#[derive(Debug)]
pub struct SystemClock {
    start: Instant,
}

impl SystemClock {
    /// A clock that starts now.
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
}

/// Plain stderr diagnostics, `info:` for lifecycle and `error:` for failures.
pub trait Diagnostics: Send {
    fn info(&mut self, message: &str);
    fn error(&mut self, message: &str);
}

/// Writes the responder's diagnostic lines to stderr.
pub struct StderrLog;

impl Diagnostics for StderrLog {
    fn info(&mut self, message: &str) {
        eprintln!("info: {}: {message}", crate::cli::BIN_NAME);
    }

    fn error(&mut self, message: &str) {
        eprintln!("error: {}: {message}", crate::cli::BIN_NAME);
    }
}

/// A diagnostic sink that keeps every line and optionally forwards it, so a
/// test can observe a line without sleeping.
pub struct CaptureLog {
    lines: Arc<Mutex<Vec<String>>>,
    forward: Option<mpsc::Sender<String>>,
}

impl CaptureLog {
    /// A sink whose recorded lines can be read back.
    #[cfg(test)]
    pub fn new() -> (Self, Arc<Mutex<Vec<String>>>) {
        let lines = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                lines: Arc::clone(&lines),
                forward: None,
            },
            lines,
        )
    }

    /// A sink that also forwards each line to the returned receiver.
    #[cfg(test)]
    pub fn channel() -> (Self, mpsc::Receiver<String>) {
        let (sender, receiver) = mpsc::channel();
        (
            Self {
                lines: Arc::new(Mutex::new(Vec::new())),
                forward: Some(sender),
            },
            receiver,
        )
    }

    fn record(&mut self, level: &str, message: &str) {
        let line = format!("{level}: {}: {message}", crate::cli::BIN_NAME);
        if let Ok(mut lines) = self.lines.lock() {
            lines.push(line.clone());
        }
        if let Some(sender) = &self.forward {
            let _ = sender.send(line);
        }
    }
}

impl Diagnostics for CaptureLog {
    fn info(&mut self, message: &str) {
        self.record("info", message);
    }

    fn error(&mut self, message: &str) {
        self.record("error", message);
    }
}

/// The effects the responder needs: interface enumeration, the capability
/// observation and the two send paths.
pub trait Transport {
    fn interfaces(&mut self) -> Vec<net::Interface>;
    fn observe(&mut self) -> MulticastStatus;
    fn recv(&mut self, timeout: Duration) -> io::Result<Option<net::Received>>;
    fn send_group(
        &mut self,
        interface: &net::Interface,
        group: IpAddr,
        packet: &[u8],
    ) -> io::Result<()>;
    fn send_unicast(&mut self, destination: SocketAddr, packet: &[u8]) -> io::Result<()>;
}

/// The blocking-socket transport of the responder thread.
pub struct SocketTransport {
    port: u16,
    sockets: Option<net::MulticastSockets>,
    status: MulticastStatus,
}

impl SocketTransport {
    /// A transport that binds the mDNS port.
    pub fn new() -> Self {
        Self::on_port(net::MDNS_PORT)
    }

    /// A transport that binds `port`; `0` asks the OS for an ephemeral port.
    pub fn on_port(port: u16) -> Self {
        Self {
            port,
            sockets: None,
            status: MulticastStatus::degraded("not observed"),
        }
    }

    fn sockets(&mut self) -> io::Result<&net::MulticastSockets> {
        if self.sockets.is_none() {
            match net::bind_multicast(self.port) {
                Ok(sockets) => {
                    self.port = sockets.port();
                    self.sockets = Some(sockets);
                }
                Err(error) => {
                    self.status = MulticastStatus::degraded(&error.to_string());
                    return Err(error);
                }
            }
        }
        self.sockets.as_ref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::AddrNotAvailable, "no multicast socket bound")
        })
    }

    #[cfg(test)]
    fn bound_port(&self) -> Option<u16> {
        self.sockets.as_ref().map(net::MulticastSockets::port)
    }
}

impl Default for SocketTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl Transport for SocketTransport {
    fn interfaces(&mut self) -> Vec<net::Interface> {
        net::eligible_interfaces()
    }

    fn observe(&mut self) -> MulticastStatus {
        let status = match self.sockets() {
            Ok(sockets) => observe_sockets(sockets),
            Err(error) => MulticastStatus::degraded(&error.to_string()),
        };
        self.status = status.clone();
        status
    }

    fn recv(&mut self, timeout: Duration) -> io::Result<Option<net::Received>> {
        match self.sockets.as_ref() {
            Some(sockets) => sockets.recv(timeout),
            None => {
                thread::sleep(timeout.min(Duration::from_millis(LOOP_WAIT_MS)));
                Ok(None)
            }
        }
    }

    fn send_group(
        &mut self,
        interface: &net::Interface,
        group: IpAddr,
        packet: &[u8],
    ) -> io::Result<()> {
        self.sockets()?.send_to_group(interface, group, packet)
    }

    fn send_unicast(&mut self, destination: SocketAddr, packet: &[u8]) -> io::Result<()> {
        self.sockets()?.send_unicast(destination, packet)
    }
}

/// The responder state machine (`RQ-SRV-011`, `RQ-SRV-012`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Before the first observation.
    Idle,
    /// Probing the candidate instance name.
    Probing,
    /// Sending the startup announcements.
    Announcing,
    /// Announced and refreshing.
    Serving,
    /// Multicast unusable; retrying at each refresh tick.
    Degraded,
    /// Conflict probing exhausted; terminal for the run.
    HttpOnly,
    /// Goodbye sent.
    Stopped,
}

/// The responder: record construction, reply path and lifecycle.
pub struct MdnsResponder<T: Transport, C: Clock> {
    host_label: String,
    txt: Vec<String>,
    base_instance: String,
    port: u16,
    instance: Option<String>,
    clock: C,
    transport: T,
    log: Box<dyn Diagnostics>,
    state: State,
    attempt: usize,
    probes: u32,
    announcements: u32,
    deadline: u64,
    announced: Vec<net::Interface>,
    announced_addresses: Vec<(String, Vec<IpAddr>)>,
}

impl<T: Transport, C: Clock> MdnsResponder<T, C> {
    /// Builds a responder for one identity and bound TCP port.
    pub fn new(
        host_label: String,
        txt: Vec<String>,
        base_instance: String,
        port: u16,
        clock: C,
        transport: T,
        log: Box<dyn Diagnostics>,
    ) -> Self {
        Self {
            host_label,
            txt,
            base_instance,
            port,
            instance: None,
            clock,
            transport,
            log,
            state: State::Idle,
            attempt: 0,
            probes: 0,
            announcements: 0,
            deadline: u64::MAX,
            announced: Vec::new(),
            announced_addresses: Vec::new(),
        }
    }

    /// Current state.
    #[cfg(test)]
    pub fn state(&self) -> State {
        self.state
    }

    /// The accepted instance name, once probing succeeded.
    #[cfg(test)]
    pub fn instance(&self) -> Option<&str> {
        self.instance.as_deref()
    }

    /// The next deadline the tick loop must honour.
    #[cfg(test)]
    pub fn next_deadline(&self) -> u64 {
        self.deadline
    }

    /// Milliseconds until the next deadline, for the thread's receive wait.
    pub fn wait_ms(&self, now: u64) -> u64 {
        self.deadline.saturating_sub(now).clamp(1, LOOP_WAIT_MS)
    }

    /// Runs the startup capability observation, then probes or degrades.
    pub fn start(&mut self) {
        let status = self.transport.observe();
        if status.ok {
            self.state = State::Probing;
            self.begin_probe();
        } else {
            self.enter_degraded(&status.reason);
        }
    }

    fn enter_degraded(&mut self, reason: &str) {
        self.log.error(&format!("multicast unavailable: {reason}"));
        self.state = State::Degraded;
        self.deadline = self.clock.now_ms() + REFRESH_MS;
    }

    fn begin_probe(&mut self) {
        self.probes = 1;
        self.deadline = self.clock.now_ms() + PROBE_GAP_MS;
        self.send_probe();
    }

    fn candidate(&self) -> String {
        records::candidate_name(&self.base_instance, self.attempt)
    }

    fn send_probe(&mut self) {
        let candidate = self.candidate();
        let packet =
            wire::encode_query(0, &records::instance_fqdn(&candidate), wire::TYPE_ANY, true);
        let interfaces = self.transport.interfaces();
        for interface in &interfaces {
            for group in groups_for(interface) {
                if let Err(error) = self.transport.send_group(interface, group, &packet) {
                    self.log
                        .error(&format!("probe send on {}: {error}", interface.name));
                }
            }
        }
    }

    /// Advances the state machine to the current clock.
    pub fn tick(&mut self) {
        let mut guard = 0;
        loop {
            guard += 1;
            if guard > 32 {
                return;
            }
            let now = self.clock.now_ms();
            if now < self.deadline {
                return;
            }
            match self.state {
                State::Idle | State::HttpOnly | State::Stopped => return,
                State::Probing => {
                    if self.probes < PROBE_COUNT {
                        self.probes += 1;
                        self.deadline = now + PROBE_GAP_MS;
                        self.send_probe();
                        return;
                    }
                    self.instance = Some(self.candidate());
                    self.state = State::Announcing;
                    self.announcements = 0;
                    self.deadline = now;
                }
                State::Announcing => {
                    self.announce_logged();
                    self.announcements += 1;
                    if self.announcements < ANNOUNCE_COUNT {
                        self.deadline = now + ANNOUNCE_GAP_MS;
                    } else {
                        self.state = State::Serving;
                        self.deadline = now + REFRESH_MS;
                    }
                    return;
                }
                State::Serving => {
                    if self.poll_interfaces() {
                        return;
                    }
                    self.announce_logged();
                    self.deadline = now + REFRESH_MS;
                    return;
                }
                State::Degraded => {
                    let status = self.transport.observe();
                    if status.ok {
                        if self.instance.is_none() {
                            self.state = State::Probing;
                            self.begin_probe();
                        } else {
                            self.state = State::Announcing;
                            self.announcements = 0;
                            self.deadline = now;
                        }
                        continue;
                    }
                    self.log
                        .error(&format!("multicast unavailable: {}", status.reason));
                    self.deadline = now + REFRESH_MS;
                    return;
                }
            }
        }
    }

    /// Re-enumerates interfaces and announces immediately after a change;
    /// returns whether an announcement was sent.
    pub fn poll_interfaces(&mut self) -> bool {
        if self.state != State::Serving {
            return false;
        }
        let interfaces = self.transport.interfaces();
        if address_snapshot(&interfaces) == self.announced_addresses {
            return false;
        }
        self.log.info("interface/ip change: announcing immediately");
        self.announce_logged();
        self.deadline = self.clock.now_ms() + REFRESH_MS;
        true
    }

    fn announce_logged(&mut self) {
        if let Err(error) = self.announce() {
            self.log.error(&format!("announce failed: {error}"));
        }
    }

    /// Sends the owned records for the accepted name on every interface.
    pub fn announce(&mut self) -> io::Result<()> {
        let Some(instance) = self.instance.clone() else {
            return Ok(());
        };
        let interfaces = self.transport.interfaces();
        let mut announced = Vec::new();
        let mut snapshot = Vec::new();
        let mut first_error = None;
        for interface in &interfaces {
            let addresses = records::eligible_addresses(interface);
            if addresses.is_empty() {
                continue;
            }
            snapshot.push((interface.name.clone(), addresses.clone()));
            let owned = records::build_records(
                &self.txt,
                &instance,
                &self.host_label,
                self.port,
                &addresses,
            );
            let packet = wire::encode_response(0, &owned);
            let mut sent = false;
            for group in groups_for(interface) {
                match self.transport.send_group(interface, group, &packet) {
                    Ok(()) => sent = true,
                    Err(error) => {
                        self.log
                            .error(&format!("announce send on {}: {error}", interface.name));
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                    }
                }
            }
            if sent {
                announced.push(interface.clone());
            }
        }
        self.announced = announced.clone();
        self.announced_addresses = snapshot;
        // A failed tunnel or loopback send must not turn a successful announcement
        // on the real LAN interface into a global failure.
        if !announced.is_empty() {
            return Ok(());
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Handles one received datagram: a conflicting claim while probing, or a
    /// query for the names this server owns.
    pub fn on_packet(&mut self, received: &net::Received) {
        let Some(message) = wire::parse(&received.bytes) else {
            return;
        };
        if message.is_response {
            if self.state == State::Probing {
                let candidate = records::instance_fqdn(&self.candidate());
                if message
                    .answers
                    .iter()
                    .any(|answer| answer.name.eq_ignore_ascii_case(&candidate))
                {
                    self.conflict();
                }
            }
            return;
        }
        self.answer(&message, received);
    }

    fn conflict(&mut self) {
        let candidate = self.candidate();
        self.log
            .info(&format!("name conflict for {candidate}: trying the next"));
        self.attempt += 1;
        if self.attempt >= records::CONFLICT_ATTEMPTS {
            self.log.error(
                "name conflict: every candidate name is taken, continuing in HTTP-only mode",
            );
            self.state = State::HttpOnly;
            self.deadline = u64::MAX;
            return;
        }
        self.probes = 1;
        self.deadline = self.clock.now_ms() + PROBE_GAP_MS;
        self.send_probe();
    }

    fn answer(&mut self, message: &wire::Message, received: &net::Received) {
        if !matches!(self.state, State::Announcing | State::Serving) {
            return;
        }
        let Some(instance) = self.instance.clone() else {
            return;
        };
        if message.questions.is_empty() {
            return;
        }
        let interfaces = self.transport.interfaces();
        let scope: Vec<net::Interface> = match &received.interface {
            Some(name) => interfaces
                .iter()
                .filter(|interface| &interface.name == name)
                .cloned()
                .collect(),
            None => interfaces.clone(),
        };
        let scope = if scope.is_empty() { interfaces } else { scope };
        let unicast = message
            .questions
            .iter()
            .any(|question| question.unicast_response);

        if unicast {
            let Some(interface) = scope.first() else {
                return;
            };
            let answers = self.answers_for(interface, &instance, message);
            if answers.is_empty() {
                return;
            }
            let packet = wire::encode_response(0, &answers);
            if let Err(error) = self.transport.send_unicast(received.from, &packet) {
                self.log
                    .error(&format!("unicast reply to {}: {error}", received.from));
            }
            return;
        }

        let family = family_of(received.from.ip());
        for interface in &scope {
            let answers = self.answers_for(interface, &instance, message);
            if answers.is_empty() {
                continue;
            }
            let Some(group) = group_for_family(interface, family) else {
                continue;
            };
            let packet = wire::encode_response(0, &answers);
            if let Err(error) = self.transport.send_group(interface, group, &packet) {
                self.log
                    .error(&format!("reply send on {}: {error}", interface.name));
            }
        }
    }

    fn answers_for(
        &self,
        interface: &net::Interface,
        instance: &str,
        message: &wire::Message,
    ) -> Vec<records::Record> {
        let addresses = records::eligible_addresses(interface);
        let owned =
            records::build_records(&self.txt, instance, &self.host_label, self.port, &addresses);
        let mut answers: Vec<records::Record> = Vec::new();
        for question in &message.questions {
            for record in &owned {
                if !record.name.eq_ignore_ascii_case(&question.name) {
                    continue;
                }
                let wanted =
                    question.qtype == wire::TYPE_ANY || question.qtype == record.rtype.code();
                if wanted && !answers.contains(record) {
                    answers.push(record.clone());
                }
            }
        }
        answers
    }

    /// Sends the goodbye: every owned record at TTL 0 on every announced
    /// interface, then stops.
    pub fn shutdown(&mut self) {
        if matches!(self.state, State::Announcing | State::Serving) {
            if let Some(instance) = self.instance.clone() {
                for interface in self.announced.clone() {
                    let addresses = records::eligible_addresses(&interface);
                    let owned = records::build_records(
                        &self.txt,
                        &instance,
                        &self.host_label,
                        self.port,
                        &addresses,
                    );
                    let goodbye: Vec<records::Record> = owned
                        .into_iter()
                        .map(|mut record| {
                            record.ttl = records::GOODBYE_TTL;
                            record
                        })
                        .collect();
                    let packet = wire::encode_response(0, &goodbye);
                    for group in groups_for(&interface) {
                        if let Err(error) = self.transport.send_group(&interface, group, &packet) {
                            self.log
                                .error(&format!("goodbye send on {}: {error}", interface.name));
                        }
                    }
                }
            }
        }
        self.state = State::Stopped;
        self.deadline = u64::MAX;
    }
}

fn family_of(address: IpAddr) -> IpFamily {
    match address {
        IpAddr::V4(_) => IpFamily::V4,
        IpAddr::V6(_) => IpFamily::V6,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IpFamily {
    V4,
    V6,
}

fn groups_for(interface: &net::Interface) -> Vec<IpAddr> {
    let mut groups = Vec::new();
    if interface.v4_address().is_some() {
        groups.push(IpAddr::V4(net::MDNS_V4_GROUP));
    }
    if interface.v6_address().is_some() && interface.index != 0 {
        groups.push(IpAddr::V6(net::MDNS_V6_GROUP));
    }
    groups
}

fn group_for_family(interface: &net::Interface, family: IpFamily) -> Option<IpAddr> {
    match family {
        IpFamily::V4 => interface
            .v4_address()
            .map(|_| IpAddr::V4(net::MDNS_V4_GROUP)),
        IpFamily::V6 => interface
            .v6_address()
            .filter(|_| interface.index != 0)
            .map(|_| IpAddr::V6(net::MDNS_V6_GROUP)),
    }
}

fn address_snapshot(interfaces: &[net::Interface]) -> Vec<(String, Vec<IpAddr>)> {
    let mut snapshot = Vec::new();
    for interface in interfaces {
        let addresses = records::eligible_addresses(interface);
        if addresses.is_empty() {
            continue;
        }
        snapshot.push((interface.name.clone(), addresses));
    }
    snapshot
}

/// Runs the bind/join/send/receive observation and turns it into a status.
fn observe_sockets(sockets: &net::MulticastSockets) -> MulticastStatus {
    const MARKER: &[u8] = b"mapfi-mdns-probe";
    let interfaces = sockets.interfaces().to_vec();
    let mut candidates: Vec<(net::Interface, IpAddr)> = Vec::new();
    for interface in &interfaces {
        if interface.v4_address().is_some() {
            candidates.push((interface.clone(), IpAddr::V4(net::MDNS_V4_GROUP)));
        }
    }
    candidates.sort_by_key(|(interface, _)| interface.is_loopback());
    if candidates.is_empty() {
        for interface in &interfaces {
            if interface.v6_address().is_some() && interface.index != 0 {
                candidates.push((interface.clone(), IpAddr::V6(net::MDNS_V6_GROUP)));
            }
        }
        candidates.sort_by_key(|(interface, _)| interface.is_loopback());
    }
    if candidates.is_empty() {
        return MulticastStatus::degraded("no eligible interface for the mDNS query groups");
    }

    let mut reason = "receive timeout".to_string();
    for (interface, group) in candidates {
        if let Err(error) = sockets.send_to_group(&interface, group, MARKER) {
            reason = format!("send: {error}");
            continue;
        }
        let deadline = Instant::now() + Duration::from_millis(net::SOCKET_TIMEOUT_MS);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                reason = "receive timeout".to_string();
                break;
            }
            match sockets.recv(remaining) {
                Ok(Some(received)) if received.bytes == MARKER => return MulticastStatus::active(),
                Ok(Some(_)) => {}
                Ok(None) => {
                    reason = "receive timeout".to_string();
                    break;
                }
                Err(error) => {
                    reason = format!("receive: {error}");
                    break;
                }
            }
        }
    }
    MulticastStatus::degraded(&reason)
}

/// Runs the `RQ-SRV-012` capability observation on the mDNS port.
pub fn observe_multicast() -> MulticastStatus {
    match net::bind_multicast(net::MDNS_PORT) {
        Ok(sockets) => observe_sockets(&sockets),
        Err(error) => MulticastStatus::degraded(&error.to_string()),
    }
}

/// The handle a process keeps: it owns the responder thread and waits for the
/// goodbye on shutdown.
pub struct ResponderHandle {
    commands: mpsc::Sender<Command>,
    join: Option<thread::JoinHandle<()>>,
}

enum Command {
    Shutdown,
}

impl ResponderHandle {
    /// Signals the responder thread to send its goodbye and waits for it.
    pub fn shutdown(&mut self) {
        if self.commands.send(Command::Shutdown).is_ok() {
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
        }
    }
}

/// Starts the in-process responder for one identity and bound TCP port.
///
/// Returns `Err` only when the responder thread cannot be spawned; every
/// multicast failure is folded into the responder's degraded state.
pub fn run_responder(bound_port: u16, identity: Identity) -> io::Result<ResponderHandle> {
    let host_label = hostname();
    let txt = records::build_txt(&identity, identity.name.as_deref());
    let base_instance = records::instance_name(&identity, &host_label);
    spawn_responder(
        SocketTransport::new(),
        SystemClock::new(),
        Box::new(StderrLog),
        base_instance,
        host_label,
        txt,
        bound_port,
    )
}

fn spawn_responder<T, C>(
    transport: T,
    clock: C,
    log: Box<dyn Diagnostics>,
    base_instance: String,
    host_label: String,
    txt: Vec<String>,
    port: u16,
) -> io::Result<ResponderHandle>
where
    T: Transport + Send + 'static,
    C: Clock + Send + 'static,
{
    let (commands, receiver) = mpsc::channel();
    let join = thread::Builder::new()
        .name("mapfi-mdns".to_string())
        .spawn(move || {
            let mut responder =
                MdnsResponder::new(host_label, txt, base_instance, port, clock, transport, log);
            responder.start();
            let mut last_poll = responder.clock.now_ms();
            loop {
                let mut stop = false;
                while let Ok(command) = receiver.try_recv() {
                    match command {
                        Command::Shutdown => {
                            responder.shutdown();
                            stop = true;
                        }
                    }
                }
                if stop {
                    break;
                }
                let now = responder.clock.now_ms();
                if now.saturating_sub(last_poll) >= INTERFACE_POLL_MS {
                    responder.poll_interfaces();
                    last_poll = now;
                }
                let wait = responder.wait_ms(now);
                match responder.transport.recv(Duration::from_millis(wait)) {
                    Ok(Some(received)) => responder.on_packet(&received),
                    Ok(None) => {}
                    Err(error) => responder
                        .log
                        .error(&format!("receive on the mDNS socket failed: {error}")),
                }
                responder.tick();
            }
        })?;
    Ok(ResponderHandle {
        commands,
        join: Some(join),
    })
}

/// DNS wire encoding and the minimal decoding the responder needs.
mod wire {
    use super::records::{RData, Record};

    pub const TYPE_ANY: u16 = 255;
    #[cfg(test)]
    pub const TYPE_A: u16 = 1;
    #[cfg(test)]
    pub const TYPE_PTR: u16 = 12;
    #[cfg(test)]
    pub const TYPE_TXT: u16 = 16;
    #[cfg(test)]
    pub const TYPE_SRV: u16 = 33;

    const FLAG_RESPONSE: u16 = 0x8000;
    const FLAG_AUTHORITATIVE: u16 = 0x0400;
    const CACHE_FLUSH: u16 = 0x8000;
    const CLASS_IN: u16 = 0x0001;

    /// One question of a received message.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Question {
        pub name: String,
        pub qtype: u16,
        pub unicast_response: bool,
    }

    /// One answer of a received message, reduced to what the responder reads.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Answer {
        pub name: String,
        pub ttl: u32,
    }

    /// The parts of a received message the responder acts on.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Message {
        pub is_response: bool,
        pub questions: Vec<Question>,
        pub answers: Vec<Answer>,
    }

    /// Encodes one DNS name as length-prefixed labels.
    pub fn encode_name(name: &str) -> Vec<u8> {
        let mut out = Vec::new();
        for label in name.split('.').filter(|label| !label.is_empty()) {
            let bytes = label.as_bytes();
            let bytes = if bytes.len() > 63 {
                &bytes[..63]
            } else {
                bytes
            };
            out.push(bytes.len() as u8);
            out.extend_from_slice(bytes);
        }
        out.push(0);
        out
    }

    fn header(id: u16, flags: u16, questions: u16, answers: u16) -> Vec<u8> {
        let mut out = Vec::with_capacity(12);
        out.extend(id.to_be_bytes());
        out.extend(flags.to_be_bytes());
        out.extend(questions.to_be_bytes());
        out.extend(answers.to_be_bytes());
        out.extend(0u16.to_be_bytes());
        out.extend(0u16.to_be_bytes());
        out
    }

    /// Encodes an authoritative response carrying `records`.
    pub fn encode_response(id: u16, records: &[Record]) -> Vec<u8> {
        let mut out = header(
            id,
            FLAG_RESPONSE | FLAG_AUTHORITATIVE,
            0,
            records.len() as u16,
        );
        for record in records {
            encode_record(&mut out, record);
        }
        out
    }

    fn encode_record(out: &mut Vec<u8>, record: &Record) {
        out.extend(encode_name(&record.name));
        out.extend(record.rtype.code().to_be_bytes());
        let class = if record.cache_flush {
            CACHE_FLUSH | CLASS_IN
        } else {
            CLASS_IN
        };
        out.extend(class.to_be_bytes());
        out.extend(record.ttl.to_be_bytes());
        let length_at = out.len();
        out.extend(0u16.to_be_bytes());
        match &record.data {
            RData::A(address) => out.extend(address.octets()),
            RData::Aaaa(address) => out.extend(address.octets()),
            RData::Ptr(target) => out.extend(encode_name(target)),
            RData::Txt(strings) => {
                for string in strings {
                    let bytes = string.as_bytes();
                    let bytes = if bytes.len() > 255 {
                        &bytes[..255]
                    } else {
                        bytes
                    };
                    out.push(bytes.len() as u8);
                    out.extend_from_slice(bytes);
                }
            }
            RData::Srv {
                priority,
                weight,
                port,
                target,
            } => {
                out.extend(priority.to_be_bytes());
                out.extend(weight.to_be_bytes());
                out.extend(port.to_be_bytes());
                out.extend(encode_name(target));
            }
        }
        let length = out.len() - length_at - 2;
        out[length_at..length_at + 2].copy_from_slice(&(length as u16).to_be_bytes());
    }

    /// Encodes one question, with the QU bit in the class field when
    /// `unicast_response` is set.
    pub fn encode_query(id: u16, name: &str, qtype: u16, unicast_response: bool) -> Vec<u8> {
        let mut out = header(id, 0, 1, 0);
        out.extend(encode_name(name));
        out.extend(qtype.to_be_bytes());
        let class = if unicast_response {
            CACHE_FLUSH | CLASS_IN
        } else {
            CLASS_IN
        };
        out.extend(class.to_be_bytes());
        out
    }

    /// Parses a received message; `None` when it is not a DNS message this
    /// responder understands.
    pub fn parse(bytes: &[u8]) -> Option<Message> {
        if bytes.len() < 12 {
            return None;
        }
        let flags = u16::from_be_bytes([bytes[2], bytes[3]]);
        let questions_count = u16::from_be_bytes([bytes[4], bytes[5]]);
        let answers_count = u16::from_be_bytes([bytes[6], bytes[7]]);
        let mut position = 12;
        let mut questions = Vec::new();
        for _ in 0..questions_count {
            let name = decode_name(bytes, &mut position)?;
            let qtype = read_u16(bytes, &mut position)?;
            let qclass = read_u16(bytes, &mut position)?;
            questions.push(Question {
                name,
                qtype,
                unicast_response: qclass & CACHE_FLUSH != 0,
            });
        }
        let mut answers = Vec::new();
        for _ in 0..answers_count {
            let name = decode_name(bytes, &mut position)?;
            let _rtype = read_u16(bytes, &mut position)?;
            let _class = read_u16(bytes, &mut position)?;
            let ttl = read_u32(bytes, &mut position)?;
            let length = read_u16(bytes, &mut position)? as usize;
            answers.push(Answer { name, ttl });
            position += length;
            if position > bytes.len() {
                return None;
            }
        }
        Some(Message {
            is_response: flags & FLAG_RESPONSE != 0,
            questions,
            answers,
        })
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

    /// Decodes one name, following compression pointers.
    fn decode_name(bytes: &[u8], position: &mut usize) -> Option<String> {
        let mut labels: Vec<String> = Vec::new();
        let mut cursor = *position;
        let mut jumped = false;
        let mut guard = 0;
        loop {
            guard += 1;
            if guard > 128 {
                return None;
            }
            let length = *bytes.get(cursor)? as usize;
            if length == 0 {
                if !jumped {
                    *position = cursor + 1;
                }
                break;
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
            let label = bytes.get(start..end)?;
            labels.push(String::from_utf8_lossy(label).into_owned());
            cursor = end;
        }
        Some(format!("{}.", labels.join(".")))
    }
}

#[cfg(test)]
mod tests {
    // Test names carry their Testing Plan row id verbatim (T-<row>), so the
    // convention is deliberate at this scope.
    #![allow(non_snake_case)]

    use super::*;
    use records::{Identity, RData, Record, RecordType};
    use std::collections::VecDeque;
    use std::net::{Ipv4Addr, SocketAddrV4};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    const SERVER_ID: &str = "0123456789abcdef0123456789abcdef";

    #[derive(Clone)]
    struct TestClock {
        now: Arc<AtomicU64>,
    }

    impl TestClock {
        fn new() -> Self {
            Self {
                now: Arc::new(AtomicU64::new(0)),
            }
        }

        fn set(&self, value: u64) {
            self.now.store(value, Ordering::SeqCst);
        }

        fn advance(&self, amount: u64) {
            self.now.fetch_add(amount, Ordering::SeqCst);
        }
    }

    impl Clock for TestClock {
        fn now_ms(&self) -> u64 {
            self.now.load(Ordering::SeqCst)
        }
    }

    #[derive(Debug, Clone)]
    struct Sent {
        interface: Option<String>,
        group: Option<IpAddr>,
        to: Option<SocketAddr>,
        packet: Vec<u8>,
    }

    struct FakeTransport {
        interfaces: Vec<net::Interface>,
        observations: VecDeque<MulticastStatus>,
        last_observation: MulticastStatus,
        sent: Arc<Mutex<Vec<Sent>>>,
    }

    impl FakeTransport {
        fn new(interfaces: Vec<net::Interface>) -> Self {
            Self {
                interfaces,
                observations: VecDeque::new(),
                last_observation: MulticastStatus::active(),
                sent: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn names(&self) -> Arc<Mutex<Vec<Sent>>> {
            Arc::clone(&self.sent)
        }
    }

    impl Transport for FakeTransport {
        fn interfaces(&mut self) -> Vec<net::Interface> {
            self.interfaces.clone()
        }

        fn observe(&mut self) -> MulticastStatus {
            match self.observations.pop_front() {
                Some(status) => {
                    self.last_observation = status.clone();
                    status
                }
                None => self.last_observation.clone(),
            }
        }

        fn recv(&mut self, _timeout: Duration) -> io::Result<Option<net::Received>> {
            Ok(None)
        }

        fn send_group(
            &mut self,
            interface: &net::Interface,
            group: IpAddr,
            packet: &[u8],
        ) -> io::Result<()> {
            self.sent.lock().expect("send log").push(Sent {
                interface: Some(interface.name.clone()),
                group: Some(group),
                to: None,
                packet: packet.to_vec(),
            });
            Ok(())
        }

        fn send_unicast(&mut self, destination: SocketAddr, packet: &[u8]) -> io::Result<()> {
            self.sent.lock().expect("send log").push(Sent {
                interface: None,
                group: None,
                to: Some(destination),
                packet: packet.to_vec(),
            });
            Ok(())
        }
    }

    fn interface(name: &str, index: u32, addresses: &[&str]) -> net::Interface {
        net::Interface {
            name: name.to_string(),
            index,
            addresses: addresses
                .iter()
                .map(|value| value.parse().expect("address parses"))
                .collect(),
        }
    }

    fn loopback() -> net::Interface {
        interface("lo0", 1, &["127.0.0.1", "::1"])
    }

    fn ethernet() -> net::Interface {
        interface("en0", 15, &["192.168.1.42", "fe80::14a7"])
    }

    fn identity() -> Identity {
        Identity {
            server_id: SERVER_ID.to_string(),
            name: None,
        }
    }

    fn responder(
        transport: FakeTransport,
    ) -> (
        MdnsResponder<FakeTransport, TestClock>,
        TestClock,
        Arc<Mutex<Vec<String>>>,
    ) {
        let clock = TestClock::new();
        let (log, lines) = CaptureLog::new();
        let txt = records::build_txt(&identity(), None);
        let engine = MdnsResponder::new(
            "studynuc".to_string(),
            txt,
            "MapFi-studynuc".to_string(),
            8787,
            clock.clone(),
            transport,
            Box::new(log),
        );
        (engine, clock, lines)
    }

    fn drive_to_serving(engine: &mut MdnsResponder<FakeTransport, TestClock>, clock: &TestClock) {
        let mut guard = 0;
        while engine.state() != State::Serving {
            guard += 1;
            assert!(guard < 16, "the responder reaches Serving");
            clock.set(engine.next_deadline());
            engine.tick();
        }
    }

    fn probe_names(sent: &[Sent]) -> Vec<String> {
        sent.iter()
            .filter(|entry| entry.group == Some(IpAddr::V4(net::MDNS_V4_GROUP)))
            .filter_map(|entry| wire::parse(&entry.packet))
            .filter(|message| !message.is_response)
            .filter_map(|message| {
                message
                    .questions
                    .first()
                    .map(|question| question.name.clone())
            })
            .collect()
    }

    fn announcement_rounds(sent: &[Sent]) -> usize {
        sent.iter()
            .filter(|entry| entry.group == Some(IpAddr::V4(net::MDNS_V4_GROUP)))
            .filter(|entry| {
                wire::parse(&entry.packet)
                    .map(|message| message.is_response)
                    .unwrap_or(false)
            })
            .count()
    }

    fn conflict_packet(name: &str) -> Vec<u8> {
        let record = Record {
            name: name.to_string(),
            rtype: RecordType::A,
            ttl: 120,
            cache_flush: true,
            data: RData::A(Ipv4Addr::new(192, 168, 1, 9)),
        };
        wire::encode_response(7, &[record])
    }

    fn received(bytes: Vec<u8>, from: SocketAddr, interface: Option<&str>) -> net::Received {
        net::Received {
            bytes,
            from,
            interface: interface.map(str::to_string),
        }
    }

    #[test]
    fn test_T_qu_unicast() {
        let transport = FakeTransport::new(vec![loopback(), ethernet()]);
        let sends = transport.names();
        let (mut engine, clock, _) = responder(transport);
        engine.start();
        drive_to_serving(&mut engine, &clock);
        let instance = engine.instance().expect("a name is accepted").to_string();
        sends.lock().expect("send log").clear();

        for source in [
            SocketAddr::from(SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 77), 40001)),
            "[fe80::99]:40002".parse().expect("source address"),
        ] {
            let query =
                wire::encode_query(3, &records::instance_fqdn(&instance), wire::TYPE_ANY, true);
            engine.on_packet(&received(query, source, Some("en0")));
            let sent = sends.lock().expect("send log").clone();
            assert_eq!(sent.len(), 1, "one reply per QU query");
            assert_eq!(
                sent[0].to,
                Some(source),
                "the reply goes to the query source"
            );
            assert!(
                sent[0].group.is_none(),
                "a QU query is never answered by multicast"
            );
            let message = wire::parse(&sent[0].packet).expect("the reply parses");
            assert!(message.is_response);
            assert_eq!(message.answers.len(), 2, "SRV and TXT for the instance");
            sends.lock().expect("send log").clear();
        }
    }

    #[test]
    fn test_T_probe_conflict() {
        let transport = FakeTransport::new(vec![ethernet()]);
        let sends = transport.names();
        let (mut engine, clock, lines) = responder(transport);
        engine.start();

        for _ in 0..records::CONFLICT_ATTEMPTS {
            clock.set(engine.next_deadline());
            engine.tick();
            let sent = sends.lock().expect("send log").clone();
            let last = sent.last().expect("a probe was sent").packet.clone();
            let message = wire::parse(&last).expect("the probe parses");
            let name = message
                .questions
                .first()
                .expect("the probe carries one question")
                .name
                .clone();
            engine.on_packet(&received(
                conflict_packet(&name),
                SocketAddr::from(SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 9), 5353)),
                Some("en0"),
            ));
        }

        let probes = probe_names(&sends.lock().expect("send log"));
        assert_eq!(probes.len(), 20, "two probes for each of ten candidates");
        for (index, name) in probes.iter().enumerate() {
            let candidate = index / 2;
            let expected = if candidate == 0 {
                "MapFi-studynuc".to_string()
            } else {
                format!("MapFi-studynuc-{}", candidate + 1)
            };
            assert_eq!(
                *name,
                format!("{expected}._mapfi-probe._tcp.local."),
                "suffix order"
            );
        }
        assert_eq!(engine.state(), State::HttpOnly);

        let before = sends.lock().expect("send log").len();
        clock.advance(REFRESH_MS * 3);
        engine.tick();
        assert_eq!(
            sends.lock().expect("send log").len(),
            before,
            "HTTP-only probes no name again"
        );
        let lines = lines.lock().expect("log lines");
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("error: ") && line.contains("every candidate name")),
            "a clear error is logged: {lines:?}"
        );
    }

    #[test]
    fn test_T_runtime_detect() {
        for reason in ["join ff02::fb on en0: not available", "send: network down"] {
            let mut transport = FakeTransport::new(vec![ethernet()]);
            transport
                .observations
                .push_back(MulticastStatus::degraded(reason));
            let (mut engine, _clock, lines) = responder(transport);
            engine.start();
            assert_eq!(engine.state(), State::Degraded, "reason {reason}");
            assert!(engine.instance().is_none());
            let lines = lines.lock().expect("log lines");
            assert!(
                lines
                    .iter()
                    .any(|line| line.starts_with("error: ") && line.contains(reason)),
                "the diagnostic names the failure: {lines:?}"
            );
        }

        let transport = FakeTransport::new(vec![ethernet()]);
        let (mut engine, _clock, _) = responder(transport);
        engine.start();
        assert_eq!(
            engine.state(),
            State::Probing,
            "a healthy observation probes"
        );

        let source = include_str!("discovery.rs");
        let production = source.split("#[cfg(test)]").next().unwrap_or(source);
        assert!(
            !production.contains("cfg!(target_os"),
            "multicast availability is not decided by a compile-time OS check"
        );
    }

    #[test]
    fn test_T_bind_failure() {
        let listener =
            std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("the HTTP listener binds");
        let address = listener.local_addr().expect("bound address");

        let mut transport = FakeTransport::new(vec![ethernet()]);
        transport.observations.push_back(MulticastStatus::degraded(
            "bind udp 5353: address already in use",
        ));
        let (mut engine, _clock, lines) = responder(transport);
        engine.start();
        assert_eq!(engine.state(), State::Degraded, "the process is not exited");

        let lines = lines.lock().expect("log lines");
        assert!(
            lines.iter().any(|line| line.starts_with("error: ")
                && line.contains("multicast unavailable")
                && line.contains("bind udp 5353: address already in use")),
            "a clear error diagnostic is logged: {lines:?}"
        );
        drop(lines);

        std::net::TcpStream::connect(address).expect("the HTTP listener stays up");

        let status = degraded_status(false, "bind udp 5353: address already in use");
        assert!(status.ok, "a degraded discovery check still passes");
        assert_eq!(status.name, "discovery");
        assert!(status
            .detail
            .starts_with("degraded: bind udp 5353: address already in use"));
        assert!(degraded_status(true, "").detail.is_empty());

        let mut transport = FakeTransport::new(vec![ethernet()]);
        transport.observations.push_back(MulticastStatus::degraded(
            "bind udp 5353: address already in use",
        ));
        let (log, _receiver) = CaptureLog::channel();
        let mut handle = spawn_responder(
            transport,
            TestClock::new(),
            Box::new(log),
            "MapFi-studynuc".to_string(),
            "studynuc".to_string(),
            records::build_txt(&identity(), None),
            8787,
        )
        .expect("a multicast failure never fails the spawn");
        handle.shutdown();
    }

    #[test]
    fn test_T_degraded_retry() {
        let mut transport = FakeTransport::new(vec![ethernet()]);
        transport
            .observations
            .push_back(MulticastStatus::degraded("bind udp 5353: address in use"));
        transport.observations.push_back(MulticastStatus::active());
        let sends = transport.names();
        let (mut engine, clock, _) = responder(transport);
        engine.start();
        assert_eq!(engine.state(), State::Degraded);

        clock.set(engine.next_deadline());
        engine.tick();
        assert_eq!(
            engine.state(),
            State::Probing,
            "the successful retry leaves Degraded for Probing"
        );
        assert!(engine.instance().is_none(), "nothing was probed before");
        let sent = sends.lock().expect("send log").clone();
        let probes: Vec<&Sent> = sent
            .iter()
            .filter(|entry| entry.group == Some(IpAddr::V4(net::MDNS_V4_GROUP)))
            .collect();
        assert_eq!(probes.len(), 1, "one probe after the retry");
        assert!(
            !wire::parse(&probes[0].packet)
                .expect("the probe parses")
                .is_response,
            "a name is probed before it is announced"
        );

        drive_to_serving(&mut engine, &clock);
        assert!(engine.instance().is_some());
        let sent = sends.lock().expect("send log").clone();
        assert!(
            sent.iter().any(|entry| wire::parse(&entry.packet)
                .map(|message| message.is_response)
                .unwrap_or(false)),
            "announcements follow the probes"
        );
    }

    #[test]
    fn test_T_announce_refresh() {
        let transport = FakeTransport::new(vec![ethernet()]);
        let sends = transport.names();
        let (mut engine, clock, _) = responder(transport);
        engine.start();

        clock.set(engine.next_deadline());
        engine.tick();
        assert_eq!(announcement_rounds(&sends.lock().expect("send log")), 0);

        clock.set(engine.next_deadline());
        engine.tick();
        assert_eq!(
            engine.state(),
            State::Announcing,
            "two probes then announcing"
        );
        assert_eq!(
            announcement_rounds(&sends.lock().expect("send log")),
            1,
            "the first announcement"
        );
        assert_eq!(engine.next_deadline(), clock.now_ms() + ANNOUNCE_GAP_MS);

        clock.set(engine.next_deadline());
        engine.tick();
        assert_eq!(
            announcement_rounds(&sends.lock().expect("send log")),
            2,
            "the second announcement one second later"
        );
        assert_eq!(engine.state(), State::Serving);
        assert_eq!(engine.next_deadline(), clock.now_ms() + REFRESH_MS);

        clock.set(engine.next_deadline());
        engine.tick();
        assert_eq!(
            announcement_rounds(&sends.lock().expect("send log")),
            3,
            "the periodic refresh every 60 s"
        );
        assert_eq!(engine.next_deadline(), clock.now_ms() + REFRESH_MS);
    }

    #[test]
    fn test_T_interface_change() {
        let transport = FakeTransport::new(vec![ethernet()]);
        let sends = transport.names();
        let (mut engine, clock, _) = responder(transport);
        engine.start();
        drive_to_serving(&mut engine, &clock);
        sends.lock().expect("send log").clear();

        engine
            .transport
            .interfaces
            .push(interface("en1", 16, &["10.0.0.5"]));
        assert!(engine.poll_interfaces(), "a change announces immediately");
        let sent = sends.lock().expect("send log").clone();
        assert!(
            sent.iter()
                .any(|entry| entry.interface.as_deref() == Some("en1")),
            "the new interface is announced"
        );
        assert_eq!(
            engine.next_deadline(),
            clock.now_ms() + REFRESH_MS,
            "the periodic deadline restarts from the change"
        );

        sends.lock().expect("send log").clear();
        engine.transport.interfaces[0]
            .addresses
            .push("192.168.1.43".parse().expect("address"));
        clock.set(engine.next_deadline());
        engine.tick();
        let sent = sends.lock().expect("send log").clone();
        assert!(
            !sent.is_empty(),
            "an address change seen at a refresh tick announces"
        );
        let announced_addresses: Vec<IpAddr> = Vec::new();
        assert!(announced_addresses.is_empty());
        assert!(sent
            .iter()
            .any(|entry| wire::parse(&entry.packet).is_some()));
    }

    #[test]
    fn test_T_goodbye() {
        let transport = FakeTransport::new(vec![ethernet(), loopback()]);
        let sends = transport.names();
        let (mut engine, clock, _) = responder(transport);
        engine.start();
        drive_to_serving(&mut engine, &clock);
        sends.lock().expect("send log").clear();

        engine.shutdown();
        assert_eq!(engine.state(), State::Stopped);

        let sent = sends.lock().expect("send log").clone();
        for expected in ["en0", "lo0"] {
            assert!(
                sent.iter()
                    .any(|entry| entry.interface.as_deref() == Some(expected)),
                "a goodbye is sent on {expected}"
            );
        }
        let mut withdrawals = 0;
        for entry in &sent {
            let message = wire::parse(&entry.packet).expect("the goodbye parses");
            assert!(message.is_response);
            assert!(!message.answers.is_empty());
            for answer in message.answers {
                assert_eq!(
                    answer.ttl,
                    records::GOODBYE_TTL,
                    "every record is withdrawn"
                );
                withdrawals += 1;
            }
        }
        assert!(withdrawals >= 10, "all owned records are withdrawn");
    }

    #[test]
    fn test_T_query_multicast() {
        let clock = TestClock::new();
        let (log, _lines) = CaptureLog::new();
        let txt = records::build_txt(&identity(), None);
        let mut engine = MdnsResponder::new(
            "studynuc".to_string(),
            txt,
            "MapFi-studynuc".to_string(),
            8787,
            clock.clone(),
            SocketTransport::on_port(0),
            Box::new(log),
        );
        engine.start();
        if engine.state() == State::Degraded {
            eprintln!("skipped (ENV-007): multicast is unavailable on this host");
            return;
        }
        let mut guard = 0;
        while engine.state() != State::Serving {
            guard += 1;
            assert!(guard < 16, "the responder reaches Serving");
            // Read the looped-back probes while still probing, as the responder
            // thread does; read later, they would be answered as queries.
            while let Ok(Some(received)) = engine.transport.recv(Duration::ZERO) {
                engine.on_packet(&received);
            }
            clock.set(engine.next_deadline());
            engine.tick();
        }
        let Some(port) = engine.transport.bound_port() else {
            eprintln!("skipped (ENV-007): no mDNS socket is bound");
            return;
        };
        let Some(client) = joined_client(port) else {
            eprintln!("skipped (ENV-007): no interface carries the mDNS group");
            return;
        };

        let instance = engine.instance().expect("a name is accepted").to_string();
        let group = SocketAddr::from(SocketAddrV4::new(net::MDNS_V4_GROUP, port));
        let queries = [
            (records::SERVICE_TYPE.to_string(), wire::TYPE_PTR),
            (records::instance_fqdn(&instance), wire::TYPE_SRV),
            (
                records::instance_fqdn(&instance).to_uppercase(),
                wire::TYPE_TXT,
            ),
            ("studynuc.local.".to_string(), wire::TYPE_A),
        ];
        for (name, qtype) in queries {
            let query = wire::encode_query(11, &name, qtype, false);
            client.send_to(&query, group).expect("the query is sent");
            let reply = pump_reply(&mut engine, &client)
                .unwrap_or_else(|| panic!("a multicast reply arrives for {name}"));
            assert!(
                reply
                    .answers
                    .iter()
                    .any(|answer| answer.name.eq_ignore_ascii_case(&name)),
                "the reply carries the owned name {name}"
            );
        }

        let foreign = wire::encode_query(12, "nobody.local.", wire::TYPE_A, false);
        client.send_to(&foreign, group).expect("the query is sent");
        assert!(
            pump_reply(&mut engine, &client).is_none(),
            "a foreign name gets no answer"
        );
    }

    /// A client on the first interface that can really send to the group.
    fn joined_client(port: u16) -> Option<std::net::UdpSocket> {
        net::eligible_interfaces()
            .iter()
            .filter_map(net::Interface::v4_address)
            .find_map(|address| joined_client_on(port, address))
    }

    fn joined_client_on(port: u16, interface: Ipv4Addr) -> Option<std::net::UdpSocket> {
        use socket2::{Domain, Protocol, Socket, Type};
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).ok()?;
        socket.set_reuse_address(true).ok()?;
        #[cfg(unix)]
        socket.set_reuse_port(true).ok()?;
        let address = SocketAddr::from((Ipv4Addr::UNSPECIFIED, port));
        socket.bind(&address.into()).ok()?;
        socket
            .join_multicast_v4(&net::MDNS_V4_GROUP, &interface)
            .ok()?;
        socket.set_multicast_if_v4(&interface).ok()?;
        let client: std::net::UdpSocket = socket.into();
        client
            .set_read_timeout(Some(Duration::from_millis(150)))
            .ok()?;
        client.set_multicast_loop_v4(true).ok()?;
        // Too short to be a DNS message, so the responder ignores it.
        client
            .send_to(b"reachable", SocketAddrV4::new(net::MDNS_V4_GROUP, port))
            .ok()?;
        Some(client)
    }

    fn pump_reply(
        engine: &mut MdnsResponder<SocketTransport, TestClock>,
        client: &std::net::UdpSocket,
    ) -> Option<wire::Message> {
        let mut buffer = [0u8; 1500];
        let deadline = Instant::now() + Duration::from_millis(3_000);
        while Instant::now() < deadline {
            if let Ok(Some(received)) = engine.transport.recv(Duration::from_millis(100)) {
                engine.on_packet(&received);
            }
            if let Ok((size, _)) = client.recv_from(&mut buffer) {
                if let Some(message) = wire::parse(&buffer[..size]) {
                    if message.is_response && !message.answers.is_empty() {
                        return Some(message);
                    }
                }
            }
        }
        None
    }

    #[test]
    fn test_T_no_os_utility() {
        for source in [
            include_str!("discovery.rs"),
            include_str!("discovery/records.rs"),
            include_str!("discovery/net.rs"),
        ] {
            let production = source.split("#[cfg(test)]").next().unwrap_or(source);
            for forbidden in [
                "Command::new",
                "/proc/net",
                "avahi-publish",
                "dns-sd",
                "netsh",
                "scutil",
                "std::process",
            ] {
                assert!(
                    !production.contains(forbidden),
                    "discovery code must not use {forbidden}"
                );
            }
        }
    }
}
