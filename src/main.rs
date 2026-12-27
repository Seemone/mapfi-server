//! `mapfi-server` process entry point.
//!
//! One binary serves the v1 HTTP protocol core (`serve`) and prints the
//! conformance report (`selftest`); the work lives in the modules.

mod cli;
mod config;
mod discovery;
mod http;
mod protocol;
mod service;

fn main() -> std::process::ExitCode {
    // Returning, unlike `process::exit`, runs the exit handlers on Windows too;
    // the coverage data of a test run is written by one of them.
    std::process::ExitCode::from(cli::run())
}
