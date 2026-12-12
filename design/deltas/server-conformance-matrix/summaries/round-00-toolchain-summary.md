# Round Summary: Toolchain

### What Changed

- Verified the protocol-core skeleton for the conformance fixture — the committed `Cargo.lock`, `edition = "2021"`, `rust-version = "1.85"` and the rule's gitignore patterns — without changing `Cargo.toml` or `.gitignore`; no source or test line was needed because every gate already reads green on this tree.
- Added `.github/workflows/ci.yml` (RQ-SRV-021): the six-target Tier-1 matrix (Linux x86_64 glibc, Linux x86_64 musl, Linux aarch64, macOS x86_64, macOS aarch64, Windows x86_64), best-effort FreeBSD/NetBSD/OpenBSD Tier-2 jobs with `continue-on-error: true`, a restricted-multicast Linux job that holds UDP 5353 without `SO_REUSEADDR`/`SO_REUSEPORT`, and a Windows smoke job using loopback HTTP and the CLI selftest with no firewall rule. `fail-fast` is `false`; every Tier-1 job exports the LLVM coverage backend, substitutes `gtimeout` when `timeout` is absent, runs the rule's `env-verify` and then its gates (including `coverage-per-file`), and Windows jobs run under Git Bash (`shell: bash`).
- No test lines were added: this round's evidence is the `rust-developer` gate set (`T-rust-gates`, `T-coverage`) plus the CI job matrix (`T-ci-tier1`, `T-ci-tier2`, `T-ci-restricted-host`, `T-ci-win-smoke`), which only a hosted-runner execution can prove.

### Gate Evidence

| Gate | Command | Result |
|---|---|---|
| dep-sync | `cargo fetch --locked` | exit 0 |
| lint | `cargo clippy --workspace --all-targets --all-features -- -D warnings` | exit 0, zero warnings |
| format-check | `cargo fmt --all -- --check` | exit 0 |
| type-check | `cargo check --workspace --all-targets --all-features --locked` | exit 0 |
| test-baseline | `timeout 300s cargo test --workspace --locked --quiet` | exit 0 — 58 unit + 32 conformance + 3 discovery = 93 passed, 0 failed |
| test | `timeout 300s cargo llvm-cov --workspace --locked --json --output-path coverage.json --fail-under-lines 80` | exit 0 — overall 93.00% (3601/3872 lines) |
| coverage-per-file | the rule's Coverage parsing helper over `coverage.json` | exit 0 — lowest measured file `src/discovery/net.rs` 86.14%; `src/main.rs` and `src/service.rs` 100% |

The `test` and `coverage-per-file` gates ran with the host export
`LLVM_COV_FLAGS="--ignore-filename-regex (/rustc/|/library/(core|alloc|std|panic_unwind)/|/compiler/rustc)"`;
without it Homebrew rustc's `/private/tmp`-built std contributes `library/core/src/panic.rs` <!-- external-ref --> at 0/4 lines to the report and the per-file helper exits 1. The workflow sets the same exclusion at the top level.

### Requirement Checklist Updates

| Requirement ID | Validating Tests | Notes |
|---|---|---|
| `RQ-SRV-021` | `T-rust-gates`, `T-coverage`; CI rows `T-ci-tier1`, `T-ci-tier2`, `T-ci-restricted-host`, `T-ci-win-smoke` | Gate ladder green on this skeleton before any conformance case: overall 93.00% (3601/3872) against the 80 floor, lowest file 86.14% against the 70 per-file floor. The CI rows are implemented in `.github/workflows/ci.yml` and stay unproven until the workflow runs on a hosted runner. |

### Risks, Deviations, Follow-up

- Coverage environment (routed to design as a gap): on Homebrew rust 1.85.0 the rule's per-file helper scores the compiler's own macro-expansion sources unless `LLVM_COV_FLAGS` excludes them; the rule's platform facts and `operational-guides/ci.md` name only `LLVM_COV`/`LLVM_PROFDATA`. The workflow carries the exclusion explicitly.
- The Tier-1 smoke asserts the report's `all_ok` field (RQ-SRV-020); that field arrives with the conformance round, so a CI run before it lands is expected red on that one assertion only.
- Hosted-runner assumptions: `ubuntu-24.04-arm` (Linux aarch64), `macos-13` (Intel macOS) and `macos-14` (arm64 macOS); Tier-2 `cross` support for NetBSD/OpenBSD is best effort by design and cannot block the matrix.
- No `Cargo.toml` or `.gitignore` change, and no conformance case added — the round-scope boundary held.
