#!/usr/bin/env bash
# ENV-004: The trunk has no Rust source tree, Cargo manifest, or prior server implementation.
# One quick command against $PA_BASE_TREE; no sleep or polling. Exit 0 = claim holds.
# A prior server implementation is any tracked non-design, non-tooling source
# file (not only Rust) or any tracked executable.
set -u
cd "$PA_BASE_TREE"
excludes='^design/|^\.worktrees/|^\.opencode/'
src=$(git ls-files | grep -Ev "$excludes" | grep -E '\.(rs|py|go|js|ts|tsx|c|cc|cpp|h|hpp|java|rb|php|swift|kt|ex|exs)$|(^|/)Cargo\.toml$' | head -5)
execs=$(git ls-files -s | awk '$1=="100755"{print $4}' | grep -Ev "$excludes" | head -5)
found="$src"
[ -n "$execs" ] && found="$found$([ -n "$found" ] && echo ', ')$(echo "$execs" | paste -sd ', ' -)"
if [ -n "$found" ]; then
  echo "UNEXPECTED prior implementation: $found"
  exit 1
fi
echo "greenfield confirmed: no server source, executable or Cargo manifest in the trunk"
