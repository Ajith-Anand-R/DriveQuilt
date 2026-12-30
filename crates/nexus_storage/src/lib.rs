//! Storage abstraction boundary for Alpha Nexus.
//!
//! Phase 0 scaffolding only. Concrete provider adapters, capability probing,
//! and contract-tested `OpenDAL` wrappers will be implemented in Phase 1.

/// Returns the crate integration marker used during Phase 0 workspace verification.
#[must_use]
pub const fn phase_status() -> &'static str {
    "phase0-scaffold"
}

#[cfg(test)]
mod tests {
    use super::phase_status;

    #[test]
    fn opendal_memory_builder_links() {
        let builder = opendal::services::Memory::default();
        let op = opendal::Operator::new(builder);
        assert!(op.is_ok());
        assert_eq!(phase_status(), "phase0-scaffold");
    }
}
