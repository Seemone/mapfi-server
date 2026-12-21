# Requirements — skip-loopback-and-point-to-point-interfaces-in-m

## Added

- **RQ-001** Interface enumeration for mDNS announcements omits loopback and point-to-point interfaces, and an announcement is considered successful when at least one LAN interface was announced on, regardless of a failure on another interface.
  - **Tags**: `mdns`, `discovery`, `interfaces`
  - **Falsifier**: A responder that counts a failed tunnel/loopback send as a global failure, or that still enumerates loopback/p2p interfaces, passes a 'one interface announced' test; an assertion that checks both the filter and the early success return on a non-empty announced set rules it out.

## Modified (overrides baseline)

- **RQ-SRV-010.1** The in-process responder publishes PTR, SRV, TXT, A and AAAA
  records for its own instance under [[F-SMR-service-type]] in [[F-SMR-domain]]
  with TTL [[F-SMR-ttl]] and the cache-flush bits of `INTERFACE.md` §2.3 (PTR
  false; SRV, TXT, A and AAAA true). TXT strings appear in exactly
  [[F-SMR-txt-order]] order — [[F-SMR-txt-v]], `id` equal to the persisted
  `server_id` ([[F-SMR-id-hex]] lowercase hex characters), [[F-SMR-txt-proto]]
  and an optional UTF-8 `name` of [[F-SMR-name-min]]–[[F-SMR-instance-max]]
  bytes with no control characters, omitted when empty — total size under
  [[F-SMR-txt-max]] bytes, with no key outside that order emitted
  {#F-SMR-txt-contract}. The `server_id` is validated by the
  `server-protocol-core` loader of `RQ-SRV-001`, which rejects a supplied value
  that is not [[F-SMR-id-hex]] lowercase hex at startup, so the builder only
  receives a conforming value; TXT `name` is independent of the instance name
  {#F-SMR-identity-source}.
  - **Tags**: `mdns`, `records`, `wire`

- **RQ-SRV-010.2** The DNS instance name follows `INTERFACE.md`
  §2.1/§2.4: `MapFi-` followed by the host label, with a non-empty configured
  `name` overriding it; the host label is this host's name read through a
  cross-platform crate, lowercased and sanitised to one DNS label: each character
  outside `[a-z0-9-]` becomes `-`, runs of `-` are collapsed and leading or
  trailing `-` trimmed, the result is truncated on a character boundary to at
  most [[F-SMR-instance-max]] bytes, and an empty result becomes `mapfi-server`
  — so the instance name is `MapFi-` followed by that lowercase label and the
  SRV target, A owner and AAAA owner carry the same lowercase label with the
  `.local.` suffix {#F-SMR-host-label}. Instance names are printable UTF-8 with control
  characters stripped and truncated on a UTF-8 character boundary to at most
  [[F-SMR-instance-max]] bytes; a base that sanitises to empty becomes
  `MapFi-server`, a configured TXT `name` that is left empty, still carries a
  control character, or exceeds [[F-SMR-instance-max]] bytes is omitted, and
  before a conflict suffix is appended the
  base is re-truncated so base plus suffix stays within
  [[F-SMR-instance-max]] bytes {#F-SMR-instance-sanitize}. SRV carries priority
  [[F-SMR-srv-priority]], weight [[F-SMR-srv-weight]] and the port the HTTP
  listener actually bound; AAAA carries no zone or scope index on the wire and
  no record is published for a name the server does not own
  {#F-SMR-owned-records}.
  - **Tags**: `mdns`, `records`, `wire`

- **RQ-SRV-010.3** The responder joins both query groups
  [[F-SMR-v4-group]] and [[F-SMR-v6-group]] on every eligible interface and
  answers PTR, SRV, TXT, A and AAAA queries for the names it owns, matching
  names case-insensitively and answering no query for any other name (ANY
  optional). A QU-unset query is answered with a multicast reply carrying the
  matching owned records to [[F-SMR-v4-group]] or [[F-SMR-v6-group]] on the
  interface the query arrived on; when the QU bit is set the reply is unicast to
  the query source address and port {#F-SMR-qu-unicast}. To serve the outcome
  "A successful announcement on a real LAN interface is reported as success
  even when a loopback, point-to-point or tunnel interface fails to send",
  loopback and point-to-point interfaces, and loopback addresses on any
  interface, are omitted during enumeration, before the address policy is
  applied; on each remaining interface, link-local and APIPA addresses are
  omitted unless that interface offers no address of a preferred class, and a
  record is never announced on an interface from which its address is not
  reachable {#F-SMR-address-filter}.
  - **Falsifier**: a responder that orders TXT by insertion, hardcodes SRV
    port, answers a query for a name it does not own or keeps
    loopback/point-to-point interfaces or loopback addresses breaks the
    contract — ruled out by `T-txt-order`, `T-srv-port`, `T-record-shapes`,
    `T-query-multicast` and `T-iface-filter`.
  - **Tags**: `mdns`, `records`, `wire`

## Assumes (read-only baseline dependencies)

- `RQ-SRV-001` — relied upon unchanged; its config loader validates `server_id`.
