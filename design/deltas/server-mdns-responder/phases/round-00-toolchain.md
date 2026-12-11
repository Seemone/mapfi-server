# Round 00: Toolchain

<!-- A pinned delta's round document carries no Resolved Document Set and
     restates no test. Round 00 is the toolchain round: every gate reads green
     on the skeleton after adopting the rule's Baseline. -->

## Round Scope

- Requirement IDs: no feature requirement; this round adopts the `rust-developer`
  Baseline so `T-gates` can read green <!-- env: ENV-002 -->.
- Deliverables: `Cargo.toml` with edition 2021 and rust-version 1.85, committed
  `Cargo.lock`, a minimal compiling entry point <!-- planned-artifact -->,
  `.gitignore` for build and coverage artefacts, and the LLVM coverage
  environment documented for this host. These come from the same Baseline the
  earlier roadmap member adopted; they are not a second crate.
- Depends on: none.

## Gate Table

| Gate | Command | Expectation |
|---|---|---|
| dep-sync | `cargo fetch --locked` | green |
| lint | `cargo clippy --workspace --all-targets --all-features -- -D warnings` | green |
| format-check | `cargo fmt --all -- --check` | green |
| type-check | `cargo check --workspace --all-targets --all-features --locked` | green |
| test-baseline | `timeout 300s cargo test --workspace --locked --quiet` | green |
| test | `timeout 300s cargo llvm-cov --workspace --locked --json --output-path coverage.json --fail-under-lines 80` | green |

## Round File Layout

| File | Responsibility | Key Functions | Entry Points |
|---|---|---|---|
| `Cargo.toml` | edition, MSRV, dependencies | — | `cargo` |
| `Cargo.lock` | locked dependency resolution | — | `cargo --locked` |
| `.gitignore` | ignore build and coverage artefacts | — | `git` |
| minimal entry point <!-- planned-artifact --> | compiles the skeleton | `main` | `cargo run` |

## Round Data Changes

None — this round establishes the toolchain skeleton only.

## Round Tests

`T-gates` (referenced from `implementation.md`, not restated here).
