# Specifications — skip-loopback-and-point-to-point-interfaces-in-m

## RQ-001 as landed {#rq-001}

Interface enumeration for mDNS announcements omits loopback and point-to-point interfaces, and an announcement is considered successful when at least one LAN interface was announced on, regardless of a failure on another interface.

Implemented in `src/discovery.rs`, `src/discovery/net.rs`.

## Discovery component design
Call made on your behalf: modified RQ-SRV-010 (split into RQ-SRV-010.1/.2/.3) and spec:specifications#discovery-component-design because the outcome "A successful announcement on a real LAN interface is reported as success even when a loopback, point-to-point or tunnel interface fails to send" forces loopback and point-to-point interfaces and loopback addresses to be omitted during enumeration before the address policy.
Call made on your behalf: modified RQ-SRV-010.3 because the intent's quoted outcome sentence "A successful announcement on a real LAN interface is reported as success even when a loopback, point-to-point or tunnel interface fails to send." forces loopback and point-to-point interfaces and loopback addresses to be omitted during enumeration before the address policy; the user chose to split RQ-SRV-010 into RQ-SRV-010.1/.2/.3 when offered the split question, recorded in intent.md's Amendments.
| Module | Responsibility | Calls |
|---|---|---|
| `src/discovery.rs` | responder state machine, runtime multicast capability, query reply path | `records::build_txt`, `records::build_records`, `net::bind_multicast`, `net::eligible_interfaces`, `hostname` |
| `src/discovery/records.rs` | pure TXT and record builders, address policy | `net::eligible_interfaces` |
| `src/discovery/net.rs` | portable interface enumeration, multicast bind, multicast and unicast send | `if-addrs`, `socket2` |
| `src/cli.rs` <!-- external-ref --> (planned-modified; owned by `server-protocol-core`) | serve integration (HTTP bind, responder start/shutdown) and selftest report | `run_responder`, `MdnsResponder::shutdown`, `build_selftest_report`, `discovery::degraded_status` |
Data flow: the config identity (`RQ-SRV-001`) feeds `build_txt` and the host label; the HTTP listener's bound port is injected into SRV (`RQ-SRV-010.2`); `build_records` consumes `build_txt`'s strings with the accepted instance name, host label, bound port and each interface's eligible addresses, which are computed per interface before any multicast send. `net::eligible_interfaces()` omits loopback and point-to-point interfaces, and loopback addresses on any interface, during enumeration, before the address policy ([[F-SMR-address-filter]]) is applied — serving the outcome "A successful announcement on a real LAN interface is reported as success even when a loopback, point-to-point or tunnel interface fails to send" (RQ-001, RQ-SRV-010.3); `records::eligible_addresses` then applies that policy to each remaining interface of the enumeration — interface filtering in `net.rs`, address policy in `records.rs` — rather than duplicating the enumeration. The TXT builder takes no socket, so the no-socket test of `RQ-SRV-010.1` needs no network.
