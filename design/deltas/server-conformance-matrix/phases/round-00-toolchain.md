# Round: Toolchain

The skeleton is the one the protocol-core member establishes. This member adopts the `rust-developer` Baseline for the conformance fixture: committed lockfile, edition and MSRV in the manifest, the rule's gitignore patterns, and the coverage backend exports in `.github/workflows/ci.yml` <!-- planned-artifact -->; on macOS the LLVM tools are exported from the path the rule's platform facts name, and GNU `timeout` is substituted by `gtimeout` where it is absent. Every gate below reads green on this skeleton before any conformance case is added.

## Gate

| Gate | Command | Expectation |
|---|---|---|
| dep-sync | `cargo fetch --locked` | green |
| lint | `cargo clippy --workspace --all-targets --all-features -- -D warnings` | green |
| format-check | `cargo fmt --all -- --check` | green |
| type-check | `cargo check --workspace --all-targets --all-features --locked` | green |
| test-baseline | `timeout 300s cargo test --workspace --locked --quiet` | green |
| test | `timeout 300s cargo llvm-cov --workspace --locked --json --output-path coverage.json --fail-under-lines 80` | green |

## Ordering

Run this round before `ROUND-01` in `implementation.md`. No conformance case is written until the gate table is green.
