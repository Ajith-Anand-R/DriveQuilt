//! Alpha Nexus CLI entry point.
//!
//! Phase 0 scaffolding only. No product commands or storage operations are
//! implemented yet; see `docs/PHASE_1_EXECUTION_PLAN.md`.

use clap::Parser;

/// Alpha Nexus command-line interface (Phase 0 scaffold).
#[derive(Debug, Parser)]
#[command(name = "alpha-nexus", version, about = "One App. All Your Storage.")]
struct Cli {}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let _cli = Cli::parse();
    tracing::info!(
        storage = nexus_storage::phase_status(),
        "alpha-nexus phase 0 scaffold ready; Phase 1 implementation not started"
    );
}
