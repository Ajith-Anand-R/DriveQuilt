//! Shared testing utilities for Alpha Nexus crates.
//!
//! Phase 0 scaffolding only. Provider contract suites, deterministic failure
//! injection, and synthetic dataset generators will be added in Phase 1+.

/// Creates an isolated temporary directory for integration tests.
pub fn temp_workspace() -> std::io::Result<tempfile::TempDir> {
    tempfile::Builder::new()
        .prefix("alpha-nexus-test-")
        .tempdir()
}

#[cfg(test)]
mod tests {
    use super::temp_workspace;

    #[test]
    fn creates_and_cleans_temp_workspace() {
        let dir = temp_workspace();
        assert!(dir.is_ok());
    }
}
