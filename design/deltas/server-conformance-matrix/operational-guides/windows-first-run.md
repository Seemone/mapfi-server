# Operational Guide: Windows First Run

## Interfaces and Usage

- The user-facing file is `docs/windows-first-run.md` <!-- planned-artifact -->; it states the allow path in [[F-SCM-windows-first-run]] (`RQ-SRV-022`).

## Configuration

- The firewall allow adds no server config key (`RQ-SRV-022`).

## Verification and Smoke Tests

- Rows `T-win-doc` and `T-ci-win-smoke` carry the evidence; CI creates no firewall rule.

## Monitoring, Failure Modes, Rollback

- If the user declines the allow, the server stays unreachable from the phone: the firewall blocks the advertised TCP port as well as UDP 5353, so manual `host:port` entry does not work either; the allow must be granted, or the network profile changed. Manual-entry/HTTP-only is the separate UDP-5353-unavailable mode ([[F-SCM-restricted-host]]), not this one (`RQ-SRV-022`).
