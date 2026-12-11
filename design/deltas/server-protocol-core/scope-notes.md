# Open scope notes

Written by the gate at golden. Nothing here blocked golden.

- O2: scope chosen by the author, not reviewed by an engineer.
- O3: scope chosen by the author, not reviewed by an engineer.
- O4.4 left out by the author: TXT construction without a socket - mDNS discovery is out of scope in the intent and TXT construction is owned by the sibling 'server-mdns-responder' del...

## Calls made on your behalf

Assumed premises: the design relies on these, they cannot be probed now, and the gate accepted them automatically. Reject one before apply by asking for a redesign without it.

- ENV-003: The same binary builds and its unit tests pass on the other Tier-1 targets named in INTERFACE.md section 10. - if wrong: the binary is not Tier-1 portable as the intent requires, so the failing target's code is fixed before the binary is presented as portabl...

The author settled these on your behalf (an outcome sentence of your intent forced the change, or the intent had to win a doubt). Reverse one by amending the intent.

- a missing 'X-Mapfi-Protocol' header, or a present but
- TXT construction is not implemented or checked by
