#!/usr/bin/env bash
# ENV-008 (repo): the pin already carries the protocol-core and mDNS members as one
# `mapfi-server` package. One quick command; no sleep, no polling.
# Runs against $PA_BASE_TREE for a `kind: repo` premise. Exit 0 = the claim holds.
set -u
root="${PA_BASE_TREE:-.}"
fail() { echo "not at baseline: $1"; exit 1; }

[ -f "$root/Cargo.toml" ] || fail "no Cargo.toml"
grep -q '^name = "mapfi-server"' "$root/Cargo.toml" || fail "Cargo.toml is not the mapfi-server package"
[ -f "$root/src/cli.rs" ] || fail "no src/cli.rs"
grep -q 'fn build_selftest_report' "$root/src/cli.rs" || fail "src/cli.rs does not build the selftest report"
[ -f "$root/src/protocol.rs" ] || fail "no src/protocol.rs"
grep -q 'fn payload(' "$root/src/protocol.rs" || fail "src/protocol.rs has no payload generator"
[ -f "$root/src/discovery.rs" ] || fail "no src/discovery.rs"
grep -q 'fn degraded_status' "$root/src/discovery.rs" || fail "src/discovery.rs has no degraded mode"
[ -f "$root/tests/conformance.rs" ] || fail "no tests/conformance.rs"
[ -f "$root/tests/selftest_discovery.rs" ] || fail "no tests/selftest_discovery.rs"

echo "baseline carries the upstream members: mapfi-server package, selftest report, payload generator, responder with degraded mode"
