//! Pure-Rust port of Rclone Union placement policies (`MIT` algorithm concept;
//! zero Go dependency).
//!
//! Supported policies:
//! - [`PlacementPolicy::Mfs`] (default): Most Free Space
//! - [`PlacementPolicy::Epmfs`]: Existing Path, Most Free Space
//! - [`PlacementPolicy::Lfs`]: Least Free Space (that still fits)
//! - [`PlacementPolicy::Eplfs`]: Existing Path, Least Free Space
//! - [`PlacementPolicy::Epff`]: Existing Path, First Found
//! - [`PlacementPolicy::Ff`]: First Found
//! - [`PlacementPolicy::Epall`]: Existing Path, All
//! - [`PlacementPolicy::Rand`]: Random eligible candidate

use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

use rand::RngExt;
use serde::{Deserialize, Serialize};

use crate::error::{PoolError, PoolResult};

/// Placement policy governing how the storage router chooses destination accounts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlacementPolicy {
    /// Most Free Space across all eligible accounts (default).
    #[default]
    Mfs,
    /// Existing Path, Most Free Space (prefers accounts already containing parent path).
    Epmfs,
    /// Least Free Space across all eligible accounts that can still hold the file.
    Lfs,
    /// Existing Path, Least Free Space.
    Eplfs,
    /// Existing Path, First Found (preserves priority/configured order).
    Epff,
    /// First Found across all eligible accounts (preserves priority/configured order).
    Ff,
    /// Existing Path, All (targets every eligible account containing the parent path).
    Epall,
    /// Random selection among eligible accounts.
    Rand,
}

impl PlacementPolicy {
    /// Returns the canonical lowercase policy identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mfs => "mfs",
            Self::Epmfs => "epmfs",
            Self::Lfs => "lfs",
            Self::Eplfs => "eplfs",
            Self::Epff => "epff",
            Self::Ff => "ff",
            Self::Epall => "epall",
            Self::Rand => "rand",
        }
    }

    /// Returns a concise human-readable description suitable for explainable routing decisions.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Mfs => "most free space after safety reserve",
            Self::Epmfs => "existing parent path with most free space after safety reserve",
            Self::Lfs => "least free space after safety reserve that fits the file",
            Self::Eplfs => "existing parent path with least free space after safety reserve",
            Self::Epff => "first eligible account with existing parent path",
            Self::Ff => "first eligible account by priority and order",
            Self::Epall => "all eligible accounts containing existing parent path",
            Self::Rand => "randomly selected eligible account",
        }
    }

    /// Returns `true` if this policy prefers accounts that already contain the target parent path.
    #[must_use]
    pub const fn is_existing_path(self) -> bool {
        matches!(self, Self::Epmfs | Self::Eplfs | Self::Epff | Self::Epall)
    }

    /// Returns `true` if this policy natively targets multiple existing-path accounts (`epall`).
    #[must_use]
    pub const fn is_multi_target(self) -> bool {
        matches!(self, Self::Epall)
    }

    /// Lists all supported placement policies in canonical order.
    #[must_use]
    pub const fn all() -> [Self; 8] {
        [
            Self::Mfs,
            Self::Epmfs,
            Self::Lfs,
            Self::Eplfs,
            Self::Epff,
            Self::Ff,
            Self::Epall,
            Self::Rand,
        ]
    }

    /// Selects a single winning candidate index from `candidates` using the thread RNG
    /// for [`PlacementPolicy::Rand`].
    ///
    /// Returns `None` if `candidates` is empty.
    #[must_use]
    pub fn select_index(self, candidates: &[PolicyCandidate]) -> Option<usize> {
        let mut rng = rand::rng();
        self.select_index_with_rng(candidates, &mut rng)
    }

    /// Selects a single winning candidate index using the caller-provided RNG
    /// (allowing deterministic tests for [`PlacementPolicy::Rand`]).
    ///
    /// For existing-path policies (`epmfs`, `eplfs`, `epff`, `epall`), candidates with
    /// `has_existing_path == true` are considered first; if none exist, falls back cleanly
    /// to the full eligible candidate slice.
    #[must_use]
    pub fn select_index_with_rng<R: rand::Rng + ?Sized>(
        self,
        candidates: &[PolicyCandidate],
        rng: &mut R,
    ) -> Option<usize> {
        if candidates.is_empty() {
            return None;
        }

        let pool = self.narrow_pool_indices(candidates);
        if pool.is_empty() {
            return None;
        }

        match self {
            Self::Mfs | Self::Epmfs => pool
                .into_iter()
                .max_by(|&a, &b| cmp_most_free(&candidates[a], &candidates[b])),
            Self::Lfs | Self::Eplfs => pool
                .into_iter()
                .min_by(|&a, &b| cmp_least_free(&candidates[a], &candidates[b])),
            Self::Ff | Self::Epff | Self::Epall => pool
                .into_iter()
                .min_by(|&a, &b| cmp_priority_then_order(&candidates[a], &candidates[b])),
            Self::Rand => {
                let pick = rng.random_range(0..pool.len());
                pool.get(pick).copied()
            }
        }
    }

    /// Returns all winning candidate indices ordered by policy preference.
    ///
    /// For [`PlacementPolicy::Epall`], returns every candidate whose `has_existing_path` is
    /// `true` (falling back to all eligible candidates if none contain the path).
    /// For single-target policies, returns a one-element vector containing the chosen index.
    #[must_use]
    pub fn select_all_indices_with_rng<R: rand::Rng + ?Sized>(
        self,
        candidates: &[PolicyCandidate],
        rng: &mut R,
    ) -> Vec<usize> {
        if candidates.is_empty() {
            return Vec::new();
        }
        if self == Self::Epall {
            let mut pool = self.narrow_pool_indices(candidates);
            pool.sort_by(|&a, &b| cmp_priority_then_order(&candidates[a], &candidates[b]));
            return pool;
        }
        self.select_index_with_rng(candidates, rng)
            .into_iter()
            .collect()
    }

    fn narrow_pool_indices(self, candidates: &[PolicyCandidate]) -> Vec<usize> {
        if self.is_existing_path() {
            let existing: Vec<usize> = candidates
                .iter()
                .enumerate()
                .filter_map(|(idx, c)| c.has_existing_path.then_some(idx))
                .collect();
            if !existing.is_empty() {
                return existing;
            }
        }
        (0..candidates.len()).collect()
    }
}

impl fmt::Display for PlacementPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PlacementPolicy {
    type Err = PoolError;

    fn from_str(s: &str) -> PoolResult<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "mfs" => Ok(Self::Mfs),
            "epmfs" => Ok(Self::Epmfs),
            "lfs" => Ok(Self::Lfs),
            "eplfs" => Ok(Self::Eplfs),
            "epff" => Ok(Self::Epff),
            "ff" => Ok(Self::Ff),
            "epall" => Ok(Self::Epall),
            "rand" => Ok(Self::Rand),
            other => Err(PoolError::UnknownPolicy {
                policy: other.to_owned(),
            }),
        }
    }
}

/// Extracted ranking metrics for an eligible placement candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolicyCandidate {
    /// Free bytes remaining after subtracting the member's safety reserve (`None` if unknown or unlimited).
    pub effective_free_bytes: Option<u64>,
    /// `true` when the provider honestly reports [`drivequilt_core::QuotaStatus::Unlimited`].
    pub is_unlimited: bool,
    /// User-configured priority weight (higher wins ties).
    pub priority: i32,
    /// `true` when the destination parent directory already exists on this member.
    pub has_existing_path: bool,
    /// Stable insertion index inside the pool configuration.
    pub order_index: usize,
}

impl PolicyCandidate {
    const fn mfs_bucket(self) -> (u8, u64) {
        if self.is_unlimited {
            (2, u64::MAX)
        } else if let Some(free) = self.effective_free_bytes {
            (1, free)
        } else {
            // Honest unknown quota ranks below known free space.
            (0, 0)
        }
    }

    const fn lfs_bucket(self) -> (u8, u64) {
        if let Some(free) = self.effective_free_bytes {
            (0, free)
        } else if self.is_unlimited {
            (1, u64::MAX)
        } else {
            (2, u64::MAX)
        }
    }
}

/// Comparator for `max_by` (returns `Greater` when `a` is preferred over `b`).
fn cmp_most_free(a: &PolicyCandidate, b: &PolicyCandidate) -> Ordering {
    a.mfs_bucket()
        .cmp(&b.mfs_bucket())
        .then_with(|| a.priority.cmp(&b.priority))
        .then_with(|| b.order_index.cmp(&a.order_index))
}

/// Comparator for `min_by` (returns `Less` when `a` is preferred over `b`).
fn cmp_least_free(a: &PolicyCandidate, b: &PolicyCandidate) -> Ordering {
    a.lfs_bucket()
        .cmp(&b.lfs_bucket())
        .then_with(|| b.priority.cmp(&a.priority))
        .then_with(|| a.order_index.cmp(&b.order_index))
}

/// Comparator for `min_by` / `sort_by` (returns `Less` when `a` is preferred over `b`).
fn cmp_priority_then_order(a: &PolicyCandidate, b: &PolicyCandidate) -> Ordering {
    b.priority
        .cmp(&a.priority)
        .then_with(|| a.order_index.cmp(&b.order_index))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_parse_round_trip() {
        for p in PlacementPolicy::all() {
            let parsed: PlacementPolicy = p.as_str().parse().expect("valid policy");
            assert_eq!(parsed, p);
        }
        assert!(matches!(
            "bogus".parse::<PlacementPolicy>(),
            Err(PoolError::UnknownPolicy { .. })
        ));
    }
}
