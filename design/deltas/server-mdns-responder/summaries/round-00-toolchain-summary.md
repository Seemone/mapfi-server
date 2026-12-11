# Round Summary: Toolchain

### What Changed

- Nothing in the crate: `Cargo.toml` (edition 2021, `rust-version = "1.85"`),
  the committed `Cargo.lock`, `src/main.rs`, `src/` and the `.gitignore` coverage
  entries were already in the tree from the earlier roadmap member
  (`rust-developer` Baseline) and are adopted unchanged, so this delta adds no
  second crate <!-- env: ENV-005 -->.
- No test lines were needed: `T-gates` is proven by the rule's gate set, which
  runs over the existing unit and conformance tests (68 tests).
- This summary records the host's LLVM coverage environment, including the
  sysroot-source exclusion the per-file gate needs on Homebrew rustc
  <!-- env: ENV-005 -->.

### Requirement Checklist Updates

| Requirement ID | Validating Tests | Notes |
|---|---|---|
| RQ-SRV-012 | T-gates | every `phases/round-00-toolchain.md` gate green: overall lines 96.41% (1584/1643) against the 80 floor, and the lowest measured file `src/cli.rs` at 94.82% (568/599) against the 70 floor; `src/main.rs` and `src/service.rs` at 100% |

### Risks, Deviations, Follow-up

- Coverage environment, all three parts exported before the coverage gates:
  `LLVM_COV=/opt/homebrew/opt/llvm/bin/llvm-cov`,
  `LLVM_PROFDATA=/opt/homebrew/opt/llvm/bin/llvm-profdata` (the Homebrew rustc
  sysroot ships no `llvm-tools-preview`), and
  `LLVM_COV_FLAGS="--ignore-filename-regex (/rustc/|/library/(core|alloc|std|panic_unwind)/|/compiler/rustc)"`.
  The third is required because Homebrew compiles `std` from a `/private/tmp`
  build tree <!-- external-ref --> that `cargo-llvm-cov` 0.6.21 does not
  recognise as a sysroot, so `library/core/src/panic.rs` <!-- external-ref -->
  (0/4 lines) would otherwise be scored against the per-file floor;
  cargo-llvm-cov reads no `Cargo.toml`
  metadata and its `[env]` config does not reach the external subcommand, so the
  flag has to come from the calling shell <!-- env: ENV-005 -->.
- Deviation routed to design: the rule's `coverage-per-file` gate carries no
  such exclusion, so the gate command on its own reads red on any crate that
  expands `panic!`; recorded as a gap rather than worked around.
- Other Tier-1 targets remain assumed <!-- env: ENV-006 -->.
