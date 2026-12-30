//! Configurable deletion safety guard that pauses runs before mass deletions.

use serde::{Deserialize, Serialize};

/// Default maximum deletion percentage (20%) allowed in a single sync run.
pub const DEFAULT_MAX_DELETE_PCT: u8 = 20;

/// Default minimum baseline file count required before the percentage guard activates.
pub const DEFAULT_MIN_FILES: usize = 5;

/// Detailed report produced when [`DeletionGuard`] pauses a sync run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeletionGuardTriggered {
    /// Number of baseline files tracked before this run.
    pub baseline_file_count: usize,
    /// Number of planned local deletions.
    pub planned_local_deletes: usize,
    /// Number of planned remote deletions.
    pub planned_remote_deletes: usize,
    /// Configured maximum deletion ratio (0–100).
    pub max_delete_pct: u8,
    /// Minimum baseline count threshold used.
    pub min_files: usize,
    /// Highest deletion percentage observed across local/remote sides.
    pub observed_delete_pct: f64,
    /// Side that tripped the guard (`"local"`, `"remote"`, or `"both"`).
    pub side: String,
    /// Clear, consumer-friendly explanation.
    pub message: String,
}

/// Safety guard that pauses deletions when a single run attempts to remove too
/// large a fraction of a tracked root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletionGuard {
    /// Maximum allowed percentage of baseline files deleted in one run (0–100).
    pub max_delete_pct: u8,
    /// Minimum number of baseline files required before enforcing the ratio check.
    pub min_files: usize,
}

impl Default for DeletionGuard {
    fn default() -> Self {
        Self {
            max_delete_pct: DEFAULT_MAX_DELETE_PCT,
            min_files: DEFAULT_MIN_FILES,
        }
    }
}

impl DeletionGuard {
    /// Creates a new [`DeletionGuard`] clamping `max_delete_pct` to `0..=100`.
    #[must_use]
    pub fn new(max_delete_pct: u8, min_files: usize) -> Self {
        Self {
            max_delete_pct: max_delete_pct.min(100),
            min_files,
        }
    }

    /// Evaluates planned local and remote deletions against the baseline count.
    ///
    /// Returns `Some(DeletionGuardTriggered)` when deletions exceed the threshold
    /// and must pause for explicit confirmation.
    #[must_use]
    pub fn check(
        &self,
        baseline_file_count: usize,
        planned_local_deletes: usize,
        planned_remote_deletes: usize,
    ) -> Option<DeletionGuardTriggered> {
        if baseline_file_count < self.min_files {
            return None;
        }
        if planned_local_deletes == 0 && planned_remote_deletes == 0 {
            return None;
        }

        let local_exceeded = self.exceeds(baseline_file_count, planned_local_deletes);
        let remote_exceeded = self.exceeds(baseline_file_count, planned_remote_deletes);

        if !local_exceeded && !remote_exceeded {
            return None;
        }

        let max_deletes = planned_local_deletes.max(planned_remote_deletes);
        #[allow(clippy::cast_precision_loss)]
        let observed_delete_pct = (max_deletes as f64 * 100.0) / (baseline_file_count as f64);

        let side = match (local_exceeded, remote_exceeded) {
            (true, true) => "both",
            (true, false) => "local",
            (false, true) => "remote",
            (false, false) => "none",
        }
        .to_owned();

        let message = format!(
            "Paused before deleting {max_deletes} of {baseline_file_count} tracked files \
             ({observed_delete_pct:.1}% on {side}), exceeding the {}% deletion safety limit. \
             Review the plan or explicitly override to continue.",
            self.max_delete_pct
        );

        Some(DeletionGuardTriggered {
            baseline_file_count,
            planned_local_deletes,
            planned_remote_deletes,
            max_delete_pct: self.max_delete_pct,
            min_files: self.min_files,
            observed_delete_pct,
            side,
            message,
        })
    }

    fn exceeds(self, baseline_file_count: usize, deletes: usize) -> bool {
        if deletes == 0 {
            return false;
        }
        let lhs = u128::from(deletes as u64) * 100u128;
        let rhs = u128::from(baseline_file_count as u64) * u128::from(self.max_delete_pct);
        lhs > rhs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_respects_min_files_and_percentage_limit() {
        let guard = DeletionGuard::default();
        assert!(guard.check(4, 4, 0).is_none());
        assert!(guard.check(10, 2, 0).is_none()); // exactly 20% allowed
        let tripped = guard.check(10, 0, 3).expect("30% should trip");
        assert_eq!(tripped.side, "remote");
        assert_eq!(tripped.planned_remote_deletes, 3);
        assert!(tripped.message.contains("30.0%"));
    }

    #[test]
    fn guard_zero_percent_blocks_any_delete_above_threshold() {
        let guard = DeletionGuard::new(0, 5);
        assert!(guard.check(5, 1, 0).is_some());
        assert!(guard.check(5, 0, 0).is_none());
    }
}
