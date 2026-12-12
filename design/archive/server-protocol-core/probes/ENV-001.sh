#!/usr/bin/env bash
# ENV-001: The repository holds at most one Rust crate, `mapfi-server` (this delta's
# toolchain skeleton), and no Python or other prior server implementation.
# One quick command against $PA_BASE_TREE; no sleep or polling. Exit 0 = claim holds.
set -u
cd "$PA_BASE_TREE"
manifests=$(rg --files -g 'Cargo.toml' . 2>/dev/null | grep -vE '^\.?/?design/' || true)
count=$(printf '%s\n' "$manifests" | grep -c . || true)
if [ "$count" -gt 1 ] || { [ "$count" -eq 1 ] && ! printf '%s\n' "$manifests" | grep -qxE '(\./)?Cargo\.toml'; }; then
  echo "UNEXPECTED crate set: ${manifests:-<none>}"
  exit 1
fi
if [ "$count" -eq 1 ]; then
  name=$(sed -n 's/^name *= *"\([^"]*\)".*/\1/p' Cargo.toml | head -1)
  if [ "$name" != "mapfi-server" ]; then
    echo "UNEXPECTED crate name: ${name:-<none>} (expected mapfi-server)"
    exit 1
  fi
fi
prior=$(rg --files -g '*.py' . 2>/dev/null | grep -vE '^\.?/?design/' | head -5)
if [ -n "$prior" ]; then
  echo "UNEXPECTED prior implementation: $prior"
  exit 1
fi
echo "no prior server implementation: at most one crate, mapfi-server"
