# Round 00: Toolchain

<!-- A pinned delta's round document carries no Resolved Document Set and
     restates no test. Round 00 is the toolchain round: every gate reads green
     on the skeleton after adopting the rule's Baseline. -->

## Round Scope

- Requirement IDs: no feature requirement; this round adopts the `rust-developer`
  Baseline so `T-gates` can read green <!-- env: ENV-005 -->.
- Deliverables: `Cargo.toml` with edition 2021 and rust-version 1.85, committed
  `Cargo.lock`, a minimal compiling entry point <!-- planned-artifact -->,
  `.gitignore` for build and coverage artefacts, and the LLVM coverage
  environment documented for this host. These come from the same Baseline the
  earlier roadmap member adopted; they are not a second crate.
- Depends on: none.
- `coverage-per-file` enforces the `rust-developer` floor of 70 per file, zero-measurable-line files exempt; the `test` gate enforces `--fail-under-lines 80` overall.

## Gate Table

| Gate | Command | Expectation |
|---|---|---|
| dep-sync | `cargo fetch --locked` | green |
| lint | `cargo clippy --workspace --all-targets --all-features -- -D warnings` | green |
| format-check | `cargo fmt --all -- --check` | green |
| type-check | `cargo check --workspace --all-targets --all-features --locked` | green |
| test-baseline | `timeout 300s cargo test --workspace --locked --quiet` | green |
| test | `timeout 300s cargo llvm-cov --workspace --locked --json --output-path coverage.json --fail-under-lines 80` | green |
| coverage-per-file | `python3 -c "import json,sys;d=json.load(open('coverage.json'));p=lambda l:(float(l.get('percent') or 100.0*l.get('covered',0)/l['count']) if l.get('count',0) else None);sys.exit(1 if [f for s in d['data'] for f in s['files'] if p(f['summary']['lines']) is not None and p(f['summary']['lines'])<70] else 0)"` | green |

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
