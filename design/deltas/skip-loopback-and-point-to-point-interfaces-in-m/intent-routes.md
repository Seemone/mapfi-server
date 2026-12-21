# Intent Routes: Skip non-LAN interfaces when announcing

Route ids are `<item>.<k>`, numbering the items of `intent.md` (`O1`, `C1`). A route is a distinct way the item's promise can fail: an input source, a producing or publishing place, or a narrowing condition. `source` is `intent` or a baseline requirement id; `carried_by` names requirement ids of this delta or the baseline; `gated_by` names Testing Plan rows of `implementation.md` that fail when the route does not hold.

## O1

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| O1.1 | Interface-list input to `net.rs::eligible_interfaces`, narrowed by the `is_p2p` and `is_loopback` filters | intent | loopback and point-to-point interfaces are omitted from the enumerated set those filters produce | RQ-001 | T-iface-filter |
| O1.2 | Announce send results published through `self.announced` and `announce()`'s `io::Result`, narrowed by the `announced.is_empty()` early return | intent | a non-empty `announced` set returns `Ok(())` before `first_error` is evaluated, so one LAN success outranks a failure on another interface | RQ-001 | T-one-lan-success |

## C1

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| C1.1 | The captured diff published as an independent falsifiable promise in `requirements.md` (RQ-001 text and falsifier) | intent | the stated promise separates the pre-fix code from 847ef8f: the capture assertion fails before and passes after, rather than merely describing the landed implementation | RQ-001 | T-captured-falsifier |
| C1.2 | The delta's file plan published in `implementation.md#Module & File Layout`, narrowed to files the delta actually adds | intent | `src/discovery.rs` and `src/discovery/net.rs` are recorded as already on trunk for the captured change; the delta adds only the `T-iface-filter`/`T-one-lan-success` Rust tests in those files' test modules, the pure filter helper seam `eligible_from_entries`, and the new `tests/test_captured.py`, so it describes the change instead of implementing it | RQ-001 | T-captured-falsifier |
