# Open scope notes

Written by the gate at golden. Nothing here blocked golden.

- O2: scope chosen by the author, not reviewed by an engineer.
- C3: scope chosen by the author, not reviewed by an engineer.

## Calls made on your behalf

Assumed premises: the design relies on these, they cannot be probed now, and the gate accepted them automatically. Reject one before apply by asking for a redesign without it.

- ENV-006: The same binary builds and its unit tests pass on the other Tier-1 targets named in INTERFACE.md section 10. - if wrong: the portability section is rewritten around the failing target before apply
- ENV-007: The gate host has at least one multicast-capable, IPv6-enabled interface and can bind UDP 5353 with 'SO_REUSEADDR' plus 'SO_REUSEPORT'. - if wrong: T-selftest-active and T-query-multicast are recorded as skipped with that reason on the host, and the responder is exercised through inje...

The author settled these on your behalf (an outcome sentence of your intent forced the change, or the intent had to win a doubt). Reverse one by amending the intent.

- a degraded 'discovery' check is a passing check
- requirement IDs were aligned to the three
- the intent's "same persisted identity" for the DNS
- degraded mode is triggered by any failed runtime
- RL-002 is resolved by extending
