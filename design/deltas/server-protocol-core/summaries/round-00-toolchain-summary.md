# Round Summary: Toolchain

### What Changed

- `Cargo.toml`: workspace root crate `mapfi-server`, edition 2021, `rust-version = "1.85"`, no dependencies yet <!-- env: ENV-002 -->.
- `Cargo.lock`: committed lockfile (format version 4) resolving the single
  `mapfi-server` package, so every `--locked` gate reads the same resolution.
- `src/main.rs`: minimal compiling entry point (`identity` + `main`) with the
  unit test `t_gates_entry_point_is_wired`, which exercises the whole file.
- `.gitignore`: ignores `target/` and the coverage artefacts (`coverage.json`,
  `*.profraw`, `*.profdata`, `lcov.info`).
- Gate run: dep-sync, lint, format-check, type-check, test-baseline, test and
  coverage-per-file all green; overall line coverage 100% (12/12), per-file
  minimum 100% (`src/main.rs`).

### Requirement Checklist Updates

| Requirement ID | Validating Tests | Notes |
|---|---|---|
| RQ-SRV-005 | T-gates | toolchain round: every `phases/round-00-toolchain.md` gate green, overall coverage 100% and per-file 100% (floors: 80% overall, 70% per file) |

### Risks, Deviations, Follow-up

- Coverage environment: the active toolchain is Homebrew rust 1.85.0, whose
  sysroot ships only `rust-objcopy`, so `cargo llvm-cov` cannot find
  `llvm-tools-preview` on its own. The host's executable LLVM coverage binaries
  (`/opt/homebrew/opt/llvm/bin/llvm-cov` and `llvm-profdata`, LLVM 19.1.7) are
  exported through `LLVM_COV`/`LLVM_PROFDATA` before the coverage gate runs
  <!-- env: ENV-002 -->.
- No deviations from the round scope: the crate carries no dependencies yet;
  ROUND-01 adds them and regenerates `Cargo.lock`.
- ENV-003 (other Tier-1 targets build the same binary) remains assumed until
  those toolchains exist on a host <!-- env: ENV-003 -->.
