//! Structured error types for intelligent storage pooling, routing,
//! Protection Mode replication, and duplicate detection.

use drivequilt_core::{DriveQuiltError, RoutingRejection};
use drivequilt_metadata::MetadataError;
use thiserror::Error;

/// Errors returned by `drivequilt_pool` operations.
#[derive(Debug, Error)]
pub enum PoolError {
    /// No member account satisfied eligibility rules for the requested file.
    #[error("{}", format_no_eligible(pool_id, rejections))]
    NoEligibleDestination {
        /// Identifier of the pool that was evaluated.
        pool_id: String,
        /// Per-account rejection reasons collected during evaluation.
        rejections: Vec<RoutingRejection>,
    },

    /// Requested placement policy identifier is unrecognized.
    #[error("unknown placement policy '{policy}'")]
    UnknownPolicy {
        /// Offending policy name.
        policy: String,
    },

    /// Referenced pool does not exist in the metadata store.
    #[error("pool not found: '{pool_id}'")]
    PoolNotFound {
        /// Missing pool identifier.
        pool_id: String,
    },

    /// Invalid pool or protection policy configuration.
    #[error("invalid pool configuration: {reason}")]
    InvalidConfig {
        /// Explanation of the configuration error.
        reason: String,
    },

    /// Insufficient distinct failure domains when strict failure-domain separation is required.
    #[error(
        "pool '{pool_id}' requires {required} distinct failure domains, but only {available} are eligible"
    )]
    InsufficientFailureDomains {
        /// Pool identifier.
        pool_id: String,
        /// Minimum distinct failure domains requested.
        required: usize,
        /// Eligible distinct failure domains found.
        available: usize,
    },

    /// `SQLite` database error during pool or duplicate metadata queries.
    #[error("pool database error: {message}")]
    Database {
        /// Sanitized error message.
        message: String,
    },

    /// Underlying storage provider error.
    #[error(transparent)]
    Storage(#[from] DriveQuiltError),

    /// Underlying metadata database error.
    #[error(transparent)]
    Metadata(#[from] MetadataError),

    /// JSON serialization/deserialization error.
    #[error(transparent)]
    Serialization(#[from] serde_json::Error),

    /// Operation was cancelled via a cancellation token.
    #[error("pool operation cancelled")]
    Cancelled,

    /// Blocking background task failed to join.
    #[error("blocking pool task failed: {0}")]
    TaskJoin(String),
}

/// Convenience result alias for `drivequilt_pool`.
pub type PoolResult<T> = Result<T, PoolError>;

fn format_no_eligible(pool_id: &str, rejections: &[RoutingRejection]) -> String {
    if rejections.is_empty() {
        return format!("no eligible destination in pool '{pool_id}': pool has no members");
    }
    let details: Vec<String> = rejections
        .iter()
        .map(|r| format!("{}: {}", r.account, r.reason))
        .collect();
    format!(
        "no eligible destination in pool '{pool_id}': {}",
        details.join("; ")
    )
}
