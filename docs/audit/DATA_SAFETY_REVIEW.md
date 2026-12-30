# Data safety review

## Confirmed safety invariants and gaps

1. **Download overwrite and race:** The former commit path deleted an existing destination before renaming a verified stage (`drivequilt_storage/src/transfer.rs`). The remediation attempts a single rename for explicit Overwrite and uses a no-replace hard-link commit for Fail/Skip, preserving a target created during streaming. Windows fixture tests passed; other filesystems may reject hard links safely.
2. **Cross-provider move:** `drivequilt_transfer` has source-preservation tests, but journal updates previously ignored `Result` values in terminal transitions (`src/scheduler.rs`). A completed callback without a durable completed row is unsafe to claim as success. See `ISSUE_REGISTER.md` for current fix status.
3. **Sync deletion policy:** `drivequilt_sync/src/store.rs` formerly persisted two different policies as the same integer. A bidirectional Preserve pair could reload with archive/deletion behavior. New values distinguish policies and legacy ambiguous rows reload conservatively. Migration `0003_sync_pair_safety.sql` also persists guard threshold, device label, and archive prefix; old rows cannot recover their prior custom values.
4. **Desktop preview:** The former `root.join(relative)` + direct file open bypassed `LocalFsProvider` containment. Preview now uses its guarded provider read stream with regression coverage.
5. **Vault:** `drivequilt_crypto` has authenticated chunked encryption tests. No application wiring, large-file failure drill, key recovery exercise, or OS credential restore was verified in this pass. Encryption must not be advertised as an available app feature.
6. **Google Drive overwrite:** The former provider copy and rename paths deleted an existing target before a remote operation; rename omitted the parent change. Existing-target overwrite and cross-folder rename now reject explicitly. This preserves the target but leaves those operations unavailable until safe semantics and live Drive tests exist (DQ-018).

The metadata index should be treated as recoverable, but pool placement and sync state need separate backup/recovery proof. No destructive testing touched personal data.
