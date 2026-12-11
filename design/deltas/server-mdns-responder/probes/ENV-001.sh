#!/usr/bin/env bash
# ENV-001: The trunk has no Rust source tree, Cargo manifest, or prior server implementation.
# One quick command against $PA_BASE_TREE; no sleep or polling. Exit 0 = claim holds.
set -u
cd "$PA_BASE_TREE"
found=$(rg --files -g '*.rs' -g 'Cargo.toml' . 2>/dev/null | grep -v '^./design/' | grep -v '/.worktrees/' | head -5)
if [ -n "$found" ]; then
  echo "UNEXPECTED prior implementation: $found"
  exit 1
fi
echo "greenfield confirmed: no Rust sources or Cargo manifest in the trunk"
