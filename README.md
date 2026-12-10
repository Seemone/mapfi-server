# MapFi — server (Rust)

This is the measurement-server repository.

## Read first

- [`INTERFACE.md`](INTERFACE.md) — **normative** contract. Implement exactly §2 (mDNS/TXT/SRV), §3–§6 (HTTP endpoints, error model, measurement semantics), §7 (versioning), **§10 (portability — binding)**, §15 (conformance checklist).
- [`SPEC.md`](SPEC.md) — product context; §5 architecture and §6 server summary.

When this folder is split into its own repo, copy `INTERFACE.md` to the repo root and keep it byte-identical to the app's copy; any protocol change bumps `protocol`.

## Hard constraints

- One self-contained binary. **No OS daemon, utility, or privileged install** — mDNS is answered in-process in Rust on every supported OS (Linux glibc/musl, macOS, Windows, BSDs).
- Portable crates only (`tokio`, `axum`/`hyper`, `serde`, `mdns-sd` or equivalent, `socket2`, `if-addrs`, `dirs`, `uuid`, `clap`, `tracing`, `ctrlc`). No hardcoded paths, no `/proc`, no shelling out.
- If UDP 5353 cannot be bound, keep serving HTTP and print a clear diagnostic; never crash (manual discovery still works).
- No persistence of client data, no logs of measurements, no outbound Internet calls.
- `mapfi-server selftest` must print an all-ok JSON report — this is the OS-independent conformance check.

Rust interface stubs are in [`INTERFACE.md` §13](INTERFACE.md); the Tier-1/Tier-2 verification matrix is in [§10](INTERFACE.md).
