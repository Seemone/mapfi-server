# MapFi Interface Contract v1.1.0 — normative

**Status:** frozen for M0/M1; implementation-ready. Hardened 2026-12-05 (document revision only — wire `protocol` remains `1`).
**Change from v1.0.0:** added optional `hello.limits.warmup_bytes` and `hello.nic_mbps`; defined the warm-up burst, parallel-stream option, per-network calibration baseline and `quality_ratio`; extended CSV export. No endpoint or TXT change, so protocol 1 clients remain compatible.
**Applies to:** `app/` (Swift, iOS 17+) and `server/` (Rust).
**Canonical copy:** this file. When the folders become two repos, copy it verbatim into both. Any protocol change requires a version bump and edits to both copies.
**Keywords:** MUST / MUST NOT / SHOULD / MAY are RFC 2119 style.
**Scope note:** this document defines the *boundary* only. ARKit, grid, heatmap, floors and link grouping are app-internal and MUST NOT appear in requests. Server internals are unconstrained except where this document says otherwise.

---

## Table of contents

1. Vocabulary and principles
2. Discovery — Bonjour / mDNS
3. Transport and connection model
4. Endpoints
5. Error model and app reaction table
6. Measurement semantics
7. Versioning and compatibility
8. Sequence diagrams and state machines
9. JSON Schemas (draft 2020-12)
10. Server portability requirements
11. Configuration and persistence
12. Swift-side interface (illustrative)
13. Rust-side interface (illustrative)
14. Export schema
15. Golden vectors and conformance tests
16. Non-goals and deferred items

---

## 1. Vocabulary and principles

| Term | Meaning |
|---|---|
| Server | One running `mapfi-server` process on the LAN, identified by stable `server_id` |
| Client / app | The iOS app; the only consumer of this API in v1 |
| Link | The WiFi association observed on the phone (`bssid:<hex>` / `ssid:<name>` / `unknown`) — app-internal, attached to samples |
| Sample | One 0.5 m waypoint with position, floor, link, and probe result — app-internal |
| Probe | One RTT sequence + one download, executed at a sample |
| Wire | Bytes crossing the app⇄server boundary: mDNS records, HTTP headers, JSON, payload bytes |

Principles:

- The server is a **dumb source of bytes and timestamps**. It stores no client data, computes no metrics, and makes no network calls other than mDNS replies.
- The app computes everything: RTT, throughput, floors, heatmap. The server never sees position, SSID/BSSID, or session data.
- Requests carry **no body** in v1. The only variable input is `bytes` on `/v1/download`.
- All numbers are base-10; all times are Unix epoch milliseconds (`int64`) unless stated otherwise.
- Unknown JSON fields and unknown TXT keys MUST be ignored. Known field names and types MUST NOT change within protocol version 1.

---

## 2. Discovery — Bonjour / mDNS

### 2.1 Service identity

| Property | Value |
|---|---|
| Service type | `_mapfi-probe._tcp.local.` |
| Instance name | `MapFi-<hostname>` (default), configurable |
| Domain | `local.` |
| Transport | TCP |
| TTL | 120 s for PTR, SRV, TXT, A, AAAA |
| Query groups | IPv4 multicast `224.0.0.251:5353`, IPv6 multicast `[ff02::fb]:5353` |

### 2.2 TXT record

TXT strings MUST appear in this exact order (deterministic golden tests):

| # | Key | Required | Example | Rules |
|---|---|---|---|---|
| 1 | `v` | yes | `v=1` | Decimal integer, current value `1` |
| 2 | `id` | yes | `id=4f3a9c8e1d214a3bb1f0d2e6c7a59b01` | 32 lowercase hex chars, no dashes; stable across restarts |
| 3 | `proto` | yes | `proto=http/1.1` | Fixed value for v1 |
| 4 | `name` | no | `name=Study NUC` | UTF-8, 1–63 bytes, no control characters; omitted if empty |

Total TXT size MUST be < 400 bytes. Unknown keys are ignored by the app but MUST NOT be emitted by the server in v1.

### 2.3 DNS records and response behavior

For instance `MapFi-StudyNUC._mapfi-probe._tcp.local.` with target `studynuc.local.`:

```
PTR  _mapfi-probe._tcp.local.        -> MapFi-StudyNUC._mapfi-probe._tcp.local.     (cache-flush: false)
SRV  MapFi-StudyNUC._mapfi-probe._tcp.local. -> priority 0, weight 0, port 8787, target studynuc.local.  (cache-flush: true)
TXT  MapFi-StudyNUC._mapfi-probe._tcp.local. -> [v=1, id=..., proto=http/1.1, name=Study NUC]  (cache-flush: true)
A    studynuc.local. -> 192.168.1.42                                                 (cache-flush: true)
AAAA studynuc.local. -> fe80::…                                                       (cache-flush: true)
```

- AAAA records MUST NOT contain a zone/scope index on the wire; the app adds the interface scope when connecting.
- The server MUST answer PTR, SRV, TXT, A and AAAA queries for its own records. It MAY answer ANY. It MUST NOT answer for other names.
- If the query has the QU (unicast response) bit set, the server MUST reply unicast to the source address and source port.
- On startup the server MUST send two unsolicited announcements 1 s apart. It MUST refresh at 60 s intervals (TTL/2) and immediately after an interface/IP change.
- On clean shutdown it MUST send a goodbye packet (all owned records with TTL 0) on every interface it announced on (see P-8).
- A/AAAA records MUST be announced for every eligible active interface. Link-local, loopback and APIPA (`169.254.*`) addresses MUST be omitted unless they are the only usable addresses.
- The server MUST NOT announce the same record on an interface it is not reachable from (no cross-interface spoofing).

### 2.4 Instance naming and conflicts

1. Base name is `MapFi-<hostname>`; config `name` overrides it. Sanitize to printable UTF-8, strip control characters, truncate to 63 bytes.
2. Before announcing, the server probes twice, 250 ms apart, by querying the chosen instance name.
3. If another host claims it, append `-2`, `-3`, … and re-probe, up to 10 attempts. If all collide, log a clear error and continue in HTTP-only mode (P-9).
4. The displayed `name` in TXT is independent of the DNS instance name; the app shows TXT `name`, falling back to the instance name, then to `id`.

### 2.5 Port selection

- Preferred TCP port: `8787`. If binding fails, bind port `0` (OS-assigned) and advertise the actual port in SRV.
- The SRV port is authoritative. The app MUST NOT hardcode `8787` for discovered servers.
- Manual entry in Settings requires an explicit `host:port`; there is no default for manual entry.
- The server MUST listen on all eligible interfaces (portable wildcard bind), not only loopback.

### 2.6 App-side discovery behavior

- Browse with `NWBrowser.Descriptor.bonjourWithTXTRecord(type: "_mapfi-probe._tcp", domain: "local.")`.
- Required plist keys: `NSLocalNetworkUsageDescription`, `NSBonjourServices = ["_mapfi-probe._tcp"]`, ATS local-networking exception for cleartext HTTP.
- Deduplicate results by TXT `id`; sort by TXT `name` then `id`.
- Persist the selected `server_id` and last successful endpoint. On reconnect, re-resolve the endpoint first; use the cached endpoint for one immediate retry only.
- Discovery target: service appears within **3 s** of server cold start (S-2 spike).
- Two servers with the same `id` at once is a misconfiguration; the app SHOULD warn and prefer the one with the lower measured RTT.
- If discovery finds nothing after 3 s, show manual entry with the last successful host/port prefilled.

### 2.7 Degraded discovery

If UDP 5353 cannot be bound (sandbox, restricted container, port in use, OS without multicast):

- Server MUST stay up serving HTTP and log a clear diagnostic (P-9).
- App finds nothing via Bonjour; manual entry works.
- This is a supported mode, not a failure of M1; it MUST be reported distinctly in `selftest`.

---

## 3. Transport and connection model

- HTTP/1.1 over TCP, cleartext, LAN-only. No TLS in v1 (manual trust would break plug-and-play).
- Every request MUST include `X-Mapfi-Protocol: 1`. Every response MUST echo it, including errors. Missing header MAY be treated as `1` in development builds; production builds SHOULD answer `426`.
- App connect timeout: **2 s**. App request limit: **5 s** from the request, for `/v1/download` until its first body byte; then the §6.2 window applies. Timers enforce the limits and close the connection. No body data by the limit: no value.
- Server read-header timeout: **5 s**; idle keep-alive timeout: **30 s**; graceful shutdown drain: **2 s**.
- Keep-alive MUST be supported. The app uses one persistent connection for the whole probe sequence and re-establishes it after any transport error. It also opens a new connection, with a new `hello`, after it cut a warm-up or a measured download. The server sees an aborted transfer.
- Concurrency: server MUST support **2 simultaneous connections from one client** and at most **4 concurrent `/v1/download` streams** globally. Additional downloads receive `503 busy` (§5). `/v1/hello` and `/v1/ping` are not rate limited in v1.
- Sustained normal load: 1 probe per second per client, i.e. 3 pings + 1 download per second. Server MUST handle that without throttling.
- No compression, no chunked transfer encoding on `/v1/download` (Content-Length is required), no redirects, no cookies, no authentication.
- Request bodies MUST be empty. A non-empty body on GET is ignored by the server but MUST NOT be sent by the app.

### 3.1 Method and path handling

| Request | Server response |
|---|---|
| `GET /v1/hello`, `GET /v1/ping`, `GET /v1/download` | as specified in §4 |
| Any other path | `404 not_found` |
| Known path with `POST`/`PUT`/… | `405 method_not_allowed` + `Allow: GET` header |
| `HEAD /v1/hello` etc. | SHOULD be supported with same headers, no body; not required by app |
| `OPTIONS *` | MAY return `204`; not required |
| Query keys other than `bytes` | ignored |
| Duplicate `bytes` | `400 bad_request` |
| Trailing slash `/v1/download/` | `404 not_found` |

---

## 4. Endpoints

### 4.1 `GET /v1/hello`

Handshake, capability check and connection warm-up. Called **once per session**, before the first probe, and again after a transport reconnect.

Request: no parameters, empty body, header `X-Mapfi-Protocol: 1`.

Response `200 OK`:

```http
HTTP/1.1 200 OK
Content-Type: application/json; charset=utf-8
Content-Length: 258
Cache-Control: no-store
X-Mapfi-Protocol: 1

{
  "protocol": 1,
  "server_id": "4f3a9c8e1d214a3bb1f0d2e6c7a59b01",
  "name": "Study NUC",
  "capabilities": ["download", "ping"],
  "limits": {
    "min_bytes": 1024,
    "max_bytes": 67108864,
    "default_bytes": 8388608,
    "warmup_bytes": 1048576
  },
  "nic_mbps": 1000,
  "server_time_ms": 1733445600123
}
```

Field semantics:

| Field | Meaning |
|---|---|
| `protocol` | Server protocol version; app MUST abort survey if `> 1` or `< 1` |
| `server_id` | Stable UUID matching TXT `id`; mismatch means wrong/misconfigured server → abort |
| `name` | Display name; optional |
| `capabilities` | Sorted array of supported feature strings. Known in v1: `ping`, `download`. App MUST ignore unknown strings |
| `limits.min_bytes`, `max_bytes`, `default_bytes` | Byte bounds for `download`; app MUST clamp its configured payload to these |
| `limits.warmup_bytes` | Recommended size of the discarded warm-up burst before each measured download (§6.2). If absent, use `1048576`. Clamp to `[262144, 4194304]` |
| `nic_mbps` | Configured speed of the server's wired NIC, informational only. `0` or absent means unknown. MUST NOT be used as the calibration baseline (§6.4); used only as a sanity ceiling check |
| `server_time_ms` | Informational clock value; app MUST NOT use it for RTT |

### 4.2 `GET /v1/ping`

Response `200 OK`:

```json
{ "ok": true, "server_time_ms": 1733445600124 }
```

`ok` is always `true` on success. `server_time_ms` MUST be non-decreasing across responses from the same server process (monotonic wall clock or equivalent). The server MUST NOT delay, sleep, or buffer this response.

### 4.3 `GET /v1/download?bytes=N`

`N` parsing algorithm (normative):

1. If `bytes` absent → use `8388608`.
2. If `bytes` present more than once → `400 bad_request`.
3. Value MUST match `^[0-9]{1,10}$` (leading zeros allowed). Otherwise → `400 bad_request`.
4. Parse as unsigned decimal. If parse overflows → `400 bad_request`.
5. Clamp: `N = max(1024, min(N, 67108864))`. Out-of-range values are **clamped, not rejected**.
6. Unknown query keys are ignored.

Response headers:

```http
HTTP/1.1 200 OK
Content-Type: application/octet-stream
Content-Length: N
Cache-Control: no-store
X-Mapfi-Protocol: 1
```

- Body MUST be exactly `N` bytes from the deterministic generator in §4.3.1.
- `Content-Encoding` MUST be absent. No gzip/br, no chunked transfer.
- Server MUST NOT log `N` together with any client identity (no IP/SSID logging).

#### 4.3.1 Deterministic payload generator

xorshift64\* (Marsaglia), little-endian emission, fixed seed. Both sides can reproduce the stream byte-for-byte; the app does not need to verify it in v1, but golden tests do.

```
state: u64 = 0x9E3779B97F4A7C15
MUL:   u64 = 0x2545F4914F6CDD1D

while output.len() < N:
    state ^= state >> 12
    state ^= state << 25          // wrapped to 64 bits
    state ^= state >> 27
    x = (state * MUL) mod 2^64
    append x as 8 bytes, little-endian
truncate output to exactly N bytes
```

The state continues across blocks; it is reset to the seed for every request (not per connection). All shifts and the multiply wrap at 64 bits.

### 4.4 `POST /v1/upload` — reserved

Not implemented in v1. A future version may advertise `upload`. The app MUST ignore an advertised `upload` capability; the server MUST NOT advertise it in v1.

---

## 5. Error model and app reaction table

All non-2xx responses use this envelope and `Content-Type: application/json; charset=utf-8`:

```json
{
  "error": {
    "code": "bad_request",
    "message": "bytes must match ^[0-9]{1,10}$",
    "protocol": 1
  }
}
```

`message` MUST be a short, human-readable ASCII string. It MUST NOT contain file paths, stack traces, IPs, or client data.

| HTTP | `code` | When |
|---|---|---|
| 400 | `bad_request` | Invalid `bytes`, duplicate `bytes`, malformed request |
| 404 | `not_found` | Unknown path |
| 405 | `method_not_allowed` | Wrong method on a known path (include `Allow: GET`) |
| 413 | `payload_too_large` | Reserved; v1 clamps instead of rejecting |
| 426 | `unsupported_version` | Client protocol version unsupported |
| 500 | `internal` | Unexpected server error |
| 503 | `busy` | More than 4 concurrent downloads |

App reaction (normative, applies per sample):

| Condition | Sample `status` | Retry | Survey continues? |
|---|---|---|---|
| Connect timeout / no route | `unavailable` | 1 retry after 250 ms ± 100 ms jitter | yes |
| Request limit (5 s) reached with no complete response, or no download body data | `unavailable` | no | yes |
| Connection dropped by the server | `unavailable` | 1 retry after 250 ms ± 100 ms jitter | yes |
| `503 busy` | `unavailable` | 1 retry after 250 ms ± 100 ms jitter | yes |
| `500 internal` | `server_error` | 1 retry after 250 ms ± 100 ms jitter | yes |
| `400`, `404`, `405` | `server_error` | no | yes, but surface diagnostic once |
| `426`, `protocol`/`server_id` mismatch | `server_error` | no | **no** — stop survey, prompt update / reselect server |
| Tracking lost (`ARCamera` limited/unavailable) | no sample created | n/a | paused, auto-resume |
| Link changed during probe | `ok` with `link_stable = false` | no | yes |

Retries never create extra samples and never restart the RTT sequence: a retry repeats the failed request only. A download retry re-fetches the whole payload with the same `N`. The retry gets a fresh window; bytes of the first try are discarded.

---

## 6. Measurement semantics

### 6.1 RTT

- Use a monotonic clock in the app (e.g. `DispatchTime.now().uptimeNanoseconds` / `ContinuousClock`). Never wall clock.
- The app sends exactly **3 sequential** `GET /v1/ping` requests on the established keep-alive connection. No warm-up discard: connection establishment happens during `hello`.
- `rtt_i = (t_end_i - t_start_i) * 1000` milliseconds, where `t_start` is immediately before writing the request and `t_end` is after the complete response body is read.
- `rtt_ms = (rtt_1 + rtt_2 + rtt_3) / 3`, stored as a `Double`.
- A failed ping retries once per §5; if it still fails, `rtt_ms` is null and the sample status follows the error table.
- The server's `server_time_ms` is never used in the calculation.

### 6.2 Throughput and warm-up

The measured number is **TCP goodput** — what a real app experiences — not raw link capacity. The warm-up removes the slow-start/cwnd-restart bias that otherwise dominates short bursts.

1. **Warm-up:** on the same keep-alive connection, issue one discarded `GET /v1/download?bytes=W`, where `W = clamp(hello.limits.warmup_bytes ?? 1048576, 262144, 4194304)`. Read and discard the whole body. This opens cwnd before the measured burst. By default `W = 1 MiB`.
   - If the warm-up is not complete 1 s after its request, stop it, open a new connection with a new `hello`, do not repeat the pings or the warm-up, and measure with `warmup_ok = false`. If it fails otherwise, retry it once (a rejected request is not retried), then measure with `warmup_ok = false`.
2. **Measured burst:** `GET /v1/download?bytes=N`. Start the timer when the **first body byte** is delivered to the app; stop when the **last body byte** is delivered. Request and header latency are excluded by definition. Stop at the latest 2 s after the first body byte and close the connection.
3. `transfer_seconds = t_last - t_first`. If `transfer_seconds <= 0`, treat as `unavailable`.
4. `down_mbps = N * 8 / (transfer_seconds * 1_000_000)` for `streams = 1`. If stopped by the 2 s window, `down_mbps = received_bytes * 8 / 2_000_000`, status `ok`, also when the transfer stalled with the connection open.
5. If no body byte arrives within the 5 s request limit: no value, `status = unavailable`. If the connection drops, discard the bytes and retry once.
6. `N` is the clamped value from `hello.limits` §4.3 step 5, not the raw configured value. It is a maximum; the window may end the transfer earlier.
7. Values are rounded to 3 decimals only when written to CSV; full precision is kept in memory and in the heatmap.

**Optional parallel streams (`streams = K`, 1–4, default 1):** an app-side mode, not a wire change. Open `K` connections; on each, run its own warm-up and a measured request with `bytes = floor(N / K)` (remainder added to the first). Measure from the first byte received on any connection to the last byte received on the slowest connection, and sum all received bytes: `down_mbps = total_bytes * 8 / (t_last_of_slowest - t_first_of_any) / 1_000_000`. Record `streams` in the sample. The server's global cap of 4 concurrent downloads (§3) is sufficient; no server change is needed. `K > 1` measures aggregate path capacity rather than single-stream user experience — use only for diagnostics, not for the default heatmap.

**Socket options:** the app SHOULD use Network.framework (`NWConnection` with `NWProtocolTCP.Options.noDelay = true`) so Nagle's algorithm does not add up-to-40 ms stalls. `URLSession` may be used as a fallback but must be documented as lower fidelity.

### 6.3 Link attribution

- Capture `NetworkLink` immediately before and after the probe sequence. iOS returns it only to an app with the Access Wi-Fi Information entitlement and precise when-in-use location permission. The app waits at most 1 s for a read; without an answer it counts as nil. A later answer to the read before the probe still counts while the measurement has not finished.
- If both returned and name different access points, or different names while an access point is missing, store the post-probe link and set `link_stable = false`; exclude from per-link heatmaps by default, keep in *All links* and CSV.
- Otherwise take name and BSSID from whichever capture has them, the later one first. If neither returned one, use `unknown`; never invent a BSSID.
- No RSSI is read or stored anywhere (N-1).
- The app also reads the link outside probes, to recognise a calibrated network. Such a read is never written to a sample.

### 6.4 Calibration and "ideal" speed (normative)

iOS exposes neither WiFi link speed nor RSSI through public APIs, so the "ideal" speed MUST be **measured**, not derived from PHY rates. `hello.nic_mbps` is an informational ceiling only.

- **Calibration procedure:** with the user standing within ~2 m of the AP, the app runs 5 consecutive probes on the target link, discards the first, and takes the **median** of the remaining four `down_mbps` values as `baseline_mbps`. If the coefficient of variation of those four exceeds 20%, warn and ask the user to repeat. Calibration probes use the §6.2 time limits, the 2 s window included; their `N` is the larger of the configured payload and 32 MiB (33554432 bytes), clamped to `hello.limits`. `warmup_ok = false` does not discard a calibration probe. Calibration and recording never run at the same time. The run is discarded when the `link_key` changes or some of its link reads are nil and others are not.
- **Storage:** baseline is stored on-device per network: under `ssid:<name>` when the link has a name, else under its `link_key`. One baseline serves every access point of that name; the `unknown` baseline serves only samples without a link that were measured without precise location permission. With that permission a sample without a link has no baseline, and a calibration that reads no link stores none. It is stored with `calibrated_at_ms`. It is re-used across sessions until recalibrated. It is exported in `samples.csv` and `session.json`.
- **Quality ratio:** `quality_ratio = down_mbps / baseline_mbps` with the baseline of the sample's network, rounded to 3 decimals. If no baseline exists for that link, or if `down_mbps` is null, `quality_ratio` is null — the app MUST NOT substitute `nic_mbps` or a guessed value.
- **UI:** the heatmap metric selector offers `down_mbps` (absolute), `quality_ratio` (normalized, default when calibrated), and `rtt_ms`. Cells whose network has no baseline are shown in absolute mode with a "not calibrated" badge.
- **Sanity check only:** if `down_mbps > 1.2 * nic_mbps`, the app MAY show a "measurement anomaly" hint; it MUST NOT clamp the value.

Rationale: a near-AP baseline captures the router's uplink and the phone's actual radio, which a NIC-speed calculation cannot. It also keeps the proof of "ideal" on-device.

---

## 7. Versioning and compatibility

- `protocol = 1` is carried in TXT `v`, `hello.protocol`, and the `X-Mapfi-Protocol` header. All three MUST agree.
- App sends the header on every request; server echoes it on every response, including errors.
- A server with `hello.protocol > 1` MAY still answer v1 requests; the app shows "update recommended" and continues only if all required v1 fields are present.
- A server with `hello.protocol < 1` is incompatible: abort.
- Adding optional fields, TXT keys or capabilities is a 1.x change; removing/renaming a field, changing a type, or making a previously optional field required requires protocol 2.
- Both repos MUST keep this document's version and their implementation in sync; M0 is the freeze point.

---

## 8. Sequence diagrams and state machines

### 8.1 Happy path

```mermaid
sequenceDiagram
    participant U as User
    participant A as iOS app
    participant M as mDNS (LAN)
    participant S as Rust server
    U->>A: open app
    A->>M: browse _mapfi-probe._tcp.local.
    S->>M: announce PTR/SRV/TXT/A/AAAA (2x, 1s apart)
    M-->>A: service + TXT (v,id,proto,name)
    A->>S: resolve SRV -> endpoint
    A->>S: GET /v1/hello
    S-->>A: 200 HelloResponse
    A->>A: check protocol, server_id, capabilities
    opt calibration (once per network)
        U->>A: stand near AP, Calibrate
        A->>S: 5x [warm-up + ping x3 + download]
        A->>A: baseline_mbps = median of last 4
    end
    loop every 0.5 m while walking, one probe at a time
        A->>A: capture link before
        A->>S: GET /v1/ping (x3, keep-alive)
        S-->>A: 200 PingResponse x3
        A->>S: GET /v1/download?bytes=W (warm-up, discarded)
        S-->>A: 200 octet-stream, Content-Length W
        A->>S: GET /v1/download?bytes=N (measured)
        S-->>A: 200 octet-stream, Content-Length N
        A->>A: capture link after, compute rtt/down/quality_ratio
        A->>A: add sample, refine heatmap incrementally
        A->>U: colored point + "Refining…" (< 5 s)
    end
    U->>A: Stop / export
```

### 8.2 Failure and roaming path

```mermaid
sequenceDiagram
    participant A as iOS app
    participant S as Rust server
    A->>S: download (link = bssid:AA)
    Note over A: link switches to bssid:BB mid-probe
    A->>A: link after != link before
    A->>A: store post-probe link, link_stable=false
    A->>S: next ping -> timeout (5s)
    S--xA: no response
    A->>A: close the connection, no retry
    A->>A: sample status=unavailable, position kept
    A->>A: emit LinkSwitchEvent(AA -> BB)
```

### 8.3 Server lifecycle

```
Start → ConfigLoaded → Probing(mDNS name) → Announcing → Serving
Serving -- interface/IP change --> Announcing
Serving -- mDNS bind failure --> Degraded(HTTP only)
Degraded -- retry succeeds --> Announcing
Serving|Degraded -- SIGINT/SIGTERM/Ctrl+C --> Goodbye → Draining(2s) → Stopped
```

### 8.4 App connection states

```
Idle → Discovering → Resolving → Connected(hello ok) → Probing
Probing -- transport error --> Reconnecting (1 retry)
Probing -- version/id mismatch --> FatalUpdate (survey stops)
Reconnecting -- ok --> Connected (re-run hello)
Reconnecting -- fail --> Unavailable (manual entry offered)
Unavailable -- user selects server --> Resolving
```

---

## 9. JSON Schemas (draft 2020-12)

`additionalProperties: true` everywhere for forward compatibility; unknown fields MUST be ignored.

**HelloResponse**

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$id": "https://mapfi.local/schemas/v1/hello.json",
  "type": "object",
  "title": "MapFi HelloResponse v1",
  "required": ["protocol", "server_id", "capabilities", "limits", "server_time_ms"],
  "properties": {
    "protocol": { "const": 1 },
    "server_id": { "type": "string", "pattern": "^[0-9a-f]{32}$" },
    "name": { "type": "string", "minLength": 1, "maxLength": 63 },
    "capabilities": {
      "type": "array",
      "items": { "type": "string", "minLength": 1 },
      "uniqueItems": true
    },
    "limits": { "$ref": "#/$defs/limits" },
    "nic_mbps": { "type": "integer", "minimum": 0, "maximum": 100000 },
    "server_time_ms": { "type": "integer", "minimum": 0 }
  },
  "$defs": {
    "limits": {
      "type": "object",
      "required": ["min_bytes", "max_bytes", "default_bytes"],
      "properties": {
        "min_bytes": { "const": 1024 },
        "max_bytes": { "const": 67108864 },
        "default_bytes": { "const": 8388608 },
        "warmup_bytes": { "type": "integer", "minimum": 262144, "maximum": 4194304 }
      },
      "additionalProperties": true
    }
  },
  "additionalProperties": true
}
```

**PingResponse**

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$id": "https://mapfi.local/schemas/v1/ping.json",
  "type": "object",
  "title": "MapFi PingResponse v1",
  "required": ["ok", "server_time_ms"],
  "properties": {
    "ok": { "const": true },
    "server_time_ms": { "type": "integer", "minimum": 0 }
  },
  "additionalProperties": true
}
```

**ErrorResponse**

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$id": "https://mapfi.local/schemas/v1/error.json",
  "type": "object",
  "title": "MapFi ErrorResponse v1",
  "required": ["error"],
  "properties": {
    "error": {
      "type": "object",
      "required": ["code", "message", "protocol"],
      "properties": {
        "code": { "type": "string", "enum": ["bad_request", "not_found", "method_not_allowed", "payload_too_large", "unsupported_version", "internal", "busy"] },
        "message": { "type": "string", "minLength": 1, "maxLength": 256 },
        "protocol": { "type": "integer", "minimum": 1 }
      },
      "additionalProperties": true
    }
  },
  "additionalProperties": true
}
```

TXT record as a typed structure (for documentation/testing):

```json
{
  "type": "object",
  "required": ["v", "id", "proto"],
  "properties": {
    "v": { "const": 1 },
    "id": { "type": "string", "pattern": "^[0-9a-f]{32}$" },
    "proto": { "const": "http/1.1" },
    "name": { "type": "string", "minLength": 1, "maxLength": 63 }
  },
  "additionalProperties": true
}
```

---

## 10. Server portability requirements

The Rust server MUST build and run on **any OS target supported by stable Rust with `std`, TCP and UDP multicast**. No OS-specific daemon, service, or API is required for the default path.

| ID | Rule |
|---|---|
| P-1 | The mDNS responder MUST be implemented in-process in Rust (e.g. `mdns-sd` / `libmdns`-style pure-Rust code using `socket2` for multicast). It MUST NOT shell out to `avahi-publish`, `dns-sd`, `netsh`, `scutil`, or any other OS utility |
| P-2 | Native Bonjour/Avahi integration, if added, MUST be an optional adapter selected by feature flag; the pure-Rust responder remains the default and the fallback on every OS |
| P-3 | Network interface enumeration MUST use a cross-platform crate (e.g. `if-addrs`), never `/proc/net/*`, `ioctl` hand-rolling, or Windows-specific APIs in shared code |
| P-4 | HTTP stack MUST be portable (`tokio` + `hyper`/`axum`, or equivalent std-compatible async runtime). No platform-specific socket options outside a small isolated module |
| P-5 | Config/state path MUST use a cross-platform directories crate (e.g. `dirs::config_dir()`); no hardcoded `/etc`, `~/.config`, `%APPDATA%`, or `/Library` paths |
| P-6 | Hostname for the instance name MUST come from a cross-platform crate or config override; config override always wins |
| P-7 | Stable `server_id` UUID persists in the config directory; generated on first run. No registry, plist, or systemd-specific storage |
| P-8 | Clean shutdown (SIGINT/SIGTERM where available, Ctrl+C on Windows via `ctrlc` crate) MUST send mDNS goodbye packets and close the listener |
| P-9 | If binding UDP 5353 is impossible (sandbox, restricted container, port in use), the server MUST still start HTTP and log a clear diagnostic; discovery degrades to manual entry. It MUST NOT crash |
| P-10 | Windows first-run: docs MUST tell the user to allow the binary through the firewall for UDP 5353 and the advertised TCP port; no privilege escalation or admin-only install step |
| P-11 | No dependency on a specific libc beyond what the chosen crates already require; builds for musl targets MUST work |
| P-12 | Feature detection at runtime, not compile-time OS checks, where behavior depends on multicast availability |

Verification matrix:

| Tier | Targets | Requirement |
|---|---|---|
| 1 (CI) | Linux x86_64 (glibc + musl), Linux aarch64, macOS x86_64 + aarch64, Windows x86_64 | build + unit tests + mDNS/HTTP smoke test |
| 2 (best effort) | FreeBSD, NetBSD, OpenBSD, other tier-2 `std` targets | build + unit tests |
| Not applicable | `wasm32-*`, `no_std`, embedded, iOS/tvOS as server host | out of scope |

Tier-2 targets without multicast MUST still satisfy P-9.

The binary MUST expose `mapfi-server selftest`: start an ephemeral listener, call its own three endpoints, verify status codes, headers, byte counts and payload hash, check TXT construction without needing a socket, and print a JSON report. It is the OS-independent conformance check.

---

## 11. Configuration and persistence

Config file path: `$MAPFI_CONFIG` if set, otherwise `dirs::config_dir()/mapfi/config.toml`. Created on first run with mode 0600 where the OS supports it.

```toml
# mapfi/config.toml — all keys optional
port = 8787                                   # 0 = OS-assigned ephemeral
server_id = "4f3a9c8e1d214a3bb1f0d2e6c7a59b01" # generated + persisted if absent
name = "Study NUC"                             # default: sanitized hostname
nic_mbps = 1000                                # wired NIC speed, informational; 0 = unknown
```

Precedence (highest first): CLI flags → environment (`MAPFI_PORT`, `MAPFI_NAME`, `MAPFI_SERVER_ID`, `MAPFI_NIC_MBPS`, `MAPFI_CONFIG`) → config file → defaults. `nic_mbps = 0` omits the field from `hello`.

- `server_id` is generated once and never changed automatically. Deleting the config creates a new identity; the app then sees a new server (no silent merge).
- `name` changes affect TXT immediately at the next announcement; `server_id` does not.
- Config MUST NOT contain client data, credentials, or measurement results.

---

## 12. Swift-side interface (illustrative)

```swift
import Foundation
import Network

// MARK: - Wire types
struct HelloResponse: Decodable, Sendable {
    let protocolVersion: Int
    let serverId: String
    let name: String?
    let capabilities: [String]
    let limits: Limits
    let nicMbps: Int?              // informational ceiling only
    let serverTimeMs: Int64
    enum CodingKeys: String, CodingKey {
        case protocolVersion = "protocol", serverId = "server_id", name,
             capabilities, limits, nicMbps = "nic_mbps", serverTimeMs = "server_time_ms"
    }
}
struct Limits: Decodable, Sendable {
    let minBytes: Int; let maxBytes: Int; let defaultBytes: Int
    let warmupBytes: Int?          // absent -> 1 MiB default
    enum CodingKeys: String, CodingKey {
        case minBytes = "min_bytes", maxBytes = "max_bytes", defaultBytes = "default_bytes"
        case warmupBytes = "warmup_bytes"
    }
}
struct PingResponse: Decodable, Sendable {
    let ok: Bool; let serverTimeMs: Int64
    enum CodingKeys: String, CodingKey { case ok, serverTimeMs = "server_time_ms" }
}
struct ErrorResponse: Decodable, Sendable { let error: ErrorBody }
struct ErrorBody: Decodable, Sendable {
    let code: String; let message: String; let protocolVersion: Int
    enum CodingKeys: String, CodingKey { case code, message, protocolVersion = "protocol" }
}

// MARK: - Discovery / probe protocols
struct DiscoveredServer: Hashable, Sendable {
    let id: String; let name: String?; let instanceName: String
    let endpoint: String; let protocolVersion: Int
}
struct ServerEndpoint: Sendable { let host: String; let port: UInt16 }
struct DownloadResult: Sendable { let bytes: Int; let transferSeconds: Double; let mbps: Double }

protocol ServerDiscovering: Sendable {
    func discover(timeout: TimeInterval) async -> [DiscoveredServer]
    func resolve(_ server: DiscoveredServer) async throws -> ServerEndpoint
}
protocol ProbeClientProtocol: Sendable {
    func hello(_ endpoint: ServerEndpoint) async throws -> HelloResponse
    func ping(_ endpoint: ServerEndpoint) async throws -> PingResponse
    func download(_ endpoint: ServerEndpoint, bytes: Int) async throws -> DownloadResult
}
enum ProbeError: Error, Sendable {
    case transport           // connect/read/deadline -> status unavailable
    case server(code: String, message: String) // 4xx/5xx -> server_error
    case versionMismatch(found: Int)           // fatal for survey
    case identityMismatch(expected: String, found: String)
    case cancelled
}

// MARK: - App-internal (never on the wire)
struct NetworkLink: Hashable, Sendable {
    let key: String          // "bssid:aa:bb:…" | "ssid:Name" | "unknown"
    let ssid: String?
    let bssid: String?       // canonical lowercase colon-separated
    var label: String?       // user-assigned
}
protocol NetworkLinkProviding: Sendable { func currentLink() -> NetworkLink? }
```

Suggested split: `Discovery` actor owns `NWBrowser`; `ProbeClient` actor owns one persistent connection and the monotonic-clock timing. Both are replaceable in tests via the protocols above.

---

## 13. Rust-side interface (illustrative)

```rust
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;
pub const SERVICE_TYPE: &str = "_mapfi-probe._tcp.local.";
pub const DEFAULT_PORT: u16 = 8787;
pub const MIN_BYTES: usize = 1_024;
pub const MAX_BYTES: usize = 64 * 1024 * 1024;
pub const DEFAULT_BYTES: usize = 8 * 1024 * 1024;
pub const PAYLOAD_SEED: u64 = 0x9E37_79B9_7F4A_7C15;
pub const PAYLOAD_MUL: u64 = 0x2545_F491_4F6C_DD1D;

#[derive(Debug, Serialize)]
pub struct HelloResponse {
    pub protocol: u32,
    pub server_id: String,
    pub name: Option<String>,
    pub capabilities: Vec<&'static str>, // ["ping", "download"], sorted, v1
    pub limits: Limits,
    pub nic_mbps: Option<u32>, // Some when configured, None/0 => field omitted
    pub server_time_ms: i64,
}
#[derive(Debug, Serialize)]
pub struct Limits {
    pub min_bytes: usize,
    pub max_bytes: usize,
    pub default_bytes: usize,
    pub warmup_bytes: usize, // 1 MiB default, clamped [256 KiB, 4 MiB]
}
#[derive(Debug, Serialize)]
pub struct PingResponse { pub ok: bool, pub server_time_ms: i64 }
#[derive(Debug, Deserialize)]
pub struct DownloadQuery { pub bytes: Option<usize> }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    BadRequest, NotFound, MethodNotAllowed, PayloadTooLarge,
    UnsupportedVersion, Internal, Busy,
}
impl ErrorCode {
    pub fn as_str(&self) -> &'static str { /* map to §5 codes */ }
    pub fn http_status(&self) -> u16 { /* map to §5 statuses */ }
}
#[derive(Debug, Serialize)]
pub struct ApiErrorBody {
    pub code: &'static str,
    pub message: String,
    pub protocol: u32,
}
#[derive(Debug, Serialize)]
pub struct ErrorResponse { pub error: ApiErrorBody }

/// HTTP handlers depend on this trait only: protocol logic is testable
/// without sockets and the transport can be swapped without changing it.
pub trait ProbeService: Send + Sync {
    fn hello(&self) -> HelloResponse;
    fn ping(&self) -> PingResponse;
    fn download(&self, bytes: Option<usize>) -> Result<Vec<u8>, (ErrorCode, String)>;
}

/// In-process responder; no OS daemon. Native adapters, if any, are
/// feature-flagged (P-2).
pub trait MdnsResponder: Send {
    fn announce(&mut self, instance: &str, txt: &[(String, String)], port: u16)
        -> std::io::Result<()>;
    fn shutdown(&mut self); // goodbye on every announced interface (P-8)
}

/// Deterministic stream from §4.3.1; must match the golden vectors in §15.
pub fn payload(n: usize) -> Vec<u8> { /* xorshift64* little-endian */ }
```

Suggested module boundaries: `config`, `protocol` (types + payload + error mapping), `service` (`ProbeService` impl), `http` (axum/hyper handlers), `discovery` (`MdnsResponder` impl), `cli` (`serve`, `selftest`). Suggested crates: `tokio`, `axum` or `hyper`, `serde`/`serde_json`, `mdns-sd` or `libmdns` + `socket2`, `if-addrs`, `dirs`, `uuid`, `clap`, `tracing`, `ctrlc`. Equivalent portable choices are acceptable if §10 holds.

Mapping rules the HTTP layer MUST implement: `Ok(v)` → 200 with headers from §4; `Err(code, message)` → §5 envelope with `X-Mapfi-Protocol: 1` and `Content-Type: application/json; charset=utf-8`.

---

## 14. Export schema

`samples.csv` — UTF-8 without BOM, LF line endings, RFC 4180 quoting, header once, rows ordered by `t_ms` ascending, missing numeric fields empty (never `0`):

```csv
sample_id,t_ms,floor_id,x_m,y_m,z_m,alt_m,link_key,ssid,bssid,link_stable,warmup_ok,streams,down_mbps,rtt_ms,baseline_mbps,quality_ratio,status
1,1733445600123,0,-2.31,0.00,1.44,1.44,bssid:a4:5e:60:11:22:33,Home,a4:5e:60:11:22:33,true,true,1,84.2,12.4,96.5,0.873,ok
2,1733445602450,0,-1.82,0.00,1.51,1.51,unknown,,,false,false,1,,,,,unavailable
```

| Column | Type / rule |
|---|---|
| `sample_id` | uint64, monotonic within session |
| `t_ms` | int64 Unix epoch ms at sample time |
| `floor_id`, `x_m`, `y_m`, `z_m`, `alt_m` | app-internal; meters, 2 decimals |
| `link_key` | `bssid:<canonical>` / `ssid:<name>` / `unknown` |
| `ssid`, `bssid` | strings; empty when unavailable; BSSID lowercase colon-separated |
| `link_stable` | `true` / `false` |
| `warmup_ok` | `true` / `false` — whether the discarded warm-up burst succeeded; `false` also when it was stopped at 1 s |
| `streams` | integer 1–4 used for this measurement |
| `down_mbps`, `rtt_ms` | decimal, 3 decimals, or empty |
| `baseline_mbps` | median calibrated reference for this sample's network (§6.4), 3 decimals, or empty |
| `quality_ratio` | `down_mbps / baseline_mbps`, 3 decimals, or empty when uncalibrated |
| `status` | `ok` / `unavailable` / `server_error` |

Optional `heatmap.json` (v1.1): `{ floor_id, link_key, metric, cell_size_m, radius_m, exponent, revision, generated_at_ms, cells: [{ i, j, value, count, state }] }`, `state ∈ {unknown, measured, wall}`.

---

## 15. Golden vectors and conformance tests

### 15.1 Payload generator (§4.3.1)

Seed `0x9E3779B97F4A7C15`, multiplier `0x2545F4914F6CDD1D`, little-endian output:

| N | First 16 bytes (hex) | SHA-256 of full body |
|---|---|---|
| 16 | `7a48219ae2b3830d679dfef1794cc454` | `adb3b5aefd00c0cf514656dfc4a42f0e59b245b7e9f59af6c237d0e1b76e7617` |
| 1024 | `7a48219ae2b3830d679dfef1794cc454780e7a0042f345a87947798a870b6e7d` (first 32) | `2c4419c3928dfa611bb704708ec327c7f940e147cd6326e76a76663b8db28e07` |
| 8388608 | same first 32 bytes | `52e635b324646a8e70a328efa85a66e9ba26bfb32022615e28748983c94cef67` |

### 15.2 Example canonical responses

Examples below and the `Content-Length: 258` in §4.1 refer to **canonical compact JSON** (no optional whitespace, field order as declared in the Rust struct). The pretty-printed block in §4.1 is for readability only; any server MAY emit different whitespace as long as `Content-Length` matches its actual bytes. Golden tests compare parsed JSON and, where stated, exact bytes.

`hello` (fixed values for tests only):

```json
{"protocol":1,"server_id":"4f3a9c8e1d214a3bb1f0d2e6c7a59b01","name":"Study NUC","capabilities":["download","ping"],"limits":{"min_bytes":1024,"max_bytes":67108864,"default_bytes":8388608,"warmup_bytes":1048576},"nic_mbps":1000,"server_time_ms":1733445600123}
```

Note capabilities are sorted lexicographically: `["download","ping"]`.

`error`:

```json
{"error":{"code":"bad_request","message":"bytes must match ^[0-9]{1,10}$","protocol":1}}
```

TXT strings, in order: `v=1`, `id=4f3a9c8e1d214a3bb1f0d2e6c7a59b01`, `proto=http/1.1`, `name=Study NUC`.

### 15.3 Contract test matrix (implement in both repos)

| ID | Case | Expected |
|---|---|---|
| T-01 | `hello` with header | 200, schema-valid, echoes header, `server_id` == TXT `id` |
| T-02 | `hello` without header (dev build) | 200 treated as v1; prod build 426 |
| T-03 | `ping` x3 | 200 each, `ok: true`, `server_time_ms` non-decreasing |
| T-04 | `download` no param | 200, `Content-Length: 8388608`, hash matches §15.1 |
| T-05 | `download?bytes=16` | 200, exact 16 bytes, hash matches |
| T-06 | `download?bytes=1` | 200, clamped to 1024 |
| T-07 | `download?bytes=99999999999` | 400 (regex/overflow), not clamped |
| T-08 | `download?bytes=9999999999` | value above max but 10 digits → clamped to 67108864 |
| T-09 | `download?bytes=1024&bytes=2048` | 400 `bad_request` |
| T-10 | `download?bytes=-1`, `bytes=abc`, `bytes=1e6` | 400 `bad_request` |
| T-11 | `GET /v1/nope` | 404 `not_found` |
| T-12 | `POST /v1/ping` | 405 + `Allow: GET` |
| T-13 | 5 concurrent downloads | 4 succeed, 5th `503 busy` |
| T-14 | kill server after announcement | goodbye TTL=0 observed; app removes it |
| T-15 | UDP 5353 unavailable at startup | server stays up; `selftest` reports degraded; HTTP still works |
| T-16 | fresh start on Tier-1 OS | app discovers within 3 s with correct TXT/SRV |
| T-17 | change payload config on app | no server change; app clamps to `hello.limits`; `N` is a maximum |
| T-18 | trace/replay: same samples twice | identical CSV rows except `t_ms` / `sample_id` |
| T-19 | `hello` advertises `limits.warmup_bytes = 1048576` and `nic_mbps = 1000` | matches golden §15.2; schema-valid |
| T-20 | 1 MiB warm-up then 8 MiB measured on same connection | measured throughput ≥ single-request throughput (cwnd opened); `warmup_ok = true` |
| T-21 | warm-up still running 1 s after its request, measured succeeds on a new connection | sample recorded with `warmup_ok = false`, status `ok` |
| T-22 | 5 calibration probes | `baseline_mbps` = median of last 4; CoV > 20% triggers warning |
| T-23 | sample on uncalibrated link, or without a link under precise location permission | `baseline_mbps`, `quality_ratio` empty; UI shows "not calibrated" |
| T-24 | 4 parallel streams | server accepts 4 concurrent downloads; `streams = 4` in CSV; aggregate >= single-stream |

### 15.4 M1 exit checklist

- [ ] `cargo test` and `mapfi-server selftest` green on Linux/macOS/Windows; selftest JSON all-ok
- [ ] No OS utility invoked for discovery (P-1); builds with Avahi/Bonjour absent
- [ ] Golden payload hashes match on every Tier-1 OS (endianness/overflow check)
- [ ] TXT order/values and SRV/A/AAAA records match §2
- [ ] `hello`, `ping`, `download` match §4 byte-for-byte on status/headers/JSON
- [ ] `X-Mapfi-Protocol: 1` sent by app, echoed on every response including errors
- [ ] All T-01…T-18 cases pass
- [ ] `swift test` green on macOS for grid/heatmap/sampler core
- [ ] `SPEC.md` M1 spikes S-1 (BSSID visibility) and S-2 (3 s discovery) recorded with evidence
- [ ] CSV header matches §14 exactly

---

## 16. Non-goals and deferred items

- No TLS/authentication in v1 (LAN-only, plug-and-play priority).
- No upload endpoint in v1 (reserved; uplink metric deferred).
- No server-side persistence of client data, analytics, or logging of measurements.
- No `iperf3` protocol on the phone in v1.
- No band inference from SSID/BSSID; no RSSI (N-1, N-5).
- No computed "ideal" from PHY rates: iOS exposes no link speed, and server NIC speed (`nic_mbps`) is informational only. Ideal is a measured per-network baseline (§6.4).
- No UDP capacity probe in v1. It remains a documented future option if users need link ceiling rather than application goodput; adding it would be a protocol 2 change.
- No cross-floor alignment; each floor has its own local frame (N-6).
- No temporal delta maps in v1; `session.json` in v1.1 is the hook.
- No template/text over HTTP other than the error envelope; no HTML UI on the server.

Deferred to protocol 2 (would require bumping `protocol`): streaming upload, authenticated pairing, TLS, multi-client aggregation, binary/efficient serialization of probe results.
