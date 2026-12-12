# Windows first run

`mapfi-server.exe` has no installer and no Windows service: you run the binary
yourself. The only thing Windows asks you to decide on first start is whether
the app may receive traffic on the local network. That decision is a **user-level
firewall consent** — it needs no elevation, no administrator account and no
admin-only install step.

## What the firewall must allow

| Traffic | Port | Why |
|---|---|---|
| UDP | 5353 | Bonjour/mDNS discovery: the phone finds the server through this group. |
| TCP | 8787 | The HTTP probe endpoint. If 8787 is busy the server binds an OS-assigned port instead and advertises the actual port in its SRV record. |

The TCP port the server actually bound is what the phone must reach; the SRV
record carries it. `mapfi-server selftest` prints the advertised `limits` and
the bound port in its report.

## Allow it (user-level, no elevation)

1. Start `mapfi-server.exe serve`. On the first start Windows Defender Firewall
   shows **"Windows Defender Firewall has blocked some features of this app"**.
2. Tick **Private networks** (the home or office LAN the phone is on). Leave
   Public networks unticked.
3. Click **Allow access**.

If the prompt was dismissed earlier, open the same control at the user level:
Start → type **Allow an app through Windows Firewall** → open the settings page →
**Change settings** → **Allow another app…** → **Browse…** → select
`mapfi-server.exe` → **Add** → tick **Private** → **OK**. This page opens for the
signed-in user; no administrator password is requested and nothing runs elevated.

Start the server the same way on later runs; the allow is remembered per user and
per binary path, so moving the exe to a new path asks again.

## If the allow is declined

Declining leaves the server running but **unreachable from the phone**: the
firewall drops UDP 5353 so nothing is discovered, and it also drops the
advertised TCP port so no probe can connect. Because the TCP port is blocked too,
typing the address under manual entry does not work either — there is no
host/port that bypasses the block. Grant the allow (or switch the network profile
to Private and allow the app), then restart the server.

## UDP 5353 unavailable (a different, supported mode)

Some hosts — sandboxes, restricted containers, machines where another process
holds UDP 5353 — cannot bind the discovery port. The server then stays up and
serves HTTP, and `mapfi-server selftest` reports the `discovery` entry as passing
with a detail that starts with `degraded:`. In that **UDP 5353 unavailable** mode
you use manual entry with the server's `host:port`; HTTP works and every probe
succeeds. This mode is not the same as a declined firewall allow, where the TCP
port is blocked as well.

## How this path is verified

The Windows x86_64 job in `.github/workflows/ci.yml` (row `T-ci-win-smoke`) builds
the same source tree, drives loopback HTTP and runs the CLI `selftest`, then
asserts the report's `all_ok` verdict. The job creates no firewall rule and runs
with no elevation, so the certified path is exactly the user-level one described
above. First-run behaviour on a real desktop needs the firewall consent itself;
that evidence is recorded with the M1 spikes, not by CI.
