//! Portable interface enumeration and multicast/unicast socket I/O.
//!
//! Enumeration goes through `if-addrs` and every socket option through
//! `socket2`; no platform file path, hand-rolled interface-control call or
//! shell utility appears here, and the module is the single place an OS socket
//! option is touched.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, UdpSocket};
use std::time::{Duration, Instant};

use if_addrs::get_if_addrs;
use socket2::{Domain, Protocol, Socket, Type};

/// The mDNS UDP port.
pub const MDNS_PORT: u16 = 5353;
/// The IPv4 mDNS query group.
pub const MDNS_V4_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
/// The IPv6 mDNS query group.
pub const MDNS_V6_GROUP: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0xfb);
/// Receive timeout of the capability observation.
pub const SOCKET_TIMEOUT_MS: u64 = 1000;
/// Per-poll receive timeout, so one poll never blocks the responder thread.
const POLL_TIMEOUT_MS: u64 = 50;
/// Largest datagram read.
const RECV_BUFFER: usize = 9000;

/// One enumerated interface with all of its addresses; the unit of the address
/// policy and of per-interface egress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    pub index: u32,
    pub addresses: Vec<IpAddr>,
}

impl Interface {
    /// First IPv4 address, used as the v4 egress selector.
    pub fn v4_address(&self) -> Option<Ipv4Addr> {
        self.addresses.iter().find_map(|address| match address {
            IpAddr::V4(v4) => Some(*v4),
            IpAddr::V6(_) => None,
        })
    }

    /// First IPv6 address.
    pub fn v6_address(&self) -> Option<Ipv6Addr> {
        self.addresses.iter().find_map(|address| match address {
            IpAddr::V6(v6) => Some(*v6),
            IpAddr::V4(_) => None,
        })
    }

    /// Whether every address of this interface is a loopback address.
    pub fn is_loopback(&self) -> bool {
        !self.addresses.is_empty()
            && self.addresses.iter().all(|address| match address {
                IpAddr::V4(v4) => v4.is_loopback(),
                IpAddr::V6(v6) => v6.is_loopback(),
            })
    }
}

/// One received datagram with the interface it arrived on, when that interface
/// can be named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    pub bytes: Vec<u8>,
    pub from: SocketAddr,
    pub interface: Option<String>,
}

/// The bound mDNS sockets, their joined groups and their interfaces.
pub struct MulticastSockets {
    v4: Socket,
    v4_io: UdpSocket,
    v6: Socket,
    v6_io: UdpSocket,
    port: u16,
    interfaces: Vec<Interface>,
}

/// Enumerates this host's interfaces through a cross-platform API.
///
/// One entry per interface, with every address of that interface; interfaces
/// that are not operationally up and unspecified addresses are dropped.
pub fn eligible_interfaces() -> Vec<Interface> {
    let mut interfaces: Vec<Interface> = Vec::new();
    let entries = match get_if_addrs() {
        Ok(entries) => entries,
        Err(_) => return interfaces,
    };
    for entry in entries {
        if !entry.is_oper_up() || entry.is_p2p {
            continue;
        }
        let address = entry.ip();
        if address.is_unspecified() || address.is_loopback() {
            continue;
        }
        match interfaces
            .iter_mut()
            .find(|interface| interface.name == entry.name)
        {
            Some(interface) => {
                if !interface.addresses.contains(&address) {
                    interface.addresses.push(address);
                }
                if interface.index == 0 {
                    if let Some(index) = entry.index {
                        interface.index = index;
                    }
                }
            }
            None => interfaces.push(Interface {
                name: entry.name,
                index: entry.index.unwrap_or(0),
                addresses: vec![address],
            }),
        }
    }
    interfaces
}

/// Binds the per-family mDNS sockets, joins both query groups on every eligible
/// interface and returns them ready for use.
///
/// `SO_REUSEADDR` is set on every platform and `SO_REUSEPORT` on Unix so the
/// bind coexists with a live listener; a failed bind or join is an error the
/// caller turns into the degraded mode.
pub fn bind_multicast(port: u16) -> io::Result<MulticastSockets> {
    let (v4, v4_io, bound_port) = bind_v4(port)?;
    let (v6, v6_io) = bind_v6(bound_port)?;
    let sockets = MulticastSockets {
        v4,
        v4_io,
        v6,
        v6_io,
        port: bound_port,
        interfaces: eligible_interfaces(),
    };
    sockets.join_groups()?;
    Ok(sockets)
}

fn bind_v4(port: u16) -> io::Result<(Socket, UdpSocket, u16)> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    #[cfg(unix)]
    socket.set_reuse_port(true)?;
    socket.set_multicast_loop_v4(true)?;
    let address = SocketAddr::from((Ipv4Addr::UNSPECIFIED, port));
    socket
        .bind(&address.into())
        .map_err(|error| io::Error::new(error.kind(), format!("bind udp {port}: {error}")))?;
    socket.set_read_timeout(Some(Duration::from_millis(POLL_TIMEOUT_MS)))?;
    let bound_port = socket
        .local_addr()
        .ok()
        .and_then(|address| address.as_socket())
        .map(|address| address.port())
        .unwrap_or(port);
    let io = socket.try_clone()?.into();
    Ok((socket, io, bound_port))
}

fn bind_v6(port: u16) -> io::Result<(Socket, UdpSocket)> {
    let socket = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    #[cfg(unix)]
    socket.set_reuse_port(true)?;
    socket.set_only_v6(true)?;
    socket.set_multicast_loop_v6(true)?;
    let address = SocketAddr::from((Ipv6Addr::UNSPECIFIED, port));
    socket
        .bind(&address.into())
        .map_err(|error| io::Error::new(error.kind(), format!("bind udp6 {port}: {error}")))?;
    socket.set_read_timeout(Some(Duration::from_millis(POLL_TIMEOUT_MS)))?;
    let io = socket.try_clone()?.into();
    Ok((socket, io))
}

impl MulticastSockets {
    /// Port every mDNS socket is bound to.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The interface snapshot taken at bind time.
    pub fn interfaces(&self) -> &[Interface] {
        &self.interfaces
    }

    /// Joins both query groups on every eligible interface.
    fn join_groups(&self) -> io::Result<()> {
        let mut joined = false;
        for interface in &self.interfaces {
            if let Some(address) = interface.v4_address() {
                self.v4
                    .join_multicast_v4(&MDNS_V4_GROUP, &address)
                    .map_err(|error| {
                        io::Error::new(
                            error.kind(),
                            format!("join {} on {}: {error}", MDNS_V4_GROUP, interface.name),
                        )
                    })?;
                joined = true;
            }
            if interface.v6_address().is_some() && interface.index != 0 {
                self.v6
                    .join_multicast_v6(&MDNS_V6_GROUP, interface.index)
                    .map_err(|error| {
                        io::Error::new(
                            error.kind(),
                            format!("join {} on {}: {error}", MDNS_V6_GROUP, interface.name),
                        )
                    })?;
                joined = true;
            }
        }
        if joined {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::AddrNotAvailable,
                "no eligible interface for the mDNS query groups",
            ))
        }
    }

    /// Receives one datagram, waiting up to `timeout`; `None` is a timeout.
    pub fn recv(&self, timeout: Duration) -> io::Result<Option<Received>> {
        let deadline = Instant::now() + timeout;
        let mut buffer = [0u8; RECV_BUFFER];
        loop {
            for socket in [&self.v4_io, &self.v6_io] {
                match socket.recv_from(&mut buffer) {
                    Ok((size, from)) => {
                        return Ok(Some(Received {
                            bytes: buffer[..size].to_vec(),
                            from,
                            interface: self.interface_for(from.ip()),
                        }))
                    }
                    Err(error) if is_timeout(&error) => {}
                    Err(error) => return Err(error),
                }
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
        }
    }

    /// Sends one packet to `group` on `interface`, selecting the egress
    /// interface for that send.
    pub fn send_to_group(
        &self,
        interface: &Interface,
        group: IpAddr,
        packet: &[u8],
    ) -> io::Result<()> {
        match group {
            IpAddr::V4(group) => {
                let Some(source) = interface.v4_address() else {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrNotAvailable,
                        format!("interface {} has no IPv4 address", interface.name),
                    ));
                };
                self.v4.set_multicast_if_v4(&source)?;
                let destination = SocketAddr::V4(SocketAddrV4::new(group, self.port));
                self.v4_io.send_to(packet, destination).map(|_| ())
            }
            IpAddr::V6(group) => {
                if interface.index == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrNotAvailable,
                        format!("interface {} has no index", interface.name),
                    ));
                }
                self.v6.set_multicast_if_v6(interface.index)?;
                let destination =
                    SocketAddr::V6(SocketAddrV6::new(group, self.port, 0, interface.index));
                self.v6_io.send_to(packet, destination).map(|_| ())
            }
        }
    }

    /// Sends one packet to a single destination address and port.
    pub fn send_unicast(&self, destination: SocketAddr, packet: &[u8]) -> io::Result<()> {
        match destination {
            SocketAddr::V4(_) => self.v4_io.send_to(packet, destination).map(|_| ()),
            SocketAddr::V6(_) => self.v6_io.send_to(packet, destination).map(|_| ()),
        }
    }

    /// Names the interface a source address belongs to: an exact local address
    /// first, then the first interface that carries an address of that family.
    fn interface_for(&self, source: IpAddr) -> Option<String> {
        if let Some(interface) = self
            .interfaces
            .iter()
            .find(|interface| interface.addresses.iter().any(|address| *address == source))
        {
            return Some(interface.name.clone());
        }
        let same_family = |address: &IpAddr| {
            matches!(
                (address, source),
                (IpAddr::V4(_), IpAddr::V4(_)) | (IpAddr::V6(_), IpAddr::V6(_))
            )
        };
        let candidates = || {
            self.interfaces
                .iter()
                .filter(|interface| interface.addresses.iter().any(same_family))
        };
        let preferred = if source.is_loopback() {
            candidates().find(|interface| interface.is_loopback())
        } else {
            candidates().find(|interface| !interface.is_loopback())
        };
        preferred
            .or_else(|| candidates().next())
            .map(|interface| interface.name.clone())
    }
}

fn is_timeout(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

#[cfg(test)]
mod tests {
    // Test names carry their Testing Plan row id verbatim (T-<row>), so the
    // convention is deliberate at this scope.
    #![allow(non_snake_case)]

    use super::*;

    #[test]
    fn test_T_runtime_detect_so_reuseport_coexistence() {
        let holder = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
            .expect("a UDP socket is available");
        holder.set_reuse_address(true).expect("reuse addr");
        #[cfg(unix)]
        holder.set_reuse_port(true).expect("reuse port");
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        holder.bind(&address.into()).expect("the holder binds");
        let port = holder
            .local_addr()
            .expect("bound address")
            .as_socket()
            .expect("socket address")
            .port();

        // macOS refuses this bind, which is why the responder also sets
        // SO_REUSEPORT. Linux accepts it for UDP, so there is nothing to refuse.
        #[cfg(target_os = "macos")]
        {
            let only_reuse_address = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
                .expect("a UDP socket is available");
            only_reuse_address
                .set_reuse_address(true)
                .expect("reuse addr");
            let same = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            assert!(
                only_reuse_address.bind(&same.into()).is_err(),
                "SO_REUSEADDR alone must not coexist with a SO_REUSEPORT holder"
            );
        }

        let coexisting = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
            .expect("a UDP socket is available");
        coexisting.set_reuse_address(true).expect("reuse addr");
        #[cfg(unix)]
        coexisting.set_reuse_port(true).expect("reuse port");
        let same = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        coexisting
            .bind(&same.into())
            .expect("SO_REUSEADDR plus SO_REUSEPORT coexists with the holder");
    }

    fn rejoining_client(port: u16, interface: &Interface) -> UdpSocket {
        use socket2::{Domain, Protocol, Socket, Type};
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
            .expect("a client socket is available");
        socket.set_reuse_address(true).expect("reuse addr");
        #[cfg(unix)]
        socket.set_reuse_port(true).expect("reuse port");
        socket.set_multicast_loop_v4(true).expect("loopback");
        let address = SocketAddr::from((Ipv4Addr::UNSPECIFIED, port));
        socket
            .bind(&address.into())
            .expect("the client binds the port");
        socket
            .join_multicast_v4(&MDNS_V4_GROUP, &interface.v4_address().expect("v4 address"))
            .expect("the client joins the group");
        let client: UdpSocket = socket.into();
        client
            .set_read_timeout(Some(Duration::from_millis(SOCKET_TIMEOUT_MS)))
            .expect("a read timeout is set");
        client
    }

    #[test]
    fn test_T_query_multicast_loopback_socket() {
        let Some(interface) = eligible_interfaces()
            .into_iter()
            .find(|interface| interface.v4_address().is_some())
        else {
            eprintln!("skipped (ENV-007): no IPv4 interface");
            return;
        };
        // Bind the client first so both sockets share one port, then hand that
        // port to the responder.
        let probe_client = rejoining_client(0, &interface);
        let port = probe_client.local_addr().expect("client address").port();
        drop(probe_client);
        let sockets = match bind_multicast(port) {
            Ok(sockets) => sockets,
            Err(error) => {
                eprintln!("skipped (ENV-007): cannot bind mDNS sockets: {error}");
                return;
            }
        };
        let client = rejoining_client(port, &interface);

        sockets
            .send_to_group(&interface, IpAddr::V4(MDNS_V4_GROUP), b"mapfi-loopback")
            .expect("the responder sends through the joined group");

        let mut buffer = [0u8; 1500];
        let (size, from) = client
            .recv_from(&mut buffer)
            .expect("the looped-back copy arrives");
        assert_eq!(&buffer[..size], b"mapfi-loopback");
        assert_eq!(from.port(), sockets.port());
    }

    #[test]
    fn test_T_no_os_utility_enumeration_is_portable() {
        let source = include_str!("net.rs");
        let production = source.split("#[cfg(test)]").next().unwrap_or(source);
        for forbidden in [
            "Command::new",
            "/proc/",
            "avahi",
            "dns-sd",
            "scutil",
            "ioctl",
        ] {
            assert!(
                !production.contains(forbidden),
                "net.rs must not contain {forbidden}"
            );
        }
        assert!(production.contains("if_addrs"));
    }
}
