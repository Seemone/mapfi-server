#!/usr/bin/env bash
# ENV-002: The host has Rust 1.85+ with cargo, clippy, rustfmt, cargo-llvm-cov and executable LLVM coverage tools.
# One quick command; no sleep or polling. Exit 0 = claim holds.
set -u
for t in cargo rustc cargo-clippy cargo-fmt cargo-llvm-cov; do
  command -v "$t" >/dev/null 2>&1 || { echo "missing tool: $t"; exit 1; }
done
v=$(rustc --version | awk '{print $2}')
if [ "$(printf '1.85.0\n%s\n' "$v" | sort -V | head -1)" != 1.85.0 ]; then
  echo "rustc $v is below MSRV 1.85"
  exit 1
fi
cov=${LLVM_COV:-/opt/homebrew/opt/llvm/bin/llvm-cov}
prof=${LLVM_PROFDATA:-/opt/homebrew/opt/llvm/bin/llvm-profdata}
if [ ! -x "$cov" ] || [ ! -x "$prof" ]; then
  echo "LLVM coverage tools are not executable: $cov / $prof"
  exit 1
fi
cargo llvm-cov --version
echo "toolchain green: rustc $v; coverage at $cov and $prof"
