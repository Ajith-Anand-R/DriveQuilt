//! Native filesystem indexing engine for `DriveQuilt`.
//!
//! Directly re-exports and wraps verbatim vendored upstream engines:
//! - `glint-index` & `glint-query` (`shadijhade/glint` @ `fec9eff0`, MIT): NTFS MFT/USN
//!   parsers, compact `Tree` index, persistent snapshots, folder history, and storage usage.
//! - `sd-fs-watcher` (`spacedriveapp/spacedrive` @ `3abbaaa8`, Apache-2.0): cross-platform
//!   real-time filesystem change monitoring.
//! - `drivequilt_native_ops` (`RustyFiles`, MIT): fast parallel walk fallback when raw MFT
//!   privileges are unavailable.

pub mod index;
pub mod le;
pub mod mft;
pub mod usn;

#[cfg(windows)]
mod win;

pub use glint_index::{
    self, growth as glint_growth, history as glint_history, query as glint_match,
    record as glint_record, shadow as glint_shadow, snapshot as glint_snapshot,
    store as glint_store, tree as glint_tree, usn as glint_usn, wtf8 as glint_wtf8,
};
pub use glint_query;
pub use sd_fs_watcher;

pub use index::{
    FileIndex, FolderHistory, FolderHistoryEntry, IndexBackend, IndexBuildStats, IndexHit,
    IndexQuery, IndexedEntry, UsnCursor,
};
pub use mft::{DataRun, NtfsBoot, RunsError, apply_fixup, mft_record_flags, parse_runs};
pub use usn::{
    ATTR_DIRECTORY, REASON_CLOSE, REASON_FILE_CREATE, REASON_FILE_DELETE, REASON_HARD_LINK_CHANGE,
    REASON_RENAME_NEW_NAME, REASON_RENAME_OLD_NAME, UsnRecord, parse_page_counted,
    touched_file_ids,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_portable_index_searches_and_applies_usn_deltas() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("docs")).expect("mkdir");
        std::fs::write(dir.path().join("docs/Budget_2026.pdf"), b"pdf data").expect("write");
        std::fs::write(dir.path().join("notes.txt"), b"hello world").expect("write");

        let mut idx = FileIndex::build_with_options(dir.path(), false, &|| false);
        assert_eq!(idx.backend, IndexBackend::NativeWalk);
        assert!(idx.len() >= 3);

        let hits = idx.search(&IndexQuery {
            text: "budget".to_owned(),
            extension: Some("pdf".to_owned()),
            ..IndexQuery::default()
        });
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "Budget_2026.pdf");
        assert!(hits[0].full_path.ends_with("Budget_2026.pdf"));

        // Incremental create & delete delta
        idx.apply_usn_records(&[UsnRecord {
            usn: 10,
            file_ref: 999_999,
            parent_ref: 0,
            timestamp_ft: 0,
            reason: REASON_FILE_CREATE,
            attributes: 0,
            name: "created_live.rs".to_owned(),
        }]);
        let found = idx.search(&IndexQuery {
            text: "created_live".to_owned(),
            ..IndexQuery::default()
        });
        assert_eq!(found.len(), 1);

        idx.apply_usn_records(&[UsnRecord {
            usn: 11,
            file_ref: 999_999,
            parent_ref: 0,
            timestamp_ft: 0,
            reason: REASON_FILE_DELETE,
            attributes: 0,
            name: "created_live.rs".to_owned(),
        }]);
        let gone = idx.search(&IndexQuery {
            text: "created_live".to_owned(),
            ..IndexQuery::default()
        });
        assert_eq!(gone, []);
    }

    #[test]
    fn folder_history_tracks_mru_and_visit_counts() {
        let mut h = FolderHistory::new(16);
        h.record("/docs");
        h.record("/photos");
        h.record("/docs");
        let recent = h.recent(10);
        assert_eq!(recent[0].path, "/docs");
        assert_eq!(recent[0].visits, 2);
        assert_eq!(recent[1].path, "/photos");
    }

    #[cfg(unix)]
    #[test]
    fn glint_distinguishes_literal_backslashes_from_nested_paths() {
        let dir = tempfile::tempdir().expect("tempdir");
        let folder = dir.path().join("finance");
        std::fs::create_dir(&folder).expect("mkdir");
        let mut expected = [
            folder.join("budget.pdf"),
            dir.path().join(r"finance\budget.pdf"),
        ];
        for path in &expected {
            std::fs::write(path, b"pdf").expect("write");
        }
        let idx = FileIndex::build_with_options(dir.path(), false, &|| false);
        let mut hits = idx.search_glint("budget ext:pdf", 10).expect("search");
        hits.sort();
        expected.sort();
        assert_eq!(hits, expected);
    }

    #[test]
    fn vendored_glint_tree_query_and_snapshot_round_trip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let snap_path = dir.path().join("test.idx");

        let mut tree = glint_tree::Tree::default();
        let root_ref = glint_tree::make_ref(glint_tree::ROOT, glint_tree::ROOT_SEQ);
        tree.set_record(
            glint_tree::FIRST_USER_RECORD,
            &glint_tree::RecordState {
                seq: 1,
                size: 4096,
                modified: 133_000_000_000_000_000,
                attrs: 0x20,
                names: vec![(root_ref, "Annual_Report_2026.pdf".into())],
                ..Default::default()
            },
        );
        tree.recompute_totals();

        let parsed = glint_query::parse("report ext:pdf size:>1kb").expect("glint query parse");
        let matcher = glint_match::NameMatcher::from_terms(parsed.names);
        let excludes = glint_match::Excludes::default();
        let hits = tree.search(&glint_tree::Search {
            matcher: &matcher,
            filters: &parsed.filters,
            now: 134_000_000_000_000_000,
            scopes: &[glint_tree::ROOT],
            hidden: true,
            excludes: &excludes,
        });
        assert_eq!(hits.len(), 1);

        let meta = glint_snapshot::Meta {
            volume_serial: 0x1234,
            journal_id: 9,
            next_usn: 128,
            saved_at: 1,
            lossy_names: false,
        };
        glint_snapshot::save(&snap_path, &tree, &meta).expect("save snapshot");
        let (loaded_tree, loaded_meta) = glint_snapshot::load(&snap_path).expect("load snapshot");
        assert_eq!(loaded_meta.volume_serial, 0x1234);
        assert_eq!(loaded_tree.stats().files, 1);

        // Verify FileIndex::build materializes & queries real glint-index Tree + snapshot at runtime.
        std::fs::create_dir_all(dir.path().join("finance")).expect("mkdir");
        std::fs::write(dir.path().join("finance/Budget_Q4.pdf"), vec![1u8; 2048]).expect("write");
        let idx = FileIndex::build_with_options(dir.path(), false, &|| false);
        let glint_hits = idx
            .search_glint("budget ext:pdf size:>1kb", 10)
            .expect("search_glint");
        assert_eq!(glint_hits, [dir.path().join("finance/Budget_Q4.pdf")]);
        let idx_snap = dir.path().join("built.idx");
        idx.save_glint_snapshot(&idx_snap)
            .expect("save_glint_snapshot");
        assert!(idx_snap.exists());
    }
}
