# Operational Guide: General

## Orientation

This delta verifies the frozen v1 contract (`RQ-SRV-020`), publishes the cross-OS matrix (`RQ-SRV-021`) and documents Windows first run (`RQ-SRV-022`). Use the `rust-developer` gates; never change the wire to make a case pass.

## Interfaces and Usage

- The built `mapfi-server` binary and its `selftest` subcommand are the surfaces under test.

## Configuration

- No new configuration keys are introduced; the golden fixtures are transcribed from `./INTERFACE.md` §15.

## Verification and Smoke Tests

- Run the gate set in `phases/round-00-toolchain.md` before any conformance case.
- Test rows live only in the Testing Plan of `implementation.md`; cite them by id.

## Monitoring, Failure Modes, Rollback

- A failing golden or contract case means the binary drifted from the frozen contract; fix the implementation, not the fixture (`RQ-SRV-020`).
