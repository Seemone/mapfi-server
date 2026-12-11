//! `mapfi-server` process entry point.
//!
//! ROUND-00 installs the toolchain skeleton only: the crate compiles, links and
//! reports its own identity. The `serve` and `selftest` subcommands, the
//! versioned protocol core, the configuration loader and the conformance report
//! land in ROUND-01.

/// The crate name, baked in at build time.
const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

/// Returns the process identity line (`mapfi-server`).
fn identity() -> &'static str {
    CRATE_NAME
}

fn main() {
    // Placeholder entry point: ROUND-01 dispatches the `serve` and `selftest`
    // subcommands from here. It is kept live so the binary has a real body.
    let _ = identity();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_gates_entry_point_is_wired() {
        assert_eq!(identity(), "mapfi-server");
        main();
    }
}
