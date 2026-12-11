#!/usr/bin/env bash
# ENV-001: the checkout at the pinned baseline has no Rust project or tests. One quick command; no sleep, no polling.
# Runs against $PA_BASE_TREE for a `kind: repo` premise. Exit 0 = the claim holds.
set -u
root="${PA_BASE_TREE:-.}"
for p in Cargo.toml src tests; do
  if [ -e "$root/$p" ]; then
    echo "unexpected at baseline: $p"
    exit 1
  fi
done
n=$(git -C "$root" ls-files '*.rs' 2>/dev/null | wc -l | tr -d ' ')
echo "baseline greenfield: no Cargo.toml, no src/, no tests/; tracked .rs files=$n"
[ "$n" -eq 0 ]
