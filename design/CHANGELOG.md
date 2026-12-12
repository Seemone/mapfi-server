# Changelog

## Unreleased

- mapfi-server adds the v1 HTTP protocol core: hello, ping and a deterministic xorshift64* download with clamped sizing and a structured error envelope, plus file-based configuration with a stable persisted server identity and an OS-assigned ephemeral listener. A selftest command runs conformance checks and prints a JSON report, exiting non-zero on failure. Round 00 adopts the rust-developer toolchain skeleton.
