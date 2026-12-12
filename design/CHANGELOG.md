# Changelog

## Unreleased

- Adds a conformance suite that verifies the frozen payload vectors, canonical JSON and server-side contract cases against the real binary over real sockets, plus an `all_ok` selftest verdict. Publishes a cross-OS CI matrix with best-effort BSD jobs and a degraded multicast mode. Documents a user-level Windows first-run firewall path and verifies the server leaves no client data behind.
- Adds an in-process, pure-Rust mDNS responder that advertises the MapFi server over PTR/SRV/TXT/A/AAAA records, with golden-order TXT, probe-and-conflict naming, periodic refresh, goodbye on shutdown and QU-aware replies. Interface enumeration is portable and address-filtered. A runtime multicast probe degrades to HTTP-only when the network blocks multicast, surfaced as discovery and txt entries in the existing selftest report.
- mapfi-server adds the v1 HTTP protocol core: hello, ping and a deterministic xorshift64* download with clamped sizing and a structured error envelope, plus file-based configuration with a stable persisted server identity and an OS-assigned ephemeral listener. A selftest command runs conformance checks and prints a JSON report, exiting non-zero on failure. Round 00 adopts the rust-developer toolchain skeleton.


