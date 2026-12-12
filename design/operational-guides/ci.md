# Operational Guide: CI

## Interfaces and Usage

- `.github/workflows/ci.yml` <!-- planned-artifact --> defines the Tier-1 matrix from [[F-SCM-tier1-targets]] and the best-effort jobs from [[F-SCM-tier2-policy]] (`RQ-SRV-021`).

## Configuration

- The workflow exports the coverage backend variables the rule's platform facts require; no repository config keys are added.

## Verification and Smoke Tests

- Rows `T-ci-tier1`, `T-ci-tier2`, `T-ci-restricted-host` and `T-ci-win-smoke` carry the evidence.

## Monitoring, Failure Modes, Rollback

- Tier-2 failures do not block the matrix; a Tier-1 failure on any target in [[F-SCM-tier1-targets]] does (`RQ-SRV-021`).
