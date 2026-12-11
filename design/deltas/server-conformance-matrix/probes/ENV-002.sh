#!/usr/bin/env bash
# ENV-002: this host has the rust-developer toolchain. One quick command; no sleep, no polling.
# Exit 0 = the claim holds; print the evidence relied on.
set -u
for t in cargo rustc cargo-clippy cargo-fmt cargo-llvm-cov; do
  command -v "$t" >/dev/null 2>&1 || { echo "missing: $t"; exit 1; }
done
if command -v timeout >/dev/null 2>&1; then
  :
elif command -v gtimeout >/dev/null 2>&1; then
  :
else
  echo "missing: timeout/gtimeout"
  exit 1
fi
rustc --version
cargo llvm-cov --version
echo "toolchain present: rust, clippy, rustfmt, llvm-cov, timeout"
