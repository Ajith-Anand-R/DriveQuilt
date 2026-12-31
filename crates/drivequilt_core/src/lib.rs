//! Core domain boundary for `DriveQuilt`.
//!
//! `drivequilt_core` stays pure: zero UI frameworks, zero concrete storage SDKs,
//! zero SQLite databases, zero async runtime dependencies, and zero OS keychains.

pub mod error;
pub mod ids;
pub mod metadata;
pub mod natural_sort;
pub mod path;
pub mod transfer;

pub use error::{DriveQuiltError, DriveQuiltResult, Redacted};
pub use ids::{AccountId, DirId, FileId, ProviderId, ProviderKind};
pub use metadata::{
    Checksum, ChecksumAlgorithm, EntryKind, EntryMetadata, FailureDomain, ProviderCapabilities,
    ProviderDescriptor, ProviderHealth, QuotaInfo, QuotaStatus,
};
pub use natural_sort::natural_cmp;
pub use path::{ProviderPath, VirtualPath, is_windows_unsafe_segment};
pub use transfer::{
    DEFAULT_BUFFER_SIZE, MAX_BUFFER_SIZE, MIN_BUFFER_SIZE, OverwritePolicy, PoolMode,
    RoutingDecision, RoutingRejection, StorageMode, TransferOptions, TransferProgress,
    TransferSummary,
};

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn storage_mode_variants_are_distinct() {
        assert_ne!(StorageMode::Namespace, StorageMode::IntelligentPool);
        assert_ne!(StorageMode::IntelligentPool, StorageMode::Protection);
        assert_ne!(StorageMode::Namespace, StorageMode::Protection);
        assert_eq!(PoolMode::IntelligentPool, StorageMode::IntelligentPool);
    }

    #[test]
    fn failure_domain_and_routing_decision_round_trip() {
        let fd = FailureDomain::new("  local_disk  ").expect("valid domain");
        assert_eq!(fd.as_str(), "local_disk");
        assert!(FailureDomain::new("   ").is_err());
        assert!(FailureDomain::new("bad\0domain").is_err());

        let decision = RoutingDecision {
            chosen_account: ProviderId::new("nas").expect("id"),
            policy: "mfs".to_owned(),
            reason: "most free space after safety reserve".to_owned(),
            effective_free_bytes: Some(42_000_000),
            failure_domain: Some(fd),
            rejected_candidates: vec![RoutingRejection {
                account: ProviderId::new("gdrive-a").expect("id"),
                reason: "below safety reserve".to_owned(),
            }],
        };
        let json = serde_json::to_string(&decision).expect("serialize");
        let back: RoutingDecision = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, decision);
    }

    #[test]
    fn provider_id_validates_slug_rules() {
        assert!(ProviderId::new("documents").is_ok());
        assert!(ProviderId::new("gdrive-work_01").is_ok());
        assert!(ProviderId::new("0").is_ok());

        for bad in ["", "Docs", "-bad", "_bad", "a/b", "a b", "a.b", "héllo"] {
            assert!(
                ProviderId::new(bad).is_err(),
                "expected '{bad}' to be rejected"
            );
        }
        let too_long = "a".repeat(65);
        assert!(ProviderId::new(too_long).is_err());
    }

    #[test]
    fn virtual_path_normalizes_and_resolves() {
        let root = VirtualPath::parse("/").expect("root valid");
        assert!(root.is_root());
        assert_eq!(root.resolve().expect("resolve root"), None);
        assert_eq!(root.parent(), None);
        assert_eq!(root.file_name(), None);

        let vp = VirtualPath::parse("//documents//reports/2026/résumé.pdf").expect("valid path");
        assert_eq!(vp.as_str(), "/documents/reports/2026/résumé.pdf");
        assert_eq!(vp.file_name(), Some("résumé.pdf"));
        assert_eq!(
            vp.parent().map(|p| p.as_str().to_owned()),
            Some("/documents/reports/2026".to_owned())
        );

        let (pid, ppath) = vp
            .resolve()
            .expect("resolve ok")
            .expect("non-root resolves");
        assert_eq!(pid.as_str(), "documents");
        assert_eq!(ppath.as_str(), "reports/2026/résumé.pdf");
        assert_eq!(ppath.as_opendal_dir(), "reports/2026/résumé.pdf/");
        assert_eq!(VirtualPath::from_parts(&pid, &ppath), vp);

        let joined = VirtualPath::parse("/documents")
            .expect("ok")
            .join("notes/日本語.txt")
            .expect("join ok");
        assert_eq!(joined.as_str(), "/documents/notes/日本語.txt");
    }

    #[test]
    fn virtual_path_rejects_traversal_and_unsafe_inputs() {
        for bad in [
            "relative/path",
            "/documents/../backup/secret",
            "/documents/./file",
            "/documents\\file",
            "/documents/bad\0name",
            "/documents/bad\nname",
            "/UpperCase/file",
        ] {
            if bad == "/UpperCase/file" {
                let vp = VirtualPath::parse(bad).expect("syntax valid");
                assert!(vp.resolve().is_err(), "expected invalid provider id");
            } else {
                assert!(
                    VirtualPath::parse(bad).is_err(),
                    "expected '{bad}' to be rejected"
                );
            }
        }
    }

    #[test]
    fn windows_unsafe_segment_detection() {
        for unsafe_name in [
            "CON", "con.txt", "PRN", "AUX", "NUL", "COM1", "lpt9.log", "trail.", "space ",
            "a:stream", "a*b", "a?b",
        ] {
            let pp = ProviderPath::parse(unsafe_name).expect("provider path syntax");
            assert!(
                pp.ensure_windows_safe().is_err(),
                "expected '{unsafe_name}' to be flagged Windows-unsafe"
            );
        }
        let safe = ProviderPath::parse("reports/தமிழ்-report_2026.pdf").expect("unicode ok");
        assert!(safe.ensure_windows_safe().is_ok());
    }

    #[test]
    fn buffer_size_is_clamped() {
        let tiny = TransferOptions {
            buffer_size: 1,
            ..TransferOptions::default()
        };
        assert_eq!(tiny.clamped_buffer_size(), MIN_BUFFER_SIZE);

        let huge = TransferOptions {
            buffer_size: usize::MAX,
            ..TransferOptions::default()
        };
        assert_eq!(huge.clamped_buffer_size(), MAX_BUFFER_SIZE);
    }

    proptest! {
        #[test]
        fn prop_provider_path_rejects_parent_traversal(
            prefix in "[a-z0-9_]{0,12}",
            suffix in "[a-z0-9_]{0,12}",
        ) {
            let input = format!("{prefix}/../{suffix}");
            prop_assert!(ProviderPath::parse(&input).is_err());
        }

        #[test]
        fn prop_virtual_path_round_trips_safe_segments(
            provider in "[a-z0-9][a-z0-9_-]{0,15}",
            seg1 in "[a-zA-Z0-9_-]{1,12}",
            seg2 in "[a-zA-Z0-9_.-]{1,12}".prop_filter("not dot seg", |s| s != "." && s != ".."),
        ) {
            let raw = format!("/{provider}/{seg1}/{seg2}");
            let vp = VirtualPath::parse(&raw).expect("valid generated path");
            let (pid, ppath) = vp.resolve().expect("resolve ok").expect("some");
            prop_assert_eq!(pid.as_str(), provider.as_str());
            prop_assert_eq!(VirtualPath::from_parts(&pid, &ppath), vp);
        }
    }
}
