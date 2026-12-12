//! Shared helpers for the conformance test binaries.
//!
//! An integration test reaches this module with `mod common;`; the golden
//! submodule holds the fixture values transcribed from `./INTERFACE.md` §15 so
//! `tests/golden_vectors.rs` and `tests/contract_matrix.rs` assert one copy.

pub mod golden;
