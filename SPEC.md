# MapFi — WiFi Coverage Mapper — Specification v0.2

**Status:** draft for approval
**Date:** 2026-12-05
**Source:** translated and augmented from `../apsalar/wifi-coverage-app-spec.md` (v0.1, Italian)
**Client:** Swift / SwiftUI, iOS 17+, iPhone 15 Pro (LiDAR) — `app/`
**Server:** Rust, single self-contained binary, wired to the LAN, runs on any OS supported by stable Rust — `server/`
**Contract:** [`INTERFACE.md`](INTERFACE.md) (normative, shared by both repos; §8 is the portability contract)
**Scope:** map the *effective* WiFi coverage of a home by walking through it, with no floor plan import and no GPS. All data stays on-device; the only network touched is the measurement server on the LAN.

> **v0.2 changes vs v0.1:** full English translation; server implementation changed from Python stdlib to Rust; Bonjour/mDNS zero-config discovery with an **in-process, OS-independent** mDNS responder; per-sample SSID/BSSID capture (multi-band, mesh); floor management made explicit; continuous/incremental refinement of the heatmap while walking; the app⇄server contract is now frozen in a separate normative document; open decisions §12 resolved where possible.
> **v0.2.1 (contract v1.1.0):** throughput remains TCP goodput, but each measurement is preceded by a discarded warm-up burst to remove slow-start bias; a per-network calibration baseline defines "ideal" speed and yields a normalized `quality_ratio`. iOS exposes no WiFi link speed, so the baseline is measured, not derived from PHY rates.

---

## 1. Goals and non-goals

### Goals
- **G-1** The user opens the app, presses *Start*, walks around the house, presses *Stop*, and gets a map.
- **G-2** No floor plan, no manual drawing, no GPS: the map comes from ARKit + LiDAR.
- **G-3** The map represents **real quality** (TCP goodput, RTT), not "signal bars". Quality can also be shown normalized as `measured / calibrated ideal` for the connected link.
- **G-4** All data stays **on-device**; the only network touched is the LAN measurement server.
- **G-5** Export as PNG (map) and CSV (raw data) for later analysis.
- **G-6 (new)** Zero-config: the Rust server is discovered automatically via Bonjour; no IP typing in the normal path. Manual host/port remains as a fallback.
- **G-7 (new)** Multi-network/mesh awareness: every sample records the SSID and BSSID the phone was actually associated with, so 2.4/5/6 GHz radios and mesh nodes can be told apart.
- **G-8 (new)** Floors are first-class: samples are grouped by floor, each floor has its own local map and its own coordinate frame.
- **G-9 (new)** Continuous refinement: the heatmap is recomputed incrementally as new samples arrive; walking the same area again increases confidence instead of overwriting data.
- **G-10 (new)** Calibration: a short near-AP measurement per network establishes the "ideal" reference; no PHY-rate or RSSI guessing (unavailable on iOS).

### Explicit non-goals
- **N-1** Reading RSSI of surrounding networks. On iOS there is no public API for this: `NEHotspotNetwork.fetchCurrent()` returns SSID/BSSID but **not** `signalStrength`; `NEHotspotHelper` (and from 2026 `NEHotspotManager` / `NEHotspotEvaluationProvider`) exposes `signalStrength` but requires the Hotspot Helper entitlement, which Apple does not grant to a generic app. `CoreWLAN` is macOS-only. **v0.2 addition:** we only use the SSID/BSSID that `fetchCurrent()` does return; if it returns `nil`, the link is recorded as `unknown` — we never fabricate a value.
- **N-2** Android, or iPhones without LiDAR, in v1 (possible degraded mode in v2, §12).
- **N-3** Filling unvisited areas with estimates: unvisited cells remain explicitly *unmeasured*.
- **N-4** App Store publication in v1: personal prototype / TestFlight first.
- **N-5 (new)** No inference of WiFi band from SSID/BSSID. Band names ("5G", "6G") in an SSID are unreliable, and BSSID does not encode a band. The app records what it observes and lets the user rename/label links; it does not guess.
- **N-6 (new)** No cross-floor alignment in v1. Going up/down stairs typically resets ARKit tracking; each floor keeps its own local (x, y) frame. Comparing floors spatially is a v2 topic.
- **N-7 (new)** No server-side storage, analytics, authentication, or Internet access. The Rust process is a dumb byte-and-timestamp source.
- **N-8 (new)** No OS-specific server runtime dependencies. The binary MUST NOT require Avahi, Bonjour service, `dns-sd`, `netsh`, a systemd unit, a Windows service install, or any privileged/admin step. Discovery must work out of the box on every Rust-supported OS that provides UDP multicast (see [`INTERFACE.md`](INTERFACE.md) §8).

---

## 2. User journey

1. **Setup (once)** — Start the Rust server on any wired device. It announces itself over Bonjour. The app shows a *Discovered servers* list; the user taps one. Manual IP + port entry remains available if mDNS is blocked. A *Connect* test shows live RTT and throughput.
2. **Start** — The app frames the room; after 1–2 s of tracking initialization it shows *Ready*.
3. **Walk** — The user walks slowly (~0.5 m/s) holding the phone at chest height. Trace and walls appear live, each sample is colored. **Each new sample immediately refines the heatmap**; revisiting an area increases the sample count behind that cell (§5).
4. **Link switches** — If the phone roams from one BSSID to another (2.4 GHz → 5 GHz, mesh node handoff, or a different SSID), the app shows a discreet *"Switched network: …"* toast and starts a new link group. Samples are tagged with the link active at sampling time; the previous link's map is preserved, not mixed in.
5. **Floors** — The barometer detects a change of floor (§FR-15) and asks the user to confirm; a new local AR session and a new empty map are opened for that floor. Manual *Floor + / Floor −* buttons are always available. The floor selector lists all floors measured in the session. A floor measured before is recognised first and keeps its map.
6. **Close loop (optional in v1)** — Return to the start point and press *Close loop* to correct drift.
7. **Result** — Top-down view with heatmap, list of weak spots, per-floor and per-link filters, PNG/CSV export. The survey is saved while it is measured and is on the map again when the app opens; Start continues it once the phone recognises the place.

**Demo** — *Try the demo* on the setup screen plays an invented walk through an invented two-floor home. It needs no server, calibration or LiDAR.

**Declared usage constraints shown to the user:** adequate light and textured walls are needed; glass and pure white surfaces degrade the mesh; each throughput measurement needs 1–3 s of dwell time; keep Wi‑Fi enabled and Local Network and precise location permission granted so SSID/BSSID can be recorded.

---

## 3. Functional requirements

| ID | Requirement | Acceptance criterion |
|---|---|---|
| FR-1 | AR session with mesh reconstruction | On iPhone 15 Pro use `sceneReconstruction = .meshWithClassification`; degrade to `.mesh`, then to vertical planes. |
| FR-2 | Metric tracking | `ARFrame.camera.transform` translation recorded in meters, no GPS. |
| FR-3 | Wall extraction | `.wall` mesh faces (or vertical `ARPlaneAnchor` in fallback) rasterized into the 2D grid with 12 cm thickness. Maps show only clear walls, as straight lines along the floor's two main wall directions. |
| FR-4 | Distance-based sampling | At most one sample per **0.5 m** of movement, not per time interval; a step taken while a probe runs creates no sample, and the next probe starts from the latest position; standing still generates no new samples. |
| FR-5 | Active probe | At each sample measure downstream throughput and RTT to the wired server; a discarded warm-up burst precedes each download; one probe at a time; the download stops at the payload size or 2 s after its first data and its speed comes from the bytes received; no data within 5 s is stored as missing data. Wire details in [`INTERFACE.md`](INTERFACE.md) §4, §6. |
| FR-6 | Heatmap | IDW interpolation (radius 1.5 m, exponent 2) over traversed cells only; user selects metric (down / RTT / `quality_ratio`). |
| FR-7 | Data honesty | Unvisited and wall cells get no color: they stay *unmeasured*. A spot where the app got no measurement from the server is marked *no connection*: a dark grey patch of 0.5 m radius with a white ✕, drawn over unvisited and wall cells too, although they get no speed color. Where another measurement within that distance worked, the speed colour stays and a small ✕ marks it. A server error gets no such mark. |
| FR-8 | Loop closure | Rigid transform (v1) or saved `ARWorldMap` relocalization (v2) when the user confirms they returned to the start. Loop closure does not use the camera data of FR-20. |
| FR-9 | Export | PNG of top-down view + CSV of samples (schema in §7). |
| FR-10 | Configuration | Server selection, maximum payload size, distance threshold, heatmap radius, floor threshold editable in Settings. |
| FR-11 | Bonjour discovery | App browses `_mapfi-probe._tcp.local.`; discovered servers appear within 3 s of the server starting; selection persisted by stable `server_id`. |
| FR-12 | Link capture | At every sample, capture `SSID` + `BSSID` via `NEHotspotNetwork.fetchCurrent()`. Store canonical `bssid:aa:bb:…`, `ssid:Name`, or `unknown`. Never store RSSI. Needs the Access Wi-Fi Information entitlement and precise location permission; without them the link is `unknown` and the survey screen says why. One of a measurement's two reads is enough. |
| FR-13 | Roaming / multi-band | A change of link key between consecutive samples creates a *link-switch event* (time + position) and a separate link group. Samples with a link change during the probe are flagged `link_stable = false` and excluded from per-link heatmaps by default. |
| FR-14 | Mesh grouping | Default view groups links by SSID and lists member BSSIDs; a toggle shows each BSSID separately. The *All links* view aggregates every sample of a floor. |
| FR-15 | Floors | `CMAltimeter` relative altitude; baseline established at session/floor start; a sustained ±2.5 m change creates/selects a floor with hysteresis, manual override always available. Each floor has its own grid, trace, walls, and ARKit frame. A floor selected again continues in its own frame after the phone recognises the place. |
| FR-16 | Incremental refinement | Each new sample updates only grid cells within the heatmap radius; per-cell aggregates (weighted sum, weight sum, contributing count) are maintained so old data is never discarded. Heatmap revision number and "refining…" indicator shown in UI. |
| FR-17 | Confidence | Cells show participating sample count (tooltip and VoiceOver). A revisited cell gains confidence; it does not get overwritten by the latest sample. |
| FR-18 | Rebuild on config change | Changing radius, exponent, metric, link filter, or floor replays the stored samples to recompute a reproducible grid. Export uses this replayed grid. |
| FR-19 | Calibration | For each network name (for a link without a name, each `link_key`), a 5-probe calibration near the AP yields `baseline_mbps` (median of the last 4). `quality_ratio = down_mbps / baseline_mbps`; null when uncalibrated — never substitute `nic_mbps` or a guess. Baseline is stored on-device and exported. A calibration download is at most the larger of the maximum payload size and 32 MiB, within the server's limit, and stops at the same 2 s as a sample's. Calibration and recording never run together. A sample without a network, measured while the app may read it, counts as uncalibrated. With precise location allowed, Start and Calibrate need a network name or access point. |
| FR-20 | Saved survey | The survey is saved automatically from its first measurement on, failed ones included, and continued after a restart, a phone call or an app switch once the phone recognises the place (`ARWorldMap`). Only *Clear survey* removes it. |
| FR-21 | Demo | *Try the demo* plays the same 30-second walk every time, with the app's own map, results and export. Start and Stop continue and pause it; Calibrate, Clear survey, Settings and the camera are not offered. Every real walk is saved, the demo never is: FR-20 does not apply to it, and saved survey, server, calibrations and settings stay as they were. |

---

## 4. Non-functional requirements

- **Accuracy:** walls within ~10–20 cm in good light; this is not a surveying tool.
- **Perceived latency:** a sample appears on the map within 5 s of its probe's start; incremental refinement of affected cells completes within 100 ms for typical home grids (≤ 800×800 cells).
- **Stability:** loss of tracking (`ARCamera.TrackingState.notAvailable` / `.limited`) suspends sampling, shows a warning, and resumes automatically. Samples taken during interrupted tracking are discarded. Once a survey has a measurement and while saving works, a crash loses at most the last few seconds of walls and path; every finished measurement is saved at once. After the camera was interrupted nothing is measured until the phone recognises the place.
- **Memory:** grid max 800×800 cells at 10 cm (~40 m per side); beyond that, warn and reduce resolution. Per-cell aggregate is 3 × `Float64` + count.
- **Privacy:** no camera frame, position, or WiFi datum ever leaves the device; only HTTP requests to the LAN server. The app has the Access Wi-Fi Information entitlement and asks for location permission only so iOS returns SSID and BSSID; it never reads a position. The server logs nothing containing client data. The saved survey stays in the app's private storage, is excluded from backups and holds no geographic location. Camera data for recognising the place is stored with the survey, is excluded from backups and is never sent or exported. The demo uses no camera, location or network, and asks for no permission.
- **Power:** AR + network in foreground only; no background activity.
- **Accessibility:** VoiceOver labels on controls; the heatmap uses five traffic-light colours, explained by a legend with their limits, and need not be readable without colour.
- **Offline behavior:** if no server is discovered and manual connection fails, surveys can still record position/link/floor with `status = unavailable` for quality fields; the UI must say so explicitly.
- **Server portability (normative, [`INTERFACE.md`](INTERFACE.md) §8):** builds and runs on any stable-Rust OS target with `std`, TCP, and UDP multicast — Linux (glibc/musl, x86_64/aarch64), macOS, Windows, BSDs. Pure-Rust in-process mDNS responder; no OS daemon, no shelling out to OS utilities, no hardcoded config paths, no admin install. If UDP 5353 cannot be bound (sandbox/restricted container), the server still runs in HTTP-only mode with manual discovery and a clear diagnostic. Native Avahi/Bonjour adapters, if ever added, are optional feature flags, never required.

---

## 5. Architecture

```
┌─────────────────────────── app/ — Swift / SwiftUI (iOS 17+) ───────────────────────────┐
│ UI: SetupView · SurveyView · HeatmapView · ResultView · Floor/Link selectors          │
└────────────────────────────────────┬────────────────────────────────────────────────────┘
                                     │
┌────────────────────────────────────▼────────────────────────────────────────────────────┐
│ ARSurveySession (ARKit, @MainActor)                                                    │
│  · ARSession + ARWorldTrackingConfiguration (meshWithClassification)                    │
│  · camera.transform → PathSampler → sample (every 0.5 m)                                │
│  · ARMeshAnchor / ARPlaneAnchor → WallExtractor                                        │
│  · CMAltimeter → FloorManager (per-floor session + local frame)                         │
└──────────┬───────────────────────┬───────────────────────┬───────────────────────────────┘
           │                       │                       │
┌──────────▼──────────┐ ┌──────────▼───────────┐ ┌─────────▼──────────────────────────┐
│ LinkObserver        │ │ ProbeClient          │ │ MapModel (per floor)               │
│ NEHotspotNetwork    │ │ Bonjour browser      │ │ OccupancyGrid + [SurveySample]     │
│ .fetchCurrent()     │ │ hello/ping/download  │ │ HeatmapEngine (incremental IDW)    │
│ → NetworkLink       │ │ (see INTERFACE.md)   │ │ Wall rasterization                 │
└──────────┬──────────┘ └──────────┬───────────┘ └─────────┬────────────────────────────┘
           │                       │ LAN (Bonjour + HTTP/1.1) │
           │              ┌────────▼───────────┐             │
           │              │ server/ — Rust     │             │
           │              │ in-process mDNS    │             │
           │              │ (pure Rust, any OS)│             │
           │              │ HTTP: /v1/hello    │             │
           │              │       /v1/ping     │             │
           │              │       /v1/download │             │
           │              │ stateless, no logs │             │
           │              └────────────────────┘             │
           └──────────────────────┬───────────────────────────┘
                          ┌───────▼────────────┐
                          │ ExportService      │
                          │ PNG + CSV (+       │
                          │ optional JSON)     │
                          └────────────────────┘
```

### Data model

| Type | Fields | Owner |
|---|---|---|
| `Point2D` | `x`, `y` (y = ARKit world Z) | app |
| `WallSegment` | `start: Point2D`, `end: Point2D` | app |
| `GridCell` | enum `.unknown = 0`, `.free = 1`, `.wall = 2` | app |
| `NetworkLink` | `key` (`bssid:…` / `ssid:…` / `unknown`), `ssid?`, `bssid?`, `label?` | app |
| `LinkSwitchEvent` | `t`, `floorId`, `position`, `from`, `to` | app |
| `Floor` | `id`, `altitudeBaselineM`, `localFrameId`, `grid`, `samples` | app |
| `ProbeResult` | `downMbps?`, `rttMs?`, `warmupOk`, `streams`, `status` (`.ok` / `.unavailable` / `.serverError`) | app; derived from wire types |
| `LinkBaseline` | `linkKey`, `baselineMbps`, `calibratedAtMs` | app; measured near AP, not derived from PHY rate |
| `SurveySample` | `id`, `t`, `floorId`, `position`, `altitudeM`, `link`, `linkStable`, `result` | app |
| `CellAggregate` | `weightedSum`, `weightSum`, `count`, `revision` | app |
| Wire types | `HelloResponse`, `PingResponse`, `ErrorResponse` | **shared — see [`INTERFACE.md`](INTERFACE.md)** |

### Heatmap math (normative for the app)

For a cell `c`, link view `L`, floor `F`, metric `v`:

```
S = { s ∈ samples(F, L) | dist(c, s.pos) ≤ R }        R = 1.5 m (configurable)
w(s) = 1 / max(dist(c, s.pos), ε)^p                   p = 2, ε = 0.05 m
value(c) = Σ w(s)·v(s) / Σ w(s)                       (undefined if S = ∅)
count(c) = |S|
```

- Cells with `count = 0` are `.unknown` (no color); wall cells are never colored.
- On a new sample, only cells within `R` are updated by adding `w`, `w·v`, and `1` to their aggregates. Full replay from raw samples happens on config/filter change and before export.
- Since the floor diagram is on the XZ plane, `dist` is 2D within the floor's local frame.
- Downstream: red = low; RTT: red = high (five flat colours at 20, 40, 60 and 80% of the network's baseline, or at equal fifths of a fixed scale without one).

### Key technical choices

- **ARKit:** `meshWithClassification` on iPhone 15 Pro, vertical/horizontal planes as fallback; `.wall` faces projected to XZ; walked corridor and `.floor` faces marked `.free`.
- **Grid:** 10 cm cells; 12 cm wall raster thickness; 0.25 m radius free-disc around each sample.
- **Probe:** Network.framework `NWConnection` with `NWProtocolTCP.Options.noDelay = true` against the Rust LAN server (`URLSession` is a lower-fidelity fallback). Each sample: 3 pings → discarded warm-up download (`W = 1 MiB`) → measured download (at most `N = 8 MiB` by default, at most 2 s); optional 1–4 parallel streams for diagnostics. No iperf3 on the phone (no stable native binding v1); the wired box that used to run `wifi_antenna_test.py --iperf-server` is now the Rust box.
- **Discovery:** `NWBrowser` with `bonjourWithTXTRecord(type: "_mapfi-probe._tcp", domain: "local.")`; TXT carries `v`, `id`, `name`, `proto`. Requires `NSLocalNetworkUsageDescription` and `NSBonjourServices = ["_mapfi-probe._tcp"]`; ATS local networking exception for cleartext LAN HTTP.
- **Server:** Rust single self-contained binary, portable async HTTP (`tokio` + `axum`/`hyper` or equivalent), **in-process pure-Rust mDNS responder** using `socket2`/`if-addrs` — no Avahi, no Bonjour service, no OS utility calls, no admin step. Config and stable `server_id` in `dirs::config_dir()`. Advertises the actual bound port in SRV. Degrades to HTTP-only + manual discovery if multicast is unavailable. No persistence of client data, no logging of measurements, no external network calls. Full rules and verification matrix in [`INTERFACE.md`](INTERFACE.md) §8.
- **Loop closure v1:** store start pose; on user confirmation apply a translational/rotational correction to the whole trace of that floor. Not full SLAM.

---

## 6. Server behavior summary

Normative details (TXT keys, JSON shapes, headers, error codes, timing) are in [`INTERFACE.md`](INTERFACE.md). Summary:

| Endpoint | Method | Response | Use |
|---|---|---|---|
| `/v1/hello` | GET | `200 application/json` | version/capability handshake, byte limits, `warmup_bytes`, informational `nic_mbps` |
| `/v1/ping` | GET | `200 application/json` | RTT (3 probes, arithmetic mean) |
| `/v1/download?bytes=N` | GET | `200 application/octet-stream`, `Content-Length: N`, `Cache-Control: no-store` | throughput = bytes received / transfer time |

- `N` defaults to 8 MB, clamped to 1 KB–64 MB; payload is deterministic pseudo-random and incompressible.
- No `/upload` in v1, no logging, no persistence. An optional `upload` capability is reserved in the contract for a future uplink metric.
- Version negotiation via `X-Mapfi-Protocol: 1` header, TXT `v=1`, and the `protocol` field of `hello`.
- Throughput is TCP goodput. The app discards a warm-up burst before measuring to avoid slow-start bias; `nic_mbps` is a sanity ceiling only, never a baseline. "Ideal" is the per-network measured baseline (§FR-19, [`INTERFACE.md`](INTERFACE.md) §6.4). UDP capacity probing is explicitly out of v1.

---

## 7. Export schema

**`samples.csv`** — one immutable row per sample (RFC 4180 quoting; header is part of the contract):

```csv
sample_id,t_ms,floor_id,x_m,y_m,z_m,alt_m,link_key,ssid,bssid,link_stable,warmup_ok,streams,down_mbps,rtt_ms,baseline_mbps,quality_ratio,status
1,1733445600123,0,-2.31,0.00,1.44,1.44,bssid:a4:5e:60:11:22:33,Home,a4:5e:60:11:22:33,true,true,1,84.2,12.4,96.5,0.873,ok
```

- `t_ms`: Unix epoch ms at sample time. `x_m,y_m,z_m`: local ARKit position of that floor. `alt_m`: raw barometer relative altitude.
- `link_key`: `bssid:<canonical>` / `ssid:<name>` / `unknown`. `ssid`, `bssid` empty when unavailable.
- `status`: `ok` | `unavailable` | `server_error`. Missing numeric fields are empty, never zero.
- `link_stable`: false when the observed link changed during the probe.
- `warmup_ok`: false when the discarded warm-up burst failed or was stopped at 1 s.
- `streams`: 1–4 (1 = normal mode).
- `baseline_mbps` / `quality_ratio`: per-network calibrated reference and normalized quality; empty when uncalibrated.

**`heatmap.png`** — top-down view of the selected floor/link/metric, turned and framed as on the result screen, with wall lines, a five-colour legend band without numbers and *unmeasured* hatch. No-connection marks are drawn as on the result screen. The demo's picture has a strip below the legend band that reads "Demo", and the demo's files are named `mapfi-demo-…`.

**`session.json` (optional in v1, recommended for v1.1)** — walls, samples, settings, link-switch events, floor baselines and export provenance. This is the hook for the temporal "before/after router move" comparison in §12. The automatically saved survey is a private file of the app, not an export format.

---

## 8. Screens

1. **Setup** — discovered server list (name, id suffix, RTT) + manual host/port; *Connect* test; link status (SSID/BSSID or *unknown*); *Calibrate this network* button (near-AP baseline). *Try the demo* is below the server list.
2. **Survey (live)** — map, with the AR view above it on demand, sample counter, floor selector, badge with network name and BSSID, tracking status, *Stop*; transient "Switched network" and "Refining…" indicators. The map is unmirrored, straightened once a wall direction is clear, and turned 90° by a button. Failed measurements show as no-connection marks, explained in the legend. After Stop a button hides the path and its dots, and shows them again. After Stop, *Clear survey* deletes the survey once the user confirms. While the phone looks for the place the screen says "Look around to continue". A damaged file and a failed save are reported here. In the demo a "Demo" label and *End demo* replace *Calibrate* and Settings; the label is on the result screen too.
3. **Result** — top-down map zoomed to the walked area, with walls and the same 90° button, metric selector (down / RTT / quality ratio), floor selector, link filter (All / by SSID / by BSSID), "5 worst spots" list, export buttons, "not calibrated" badge where applicable. No-connection marks show for every link filter and metric.
4. **Settings** — maximum payload bytes, distance threshold, heatmap radius/exponent, floor threshold, server selection, link labels.

---

## 9. Risks and mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| ARKit drift on long walks | Deformed map | Short walks, loop closure, `ARWorldMap` in v2 |
| White walls / glass | Poor mesh | Vertical-plane fallback, "low tracking quality" warning |
| Measuring while moving | Inaccurate throughput | Sample every 0.5 m, 1–3 s dwell, "stay still 2 s" hint |
| Unvisited zones | Misleading heatmap | `.unknown` cells uncolored, explicit legend |
| Server unreachable | No quality data | Connect test, 5 s timeout, position kept with `status = unavailable` |
| mDNS blocked / AP isolation / guest network | No discovery | Manual host/port fallback, clear diagnostic, remember last server by `id` |
| `NEHotspotNetwork.fetchCurrent()` returns nil | No link info | Record `unknown`; never fabricate SSID/BSSID; explain in UI |
| Link switches mid-probe | Sample attributed to wrong radio | Capture link before and after probe; flag `link_stable = false`; exclude from per-link views by default |
| Mesh with one SSID, many BSSIDs | Confusing duplicate maps | Group by SSID by default; BSSID drill-down; user labels |
| Barometer flapping on stairs | Floor thrash | ±2.5 m threshold + hysteresis + dwell; manual Floor ± override |
| AR tracking reset between floors | Cross-floor drift | Per-floor local frames, no cross-floor alignment in v1 (N-6) |
| Battery drain | Short sessions | Foreground only; screen dims after 10 min idle |

---

## 10. Milestones

| M | Content | Verifiable outcome |
|---|---|---|
| M0 | This spec + `INTERFACE.md` approved/frozen | Both repos start against one contract |
| M1 | **Two de-risking spikes first (see below).** Portable Rust server: in-process mDNS + `/v1/hello`, `/v1/ping`, `/v1/download`, TXT/SRV + error model + `selftest`; Swift pure core: `OccupancyGrid`, `HeatmapEngine`, `PathSampler`, models | `cargo test` + `mapfi-server selftest` green on Linux/macOS/Windows; mDNS absent → HTTP-only fallback works; `swift test` green on macOS; both spikes recorded as pass/fail with evidence |
| M2 | AR + LiDAR trace and walls; per-floor AR session and FloorManager | On device: recognizable walls in top-down view, floors separated |
| M3 | ProbeClient + Bonjour discovery + live UI | Colored samples appear while walking; server found without typing IP |
| M4 | LinkObserver, roaming/mesh grouping, calibration + quality_ratio, incremental refinement, confidence, CSV/PNG export | BSSID switch creates distinct group; baseline per network and quality_ratio exported; revisited cells show higher count; exports correct |
| M5 | Loop closure (rigid) + TestFlight + feedback | Installable on iPhone 15 Pro |
| M6 (optional) | Temporal comparison, `session.json`, v2 non-LiDAR degrade | Before/after delta maps |

### M1 de-risking spikes (do these first)

| Spike | Question | Pass criterion | If it fails |
|---|---|---|---|
| S-1 — Link visibility | Does `NEHotspotNetwork.fetchCurrent()` return SSID **and** BSSID on a real iPhone 15 Pro, on iOS 17+, with the Access Wi-Fi Information entitlement, precise location allowed and no Hotspot Helper entitlement? | Non-nil BSSID matching the connected AP, observed while associated to a dual-band SSID; behaviour when `nil` documented | Fall back to `ssid:<name>` link keys + `unknown`; mesh/BSSID drill-down becomes v2, and the CSV schema keeps empty BSSID fields (§7 already allows this) |
| S-2 — Plug-and-play discovery | Does `NWBrowser` see the Rust in-process mDNS responder within 3 s of a cold start on macOS, Linux and Windows? | Service appears with correct TXT (`v`, `id`, `proto`) and a routable SRV endpoint on each Tier-1 OS | Fix responder/multicast before any app UI work; if a platform cannot be fixed, document manual-entry-only for that platform and adjust M1 exit criteria explicitly |

Both spikes are time-boxed and must be recorded as pass/fail with evidence (device screenshot / browser log) before the rest of M1 proceeds.

---

## 11. Definition of Done (v1)

- A 5-minute walk produces a map with recognizable walls and ≥ 30 measured samples.
- Samples fall inside rooms, not through walls.
- CSV coordinates and measurements agree with the displayed heatmap.
- With the Rust server freshly started on a wired box, the iPhone discovers it via Bonjour without entering an IP.
- Walking across a 2.4/5 GHz band or mesh node switch produces a visible link-switch marker; each link group keeps its own map and samples.
- Rewalking an area increases the contributing-sample count of the affected cells; unvisited cells remain uncolored.
- Each network used in a survey has a calibration baseline; samples carry a quality_ratio where calibrated, and empty ratio/baseline where not. No value is derived from PHY rates or `nic_mbps`.
- A change of floor creates a separate map with its own local frame; samples are not mixed across floors.
- No request leaves the LAN (verifiable from logs / firewall).
- The same unmodified server binary starts, advertises via its own mDNS responder, and passes `mapfi-server selftest` on Linux, macOS and Windows with no OS service or daemon installed; on a multicast-restricted host it stays up in HTTP-only mode with a clear diagnostic.

---

## 12. Decisions

**Resolved in v0.2 (defaults taken — flag if you want any of these changed):**

1. **Loop closure:** rigid transform in v1; `ARWorldMap` relocalization deferred to v2.
2. **Primary metric:** TCP goodput and RTT are collected each sample; downstream is the default display, RTT and calibrated `quality_ratio` are toggles. No speed penalty for collecting both (same server round trip). A discarded warm-up burst removes slow-start bias; parallel streams are diagnostic-only.
3. **Server:** Rust binary replaces the Python stdlib server; it runs on the existing wired host. No iOS iperf3 client in v1.
4. **Export:** PNG + CSV in v1; `session.json` added in v1.1 to enable temporal deltas without breaking v1.
5. **Non-LiDAR devices:** not in v1; degrade path deferred to v2.
6. **Temporal comparison:** not in v1, but the sample schema and `session.json` are designed to support it.
7. **Transport / "ideal" speed (v0.2.1):** keep TCP goodput (real user experience) with a warm-up burst and `TCP_NODELAY`; ideal speed is a measured per-network baseline because iOS exposes neither WiFi link speed nor RSSI. `nic_mbps` from server config is an informational ceiling only. UDP capacity probing is deferred and would require protocol 2.

**Still open:**
- O-1: Should a link switch automatically start a new *survey segment* (separate CSV file), or stay one session with tagged samples? Current default: one session, tagged samples, separate heatmap views.
- O-2: Should per-link heatmaps be computed for links with very few samples (< 3)? Current default: compute but render low-confidence with a warning.
- O-3: Rename/label persistence for BSSIDs across sessions — local only, or exported in `session.json`? Current default: local + exported.
- O-4: When should a baseline be invalidated? Current default: only on explicit recalibration. Router repositioning, firmware updates, or `quality_ratio` drifting > 30% from stored baseline could prompt automatic re-calibration — not implemented in v1.
