# Intent Routes: In-process pure-Rust mDNS responder

Route ids are `<item>.<k>`. Sources are the frozen contract (`INTERFACE.md`
v1.1.0 §2, §8, §10, §11, §15) or the intent. `carried_by` names a requirement
of this delta; `gated_by` names a row of `implementation.md`'s Testing Plan.
The existing `server-protocol-core` implementation carries no discovery route
<!-- env: ENV-004 -->; its `server_id` and config contract are relied on
read-only (`RQ-SRV-001`).

## O1

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| O1.1 | TXT construction and exact ordering | INTERFACE.md §2.2, §15.2 | strings in [[F-SMR-txt-order]] order with the [[F-SMR-txt-v]]/[[F-SMR-txt-proto]] literals, [[F-SMR-id-hex]]-char `id`, optional `name`, under [[F-SMR-txt-max]], with no socket | RQ-SRV-010 | T-txt-order |
| O1.2 | Identity source for TXT `id` and DNS instance name | intent Footprint "Relies on"; INTERFACE.md §2.1, §2.4 | TXT `id` is the persisted `server_id`; the DNS instance name follows INTERFACE.md (`MapFi-<hostname>`, config `name` override) and is stable across restarts; TXT `name` stays independent | RQ-SRV-010 | T-identity-source |
| O1.3 | PTR/SRV/TXT/A/AAAA shapes, TTL and cache-flush bits | INTERFACE.md §2.3 | one set of owned records at [[F-SMR-ttl]] with PTR false and the rest true; the SRV target and the A/AAAA owner are the host label + `.local.`; SRV carries the bound port; AAAA without a scope index; own names only | RQ-SRV-010 | T-record-shapes |
| O1.4 | Per-interface address eligibility | INTERFACE.md §2.3, §10 P-3 | link-local, loopback and [[F-SMR-apipa]] addresses omitted unless they are the only usable ones, and no record announced on an unreachable interface | RQ-SRV-010 | T-address-filter, T-no-spoofing |
| O1.5 | Instance-name sanitisation and truncation | INTERFACE.md §2.4 step 1 | printable UTF-8, control characters stripped, truncated to [[F-SMR-instance-max]] bytes before probing | RQ-SRV-010 | T-instance-sanitize |
| O1.6 | Ordinary QU-unset service query answered multicast | INTERFACE.md §2.1, §2.3 | the responder joins [[F-SMR-v4-group]] and [[F-SMR-v6-group]] and answers a QU-unset query for an owned name with a multicast reply on the arrival interface; foreign names get no answer | RQ-SRV-010 | T-query-multicast |

## O2

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| O2.1 | Probing and conflict suffixes | INTERFACE.md §2.4 steps 2–4 | [[F-SMR-probe-count]] probes [[F-SMR-probe-gap]] ms apart, `-2`/`-3` suffixes, up to [[F-SMR-conflict-attempts]] candidate names, then HTTP-only on exhaustion | RQ-SRV-011 | T-probe-conflict |
| O2.2 | Startup announcements and periodic refresh | INTERFACE.md §2.3 | [[F-SMR-announce-count]] announcements [[F-SMR-announce-gap]] s apart, then refresh every [[F-SMR-refresh]] s | RQ-SRV-011 | T-announce-refresh |
| O2.3 | Refresh on interface/IP change | INTERFACE.md §2.3, §8.3 | an interface/IP change — detected by re-enumerating at each refresh tick — triggers an immediate announcement, not the periodic timer | RQ-SRV-011 | T-interface-change |
| O2.4 | Goodbye on clean shutdown | INTERFACE.md §2.3, §10 P-8 | all owned records at TTL [[F-SMR-goodbye-ttl]] on every announced interface | RQ-SRV-011 | T-goodbye |
| O2.5 | Cross-platform interface enumeration | INTERFACE.md §10 P-3 | enumeration through a portable API; no `/proc/net/*`, hand-rolled ioctl or OS-specific API in shared code | RQ-SRV-011 | T-no-os-utility |

## O3

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| O3.1 | UDP bind failure | INTERFACE.md §2.7, §10 P-9 | bind failure on [[F-SMR-mdns-port]] keeps HTTP serving and logs a clear diagnostic; no exit | RQ-SRV-012 | T-bind-failure |
| O3.2 | Degraded state visible in selftest | intent O3; roadmap ruling RL-002; `server-protocol-core` selftest report | the report gains a `discovery` entry (`name`/`ok`/`detail`) whose `detail` is empty when active and `degraded: <reason>` when multicast is unusable, with its top-level verdict otherwise unchanged | RQ-SRV-012 | T-selftest-degraded, T-selftest-active |
| O3.3 | Name-conflict exhaustion as a degraded trigger | INTERFACE.md §2.4 step 3, §10 P-9 | exhausting conflict attempts also logs a clear error and continues in HTTP-only mode | RQ-SRV-011 | T-probe-conflict |

## O4

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| O4.1 | No OS utility, daemon, native adapter or privilege | INTERFACE.md §10 P-1, P-2; intent O4 | responder code invokes no shell utility, native Bonjour/Avahi service or privileged step on the default path | RQ-SRV-011 | T-no-os-utility |
| O4.2 | Runtime multicast availability | INTERFACE.md §10 P-12 | availability is decided at runtime, not by compile-time OS checks | RQ-SRV-012 | T-runtime-detect |

## D1

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| D1.1 | Pure-Rust responder as default | intent D1; INTERFACE.md §10 P-1 | all discovery work runs inside the process; native adapters stay feature-flagged and never required | RQ-SRV-011 | T-no-os-utility |

## D2

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| D2.1 | Fallback rather than exit | intent D2; INTERFACE.md §10 P-9 | a failed bind leaves the HTTP listener and the process up; crashing or refusing to start is not an outcome | RQ-SRV-012 | T-bind-failure |

## D3

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| D3.1 | Independent behaviour areas | intent D3 | record construction, lifecycle and fallback each carry their own requirement and gating rows | RQ-SRV-010, RQ-SRV-011, RQ-SRV-012 | T-txt-order, T-announce-refresh, T-bind-failure |

## C1

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| C1.1 | No cross-interface spoofing | INTERFACE.md §2.3; intent C1 | no record is announced on an interface it is not reachable from | RQ-SRV-010 | T-no-spoofing |
| C1.2 | Address filtering | INTERFACE.md §2.3; intent C1 | on each interface, link-local, loopback and APIPA are omitted unless that interface offers no address of a preferred class | RQ-SRV-010 | T-address-filter |
| C1.3 | SRV advertises the actual bound port | INTERFACE.md §2.5; intent C1 | SRV carries the port the HTTP listener bound, including an OS-assigned port | RQ-SRV-010 | T-srv-port |
| C1.4 | QU queries answered unicast | INTERFACE.md §2.3; intent C1 | a QU query is answered to the query source address and port only | RQ-SRV-010 | T-qu-unicast |
| C1.5 | Foreign-name queries unanswered | INTERFACE.md §2.3; intent C1 | a query for a name the server does not own gets no answer; owned names match case-insensitively, which T-query-multicast checks with a mixed-case owned name | RQ-SRV-010 | T-query-multicast |

## C2

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| C2.1 | Runtime, not compile-time detection | intent C2; INTERFACE.md §10 P-12 | multicast capability is observed at runtime and the fallback follows that observation | RQ-SRV-012 | T-runtime-detect |

## C3

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| C3.1 | Rust developer gates green | intent C3; rule `rust-developer` | all round-00 gates green with the rule's coverage floors | RQ-SRV-012 | T-gates |
| C3.2 | TXT construction without a socket | INTERFACE.md §10; intent C3 | TXT is built by a pure function and asserted without opening a socket | RQ-SRV-010 | T-txt-order |
| C3.3 | Degraded-startup test | intent C3 | a multicast-unusable startup (bind, join, send or receive failure) is exercised without a real network peer | RQ-SRV-012 | T-bind-failure, T-runtime-detect |
| C3.4 | Selftest TXT check | INTERFACE.md §10; intent C3 | `mapfi-server selftest` verifies TXT construction against the golden order without a socket | RQ-SRV-012 | T-selftest-txt |
