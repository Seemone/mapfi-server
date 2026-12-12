# Round: Toolchain

The skeleton is the one the protocol-core member establishes. This member verifies the `rust-developer` Baseline for the conformance fixture — the committed lockfile, edition and MSRV, and the rule's gitignore patterns that `Cargo.toml`/`.gitignore` already carry — and owns the coverage backend exports in `.github/workflows/ci.yml` <!-- planned-artifact -->; it changes neither `Cargo.toml` nor `.gitignore`. On macOS the LLVM tools are exported from the path the rule's platform facts name, GNU `timeout` is substituted by `gtimeout` where it is absent, and the Windows jobs run under Git Bash (`shell: bash`) where GNU `timeout` is on the path. Every gate below reads green on this skeleton before any conformance case is added.

## Gate

| Gate | Command | Expectation |
|---|---|---|
| dep-sync | `cargo fetch --locked` | green |
| lint | `cargo clippy --workspace --all-targets --all-features -- -D warnings` | green |
| format-check | `cargo fmt --all -- --check` | green |
| type-check | `cargo check --workspace --all-targets --all-features --locked` | green |
| test-baseline | `timeout 300s cargo test --workspace --locked --quiet` | green |
| test | `timeout 300s cargo llvm-cov --workspace --locked --json --output-path coverage.json --fail-under-lines 80` | green |
| coverage-per-file | the rule's Coverage parsing helper over `coverage.json`, run after the `test` gate here and in every Tier-1 job | green |

## Ordering

Run this round before `ROUND-01` in `implementation.md`. No conformance case is written until the gate table is green.
