# Operational Guide: Conformance

## Interfaces and Usage

- `mapfi-server selftest` prints the JSON report; this delta adds the `all_ok` field from [[F-SCM-all-ok]] to that report (`RQ-SRV-020`).
- Cases are driven through the real binary; see rows `T-golden-payload`, `T-bytes`, `T-status`, `T-wiring-binary`.

## Configuration

- The fixture module needs no config keys; its values are transcribed from `./INTERFACE.md` §15.

## Verification and Smoke Tests

- Run the full `cargo test` suite (the Testing Plan in `implementation.md` defines the rows); the CLI selftest is invoked by `T-upstream-wiring`.

## Monitoring, Failure Modes, Rollback

- A degraded selftest state is a supported mode on [[F-SCM-restricted-host]] and is asserted by `T-ci-restricted-host`, not treated as a matrix failure (`RQ-SRV-020`).
