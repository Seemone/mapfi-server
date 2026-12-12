# Round Summary: Toolchain

### What Changed

- Verified the protocol-core skeleton for the conformance fixture (committed lockfile, edition and MSRV, rule gitignore patterns) without changing `Cargo.toml` or `.gitignore`; added the coverage backend exports to the CI workflow.
- Every gate listed in `phases/round-00-toolchain.md` reads green before conformance cases are added.

### Requirement Checklist Updates

| Requirement ID | Validating Tests | Notes |
|---|---|---|
| `RQ-SRV-021` | `T-rust-gates`, `T-coverage` | gate and coverage evidence is captured before the conformance slice |

### Risks, Deviations, Follow-up

- macOS coverage needs the LLVM backend variables that the rule's platform facts name; the CI workflow carries them.
