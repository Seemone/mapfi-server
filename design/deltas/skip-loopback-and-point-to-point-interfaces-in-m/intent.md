# A successful announcement on a real LAN interface is reported as success even when a loopback, point-to-point or tunnel interface fails to send.
<!-- intent: derived 5fe0d49..5fe0d49 sha256:f899bf91bc6d7cc8 -->

## Problem

A failed send on a non-LAN interface was turning a working mDNS announcement into a global discovery failure, so the server appeared undiscoverable.

## Outcome

- A successful announcement on a real LAN interface is reported as success even when a loopback, point-to-point or tunnel interface fails to send.

## Baseline and rules

Trunk design at 54a7c29.

## Footprint

**Adds or changes:** RQ-001 (add)
**Relies on:** RQ-SRV-010
**Out of scope:** anything the captured commits do not touch

## Constraints and quality

The code is already on trunk; the delta describes it rather than changing it.

## Priority and lane

Priority low. Light lane.

## Decisions

None.

## Open questions

None.

## Amendments

- 2026-12-21 · user — the user chose to split RQ-SRV-010 into RQ-SRV-010.1/.2/.3 when offered the split question; keep the split footprint entry, and modify RQ-SRV-010.3 because the frozen outcome sentence forces loopback and point-to-point interfaces and loopback addresses to be omitted during enumeration before the address policy.
