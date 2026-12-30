//! Core domain boundary for Alpha Nexus.
//!
//! Phase 0 scaffolding only. Domain models, virtual paths, provider capability
//! descriptors, and error contracts will be implemented in Phase 1.
//!
//! Architectural rule: `nexus_core` must remain independent of UI frameworks,
//! concrete storage SDKs, databases, and operating-system credential stores.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Top-level error categories shared across Alpha Nexus crates.
#[derive(Debug, Error)]
pub enum NexusError {
    /// Requested operation is not supported by the target storage provider.
    #[error("operation not supported by provider capability: {capability}")]
    UnsupportedCapability {
        /// Name of the missing capability.
        capability: &'static str,
    },

    /// Input path or identifier violated safety invariants.
    #[error("invalid virtual path: {reason}")]
    InvalidPath {
        /// Description of the validation failure.
        reason: String,
    },
}

/// Operating modes defined by the Alpha Nexus storage pooling architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageMode {
    /// Each connected account remains independently addressable in the unified namespace.
    Namespace,
    /// Destinations are chosen dynamically by policy, free capacity, and reliability.
    IntelligentPool,
    /// Redundant copies are maintained across independent storage providers.
    Protection,
}

#[cfg(test)]
mod tests {
    use super::StorageMode;

    #[test]
    fn storage_mode_variants_are_distinct() {
        assert_ne!(StorageMode::Namespace, StorageMode::IntelligentPool);
        assert_ne!(StorageMode::IntelligentPool, StorageMode::Protection);
        assert_ne!(StorageMode::Namespace, StorageMode::Protection);
    }
}
