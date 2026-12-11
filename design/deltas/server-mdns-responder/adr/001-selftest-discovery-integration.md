# Degraded-discovery state in the protocol-core selftest report

## Status

Proposed

## Context

The outcome of the mDNS delta requires the degraded state to be visible in
`mapfi-server selftest`. That command and its JSON report are owned by the
roadmap sibling `server-protocol-core`, whose scope excludes mDNS discovery.
The roadmap coherence record left the integration question (RL-002) to this
delta's design, and a second selftest report would give the same artifact two
owners.

## Decision

Extend the report built by `server-protocol-core`'s `build_selftest_report`
with one `discovery` check entry reporting `active` or `degraded` and a short
diagnostic. Keep the report and its exit-status rule single; a degraded mode is
a passing check because the discovery contract calls that mode supported. No
new subcommand or CLI option is introduced.

## Consequences

- One selftest report stays the conformance artifact, consumed as-is by
  downstream verification.
- This delta modifies a file owned by the earlier roadmap member; the change is
  one added check entry and leaves the existing checks intact.
