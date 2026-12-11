# Operational Guide: Windows First Run

## Interfaces and Usage

- The user-facing file is `docs/windows-first-run.md` <!-- planned-artifact -->; it states the allow path in [[F-SCM-windows-first-run]] (`RQ-SRV-022`).

## Configuration

- The firewall allow adds no server config key (`RQ-SRV-022`).

## Verification and Smoke Tests

- Rows `T-win-doc` and `T-ci-win-smoke` carry the evidence; CI creates no firewall rule.

## Monitoring, Failure Modes, Rollback

- If the user declines the allow, follow the documented manual-entry guidance for HTTP-only operation (`RQ-SRV-022`); do not add a privileged install step.
