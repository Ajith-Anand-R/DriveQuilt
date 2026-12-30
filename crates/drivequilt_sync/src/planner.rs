//! Pure deterministic diff planner implementing the `DriveQuilt` conflict matrix.

use std::collections::{BTreeMap, BTreeSet};

use drivequilt_core::EntryKind;

use crate::models::{
    BaselineEntry, DeletePolicy, SnapshotEntry, SyncAction, SyncConflictKind, SyncMode,
    SyncPairConfig, SyncPlan, SyncSummary,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SideChange {
    Unchanged,
    Modified,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RenameMatch {
    from_path: String,
    to_path: String,
    entry: SnapshotEntry,
}

/// Computes a deterministic [`SyncPlan`] from local, remote, and baseline snapshots.
///
/// This function performs zero I/O and guarantees that conflicting edits
/// (`Modified/Modified`, `Modified/Deleted`, `Deleted/Modified`, `TypeMismatch`)
/// never silently overwrite either side.
#[must_use]
pub fn build_sync_plan(
    config: &SyncPairConfig,
    local: &BTreeMap<String, SnapshotEntry>,
    remote: &BTreeMap<String, SnapshotEntry>,
    baseline: &BTreeMap<String, BaselineEntry>,
) -> SyncPlan {
    let mut actions = Vec::new();
    let mut stale_baseline_paths = Vec::new();
    let mut consumed_paths = BTreeSet::new();

    // Detect clean 1-to-1 renames where checksum + size uniquely identify the moved file.
    let remote_renames = detect_remote_renames(config.mode, local, remote, baseline);
    for ren in remote_renames {
        consumed_paths.insert(ren.from_path.clone());
        consumed_paths.insert(ren.to_path.clone());
        actions.push(SyncAction::RenameRemote {
            from_path: ren.from_path,
            to_path: ren.to_path,
            entry: ren.entry,
        });
    }

    if config.mode == SyncMode::Bidirectional {
        let local_renames = detect_local_renames(local, remote, baseline, &consumed_paths);
        for ren in local_renames {
            consumed_paths.insert(ren.from_path.clone());
            consumed_paths.insert(ren.to_path.clone());
            actions.push(SyncAction::RenameLocal {
                from_path: ren.from_path,
                to_path: ren.to_path,
                entry: ren.entry,
            });
        }
    }

    let mut all_paths = BTreeSet::new();
    all_paths.extend(local.keys().cloned());
    all_paths.extend(remote.keys().cloned());
    all_paths.extend(baseline.keys().cloned());

    for rel_path in all_paths {
        if consumed_paths.contains(&rel_path) {
            continue;
        }
        let local_opt = local.get(&rel_path);
        let remote_opt = remote.get(&rel_path);
        let base_opt = baseline.get(&rel_path);

        let action = match config.mode {
            SyncMode::OneWayBackup => plan_one_way_entry(
                &rel_path,
                config.delete_policy,
                local_opt,
                remote_opt,
                base_opt,
            ),
            SyncMode::Bidirectional => plan_bidirectional_entry(
                &rel_path,
                config.delete_policy,
                local_opt,
                remote_opt,
                base_opt,
            ),
        };

        if local_opt.is_none() && remote_opt.is_none() && base_opt.is_some() {
            stale_baseline_paths.push(rel_path);
        }

        if let Some(act) = action {
            actions.push(act);
        }
    }

    let summary = summarize_actions(&actions);
    SyncPlan {
        pair_id: config.id.clone(),
        mode: config.mode,
        delete_policy: config.delete_policy,
        actions,
        summary,
        stale_baseline_paths,
    }
}

fn plan_one_way_entry(
    rel_path: &str,
    delete_policy: DeletePolicy,
    local_opt: Option<&SnapshotEntry>,
    remote_opt: Option<&SnapshotEntry>,
    base_opt: Option<&BaselineEntry>,
) -> Option<SyncAction> {
    match (local_opt, remote_opt, base_opt) {
        (Some(loc), None, _) => Some(SyncAction::Push {
            rel_path: rel_path.to_owned(),
            local: loc.clone(),
            reason: "new or missing on backup destination".to_owned(),
        }),
        (Some(loc), Some(rem), None) => {
            if loc.entry_kind != rem.entry_kind {
                Some(SyncAction::Conflict {
                    rel_path: rel_path.to_owned(),
                    kind: SyncConflictKind::TypeMismatch,
                    local: Some(Box::new(loc.clone())),
                    remote: Some(Box::new(rem.clone())),
                    baseline: None,
                })
            } else if loc.has_same_content(rem) {
                Some(SyncAction::Unchanged {
                    rel_path: rel_path.to_owned(),
                })
            } else {
                Some(SyncAction::Conflict {
                    rel_path: rel_path.to_owned(),
                    kind: SyncConflictKind::ModifiedModified,
                    local: Some(Box::new(loc.clone())),
                    remote: Some(Box::new(rem.clone())),
                    baseline: None,
                })
            }
        }
        (Some(loc), Some(rem), Some(base)) => {
            if loc.entry_kind != rem.entry_kind {
                return Some(SyncAction::Conflict {
                    rel_path: rel_path.to_owned(),
                    kind: SyncConflictKind::TypeMismatch,
                    local: Some(Box::new(loc.clone())),
                    remote: Some(Box::new(rem.clone())),
                    baseline: Some(Box::new(base.clone())),
                });
            }
            if loc.has_same_content(rem) {
                return Some(SyncAction::Unchanged {
                    rel_path: rel_path.to_owned(),
                });
            }
            let loc_changed = !loc.matches_baseline(base);
            let rem_changed = !rem.matches_baseline(base);
            match (loc_changed, rem_changed) {
                (false, false) => Some(SyncAction::Unchanged {
                    rel_path: rel_path.to_owned(),
                }),
                (true, false) => Some(SyncAction::Push {
                    rel_path: rel_path.to_owned(),
                    local: loc.clone(),
                    reason: "local file modified since last backup".to_owned(),
                }),
                (_, true) => Some(SyncAction::Conflict {
                    rel_path: rel_path.to_owned(),
                    kind: SyncConflictKind::ModifiedModified,
                    local: Some(Box::new(loc.clone())),
                    remote: Some(Box::new(rem.clone())),
                    baseline: Some(Box::new(base.clone())),
                }),
            }
        }
        (None, Some(_), Some(_)) => match delete_policy {
            DeletePolicy::Preserve => Some(SyncAction::Unchanged {
                rel_path: rel_path.to_owned(),
            }),
            DeletePolicy::TrashOrArchive | DeletePolicy::Mirror => Some(SyncAction::DeleteRemote {
                rel_path: rel_path.to_owned(),
                policy: delete_policy,
            }),
        },
        (None, Some(_), None) => Some(SyncAction::Unchanged {
            rel_path: rel_path.to_owned(),
        }),
        (None, None, _) => None,
    }
}

fn plan_bidirectional_entry(
    rel_path: &str,
    delete_policy: DeletePolicy,
    local_opt: Option<&SnapshotEntry>,
    remote_opt: Option<&SnapshotEntry>,
    base_opt: Option<&BaselineEntry>,
) -> Option<SyncAction> {
    let Some(base) = base_opt else {
        return match (local_opt, remote_opt) {
            (Some(loc), None) => Some(SyncAction::Push {
                rel_path: rel_path.to_owned(),
                local: loc.clone(),
                reason: "added locally".to_owned(),
            }),
            (None, Some(rem)) => Some(SyncAction::Pull {
                rel_path: rel_path.to_owned(),
                remote: rem.clone(),
                reason: "added remotely".to_owned(),
            }),
            (Some(loc), Some(rem)) => {
                if loc.entry_kind != rem.entry_kind {
                    Some(SyncAction::Conflict {
                        rel_path: rel_path.to_owned(),
                        kind: SyncConflictKind::TypeMismatch,
                        local: Some(Box::new(loc.clone())),
                        remote: Some(Box::new(rem.clone())),
                        baseline: None,
                    })
                } else if loc.has_same_content(rem) {
                    Some(SyncAction::Unchanged {
                        rel_path: rel_path.to_owned(),
                    })
                } else {
                    Some(SyncAction::Conflict {
                        rel_path: rel_path.to_owned(),
                        kind: SyncConflictKind::ModifiedModified,
                        local: Some(Box::new(loc.clone())),
                        remote: Some(Box::new(rem.clone())),
                        baseline: None,
                    })
                }
            }
            (None, None) => None,
        };
    };

    let local_state = classify_change(local_opt, base);
    let remote_state = classify_change(remote_opt, base);

    match (local_state, remote_state) {
        (SideChange::Unchanged, SideChange::Unchanged)
        | (SideChange::Deleted, SideChange::Deleted) => Some(SyncAction::Unchanged {
            rel_path: rel_path.to_owned(),
        }),
        (SideChange::Modified, SideChange::Unchanged) => local_opt.map(|loc| SyncAction::Push {
            rel_path: rel_path.to_owned(),
            local: loc.clone(),
            reason: "modified locally".to_owned(),
        }),
        (SideChange::Unchanged, SideChange::Modified) => remote_opt.map(|rem| SyncAction::Pull {
            rel_path: rel_path.to_owned(),
            remote: rem.clone(),
            reason: "modified remotely".to_owned(),
        }),
        (SideChange::Modified, SideChange::Modified) => match (local_opt, remote_opt) {
            (Some(loc), Some(rem)) if loc.entry_kind != rem.entry_kind => {
                Some(SyncAction::Conflict {
                    rel_path: rel_path.to_owned(),
                    kind: SyncConflictKind::TypeMismatch,
                    local: Some(Box::new(loc.clone())),
                    remote: Some(Box::new(rem.clone())),
                    baseline: Some(Box::new(base.clone())),
                })
            }
            (Some(loc), Some(rem)) if loc.has_same_content(rem) => Some(SyncAction::Unchanged {
                rel_path: rel_path.to_owned(),
            }),
            (loc, rem) => Some(SyncAction::Conflict {
                rel_path: rel_path.to_owned(),
                kind: SyncConflictKind::ModifiedModified,
                local: loc.cloned().map(Box::new),
                remote: rem.cloned().map(Box::new),
                baseline: Some(Box::new(base.clone())),
            }),
        },
        (SideChange::Deleted, SideChange::Unchanged) => match delete_policy {
            DeletePolicy::Preserve => Some(SyncAction::Unchanged {
                rel_path: rel_path.to_owned(),
            }),
            DeletePolicy::TrashOrArchive | DeletePolicy::Mirror => Some(SyncAction::DeleteRemote {
                rel_path: rel_path.to_owned(),
                policy: delete_policy,
            }),
        },
        (SideChange::Unchanged, SideChange::Deleted) => match delete_policy {
            DeletePolicy::Preserve => Some(SyncAction::Unchanged {
                rel_path: rel_path.to_owned(),
            }),
            DeletePolicy::TrashOrArchive | DeletePolicy::Mirror => Some(SyncAction::DeleteLocal {
                rel_path: rel_path.to_owned(),
                policy: delete_policy,
            }),
        },
        (SideChange::Modified, SideChange::Deleted) => Some(SyncAction::Conflict {
            rel_path: rel_path.to_owned(),
            kind: SyncConflictKind::ModifiedDeleted,
            local: local_opt.cloned().map(Box::new),
            remote: None,
            baseline: Some(Box::new(base.clone())),
        }),
        (SideChange::Deleted, SideChange::Modified) => Some(SyncAction::Conflict {
            rel_path: rel_path.to_owned(),
            kind: SyncConflictKind::DeletedModified,
            local: None,
            remote: remote_opt.cloned().map(Box::new),
            baseline: Some(Box::new(base.clone())),
        }),
    }
}

fn classify_change(entry_opt: Option<&SnapshotEntry>, base: &BaselineEntry) -> SideChange {
    let Some(entry) = entry_opt else {
        return SideChange::Deleted;
    };
    if entry.matches_baseline(base) {
        SideChange::Unchanged
    } else {
        SideChange::Modified
    }
}

fn detect_remote_renames(
    mode: SyncMode,
    local: &BTreeMap<String, SnapshotEntry>,
    remote: &BTreeMap<String, SnapshotEntry>,
    baseline: &BTreeMap<String, BaselineEntry>,
) -> Vec<RenameMatch> {
    let mut deleted_sources: BTreeMap<(String, String, u64), Vec<String>> = BTreeMap::new();
    for (path, base) in baseline {
        if base.entry_kind != EntryKind::File || local.contains_key(path) {
            continue;
        }
        let Some(rem) = remote.get(path) else {
            continue;
        };
        if mode == SyncMode::Bidirectional && !rem.matches_baseline(base) {
            continue;
        }
        if let Some(key) = base.content_key() {
            deleted_sources.entry(key).or_default().push(path.clone());
        }
    }

    let mut added_targets: BTreeMap<(String, String, u64), Vec<SnapshotEntry>> = BTreeMap::new();
    for (path, loc) in local {
        if loc.entry_kind != EntryKind::File
            || baseline.contains_key(path)
            || remote.contains_key(path)
        {
            continue;
        }
        if let Some(key) = loc.content_key() {
            added_targets.entry(key).or_default().push(loc.clone());
        }
    }

    pair_unique_renames(deleted_sources, added_targets)
}

fn detect_local_renames(
    local: &BTreeMap<String, SnapshotEntry>,
    remote: &BTreeMap<String, SnapshotEntry>,
    baseline: &BTreeMap<String, BaselineEntry>,
    consumed: &BTreeSet<String>,
) -> Vec<RenameMatch> {
    let mut deleted_sources: BTreeMap<(String, String, u64), Vec<String>> = BTreeMap::new();
    for (path, base) in baseline {
        if consumed.contains(path)
            || base.entry_kind != EntryKind::File
            || remote.contains_key(path)
        {
            continue;
        }
        let Some(loc) = local.get(path) else {
            continue;
        };
        if !loc.matches_baseline(base) {
            continue;
        }
        if let Some(key) = base.content_key() {
            deleted_sources.entry(key).or_default().push(path.clone());
        }
    }

    let mut added_targets: BTreeMap<(String, String, u64), Vec<SnapshotEntry>> = BTreeMap::new();
    for (path, rem) in remote {
        if consumed.contains(path)
            || rem.entry_kind != EntryKind::File
            || baseline.contains_key(path)
            || local.contains_key(path)
        {
            continue;
        }
        if let Some(key) = rem.content_key() {
            added_targets.entry(key).or_default().push(rem.clone());
        }
    }

    pair_unique_renames(deleted_sources, added_targets)
}

fn pair_unique_renames(
    deleted_sources: BTreeMap<(String, String, u64), Vec<String>>,
    mut added_targets: BTreeMap<(String, String, u64), Vec<SnapshotEntry>>,
) -> Vec<RenameMatch> {
    let mut out = Vec::new();
    for (key, sources) in deleted_sources {
        if sources.len() != 1 {
            continue;
        }
        let Some(targets) = added_targets.remove(&key) else {
            continue;
        };
        if targets.len() != 1 {
            continue;
        }
        let from_path = sources[0].clone();
        let entry = targets[0].clone();
        let to_path = entry.rel_path.clone();
        if from_path != to_path {
            out.push(RenameMatch {
                from_path,
                to_path,
                entry,
            });
        }
    }
    out.sort_by(|a, b| a.from_path.cmp(&b.from_path));
    out
}

fn summarize_actions(actions: &[SyncAction]) -> SyncSummary {
    let mut summary = SyncSummary::default();
    for action in actions {
        match action {
            SyncAction::Push { .. } => summary.pushed = summary.pushed.saturating_add(1),
            SyncAction::Pull { .. } => summary.pulled = summary.pulled.saturating_add(1),
            SyncAction::RenameLocal { .. } => {
                summary.renamed_local = summary.renamed_local.saturating_add(1);
            }
            SyncAction::RenameRemote { .. } => {
                summary.renamed_remote = summary.renamed_remote.saturating_add(1);
            }
            SyncAction::DeleteLocal { .. } => {
                summary.deleted_local = summary.deleted_local.saturating_add(1);
            }
            SyncAction::DeleteRemote { .. } => {
                summary.deleted_remote = summary.deleted_remote.saturating_add(1);
            }
            SyncAction::Conflict { .. } => summary.conflicts = summary.conflicts.saturating_add(1),
            SyncAction::Unchanged { .. } => {
                summary.unchanged = summary.unchanged.saturating_add(1);
            }
        }
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, size: u64, mtime: i64, hash: &str) -> SnapshotEntry {
        SnapshotEntry {
            rel_path: path.to_owned(),
            entry_kind: EntryKind::File,
            size_bytes: Some(size),
            modified_at: Some(mtime),
            checksum_kind: Some("blake3".to_owned()),
            checksum_value: Some(hash.to_owned()),
            native_id: None,
        }
    }

    fn base(path: &str, size: u64, mtime: i64, hash: &str) -> BaselineEntry {
        BaselineEntry {
            pair_id: "pair".to_owned(),
            rel_path: path.to_owned(),
            entry_kind: EntryKind::File,
            size_bytes: Some(size),
            modified_at: Some(mtime),
            checksum_kind: Some("blake3".to_owned()),
            checksum_value: Some(hash.to_owned()),
            native_id: None,
            last_sync_run_id: None,
            updated_at: 0,
        }
    }

    #[test]
    fn bidirectional_conflict_matrix() {
        let cfg = SyncPairConfig::new("pair", "Pair", SyncMode::Bidirectional, "", "rem", "");
        let local = BTreeMap::from([
            ("same.txt".to_owned(), file("same.txt", 10, 100, "h1")),
            (
                "loc_mod.txt".to_owned(),
                file("loc_mod.txt", 12, 200, "h2_new"),
            ),
            ("rem_mod.txt".to_owned(), file("rem_mod.txt", 10, 100, "h3")),
            (
                "both_mod.txt".to_owned(),
                file("both_mod.txt", 15, 300, "h4_loc"),
            ),
            (
                "loc_mod_rem_del.txt".to_owned(),
                file("loc_mod_rem_del.txt", 20, 400, "h5_loc"),
            ),
            (
                "added_loc.txt".to_owned(),
                file("added_loc.txt", 5, 100, "h_add_l"),
            ),
        ]);
        let remote = BTreeMap::from([
            ("same.txt".to_owned(), file("same.txt", 10, 100, "h1")),
            ("loc_mod.txt".to_owned(), file("loc_mod.txt", 10, 100, "h2")),
            (
                "rem_mod.txt".to_owned(),
                file("rem_mod.txt", 14, 250, "h3_new"),
            ),
            (
                "both_mod.txt".to_owned(),
                file("both_mod.txt", 16, 310, "h4_rem"),
            ),
            (
                "loc_del_rem_mod.txt".to_owned(),
                file("loc_del_rem_mod.txt", 11, 220, "h6_rem"),
            ),
            (
                "added_rem.txt".to_owned(),
                file("added_rem.txt", 7, 100, "h_add_r"),
            ),
            (
                "del_local.txt".to_owned(),
                file("del_local.txt", 8, 100, "h7"),
            ),
        ]);
        let baseline = BTreeMap::from([
            ("same.txt".to_owned(), base("same.txt", 10, 100, "h1")),
            ("loc_mod.txt".to_owned(), base("loc_mod.txt", 10, 100, "h2")),
            ("rem_mod.txt".to_owned(), base("rem_mod.txt", 10, 100, "h3")),
            (
                "both_mod.txt".to_owned(),
                base("both_mod.txt", 10, 100, "h4"),
            ),
            (
                "loc_mod_rem_del.txt".to_owned(),
                base("loc_mod_rem_del.txt", 10, 100, "h5"),
            ),
            (
                "loc_del_rem_mod.txt".to_owned(),
                base("loc_del_rem_mod.txt", 10, 100, "h6"),
            ),
            (
                "del_local.txt".to_owned(),
                base("del_local.txt", 8, 100, "h7"),
            ),
        ]);

        let plan = build_sync_plan(&cfg, &local, &remote, &baseline);
        assert_eq!(plan.summary.unchanged, 1);
        assert_eq!(plan.summary.pushed, 2); // loc_mod + added_loc
        assert_eq!(plan.summary.pulled, 2); // rem_mod + added_rem
        assert_eq!(plan.summary.deleted_remote, 1); // del_local
        assert_eq!(plan.summary.conflicts, 3); // both_mod, loc_mod_rem_del, loc_del_rem_mod
    }

    #[test]
    fn planner_detects_unique_rename() {
        let cfg = SyncPairConfig::new("pair", "Pair", SyncMode::Bidirectional, "", "rem", "");
        let local = BTreeMap::from([(
            "new_name.txt".to_owned(),
            file("new_name.txt", 42, 200, "abc"),
        )]);
        let remote = BTreeMap::from([(
            "old_name.txt".to_owned(),
            file("old_name.txt", 42, 100, "abc"),
        )]);
        let baseline = BTreeMap::from([(
            "old_name.txt".to_owned(),
            base("old_name.txt", 42, 100, "abc"),
        )]);

        let plan = build_sync_plan(&cfg, &local, &remote, &baseline);
        assert_eq!(plan.summary.renamed_remote, 1);
        assert_eq!(plan.summary.pushed, 0);
        assert_eq!(plan.summary.deleted_remote, 0);
        assert!(matches!(
            &plan.actions[0],
            SyncAction::RenameRemote { from_path, to_path, .. }
            if from_path == "old_name.txt" && to_path == "new_name.txt"
        ));
    }

    #[test]
    fn one_way_backup_preserve_does_not_delete_remote() {
        let cfg = SyncPairConfig::new("bk", "Backup", SyncMode::OneWayBackup, "", "rem", "");
        assert_eq!(cfg.delete_policy, DeletePolicy::Preserve);
        let local = BTreeMap::new();
        let remote = BTreeMap::from([("keep.txt".to_owned(), file("keep.txt", 10, 100, "h1"))]);
        let baseline = BTreeMap::from([("keep.txt".to_owned(), base("keep.txt", 10, 100, "h1"))]);

        let plan = build_sync_plan(&cfg, &local, &remote, &baseline);
        assert_eq!(plan.summary.deleted_remote, 0);
        assert_eq!(plan.summary.unchanged, 1);
    }
}
