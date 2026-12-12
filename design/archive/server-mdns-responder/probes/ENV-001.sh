#!/usr/bin/env bash
# ENV-004: The trunk already holds the server-protocol-core Rust implementation
# (Cargo.toml naming mapfi-server, Cargo.lock, src/main.rs, src/cli.rs,
# src/config.rs, src/http.rs, src/protocol.rs, src/service.rs and
# tests/conformance.rs) that this delta extends.
# One quick command against $PA_BASE_TREE; no sleep or polling. Exit 0 = claim holds.
set -u
cd "$PA_BASE_TREE"
missing=''
for f in Cargo.toml Cargo.lock src/main.rs src/cli.rs src/config.rs src/http.rs src/protocol.rs src/service.rs tests/conformance.rs; do
  [ -f "$f" ] || missing="$missing $f"
done
if [ -n "$missing" ]; then
  echo "MISSING prior implementation:$missing"
  exit 1
fi
if ! grep -q '^name *= *"mapfi-server"' Cargo.toml; then
  echo "UNEXPECTED crate: Cargo.toml does not name mapfi-server"
  exit 1
fi
echo "prior implementation present: mapfi-server protocol core in the trunk"
