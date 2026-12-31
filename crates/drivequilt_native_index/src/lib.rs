//! Native filesystem indexing engine for `DriveQuilt`.
//!
//! Combines bounds-checked NTFS MFT & USN journal parsers (adapted from MIT-licensed
//! Glint @ `fec9eff0b8e8d724f9807c3b04ad52c514875dd5`) with a compact in-memory index
//! for instant filename search, incremental USN updates, folder visit history, and
//! graceful non-administrator / cross-platform fallback to parallel native walking.

pub mod index;
pub mod le;
pub mod mft;
pub mod usn;

#[cfg(windows)]
mod win;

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
}
