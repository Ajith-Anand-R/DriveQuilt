# Universal explorer and file intelligence implementation

Owner approval on 2026-12-31 covers all remaining implementation phases after
remediation, without repeated milestone approval questions. Technical verification
gates still apply. Publishing, provisioning, destructive user-data changes, live
credentials, and cross-platform release validation are separate concerns.

## Remediation milestone: checksum freshness

Source review found that both metadata upsert branches independently coalesced
checksum algorithm/value, retaining old hashes after a changed file was rescanned.
The writer now invalidates the cached pair when kind, size or modification time
changes, or when size/time is unknown. Incomplete pairs reject the whole batch.
This prevents known metadata changes from retaining misleading content identity.
Metadata that is unchanged is still not a current byte-for-byte verification.

Regression tests cover native-id and path-based entries, Unicode names, same-size
edits, size changes, missing metadata, entry-kind changes, unchanged scans, and
batch rejection. No dependency was added and no speed improvement is claimed.

Executed locally on Windows on 2026-12-31:

| Command | Exit |
| --- | --- |
| `cargo fmt --all -- --check` | 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | 0 |
| `cargo check --workspace --all-targets` | 0 |
| `cargo test --workspace` | 0 |
| `cargo doc --workspace --no-deps` | 0 |
| `cargo deny check` | 0 |
| `cargo audit` | 0 (7 existing allowed warnings) |

Detailed local outputs are in `target/implementation-checks/remediation-*.log`.
The four existing ignored large-file tests remain ignored by the ordinary suite;
they were not run in this milestone. Live-provider assurance (DQ-011) remains
unverified without authorized test accounts. The milestone is not a production
release certification.

## Implemented slice: persistent content identity and cached copy lookup

Migration 0004 adds `content_identities` and `entry_content` to the existing DB.
Full verification is explicit, cancellable, streamed through `StorageProvider`,
byte-counted and guarded by before/after metadata and a transactional index
snapshot check. Metadata changes and detected live changes invalidate evidence.
Old checksum fields are not promoted to verified identities.

Explorer details/context menus and global search offer **Find duplicates**.
The inspector lists historical verified copies, cached health and timestamps,
and separate same-size candidates. It can verify the selected file or a candidate
and open an indexed copy's containing location. Verification discloses that it
reads the whole file and can download cloud content. Navigation cancels the
worker; request generations reject late replies. CLI `copies` has the same cached
lookup and explicit `--verify` behavior, including row-ID selection for ambiguous
provider filenames. Lookup does not load provider config or instantiate storage.

Fresh verification on Windows, 2026-12-31:

- All seven repository quality commands listed above exited 0 again; workspace
  tests passed **157**, with **4 existing ignored large-file tests**. Raw outputs:
  `target/implementation-checks/content-{fmt,clippy,check,test,doc,deny,audit}.log`.
  Audit still has 7 existing allowed warnings; exit 0 is not a warning-free claim.
- `cargo clippy -p drivequilt_desktop --all-targets --features ui-capture -- -D warnings`
  exited 0. The opt-in harness now reports output-directory/screenshot I/O failures
  and exits nonzero instead of ignoring them. Existing feature-only clippy findings
  were fixed without suppressions.
- Metadata integration tests exercise renamed identical content, equal names and
  sizes with different bytes, Unicode paths, empty files, offline health, restart,
  invalidation on edits/kind changes, cancellation, read errors, wrong-provider
  selection, bounded results, partial-hash candidates and ambiguous native names.
  A writer test rejects a racing index snapshot without committing any identity.
- The CLI workflow indexes two temp providers, verifies files, disconnects their
  roots, and performs cached lookup with a missing configuration file. It passed.
- Two release-mode Criterion runs exited 0. Individual warm-cache lookup p95 was
  **1.4606 ms / 100,000 entries** and **1.1212 ms / 1,000,000 entries**. See
  [dataset, hardware and limitations](../performance/CACHED_COPY_LOOKUP.md).
- The real Iced app was built with `ui-capture`, launched against isolated
  `DRIVEQUILT_CONFIG` and `DRIVEQUILT_DB` paths under
  `target/file-intelligence-ui-20261231/`, and its rendered dark/light inspector
  captures were inspected. This verifies rendering, not every mouse/keyboard flow
  or accessibility behavior. The fixture contains generated sample text only.

![File intelligence, dark](screenshots/file_intelligence_dark.png)
![File intelligence, light](screenshots/file_intelligence_light.png)

One intermediate focused test run failed because two historical tests pinned the
schema to 3. They now assert migration version 4 / latest shipped version, and
the complete workspace suite passed afterward. Early clippy failures in new
code and the optional capture feature were fixed and rerun successfully. These
failed intermediate commands are not claimed as passing runs.

## Remaining implementation (continue without another phase approval)

The supplied product requirements are broader than the existing alpha. The next
copy placement slice is implemented below. Further work includes provider
conditional-create contracts, automatic indexing/identity registration of completed
copies, storage tree navigation, incremental indexing, bounded and
resumable verification, analytics, and acceptance testing. Each implemented slice
must document its actual behavior and limitations rather than imply the entire
product is complete.

Current slice limitations: lists show the first 50 locations (API cap 100), with
truncation flags; paging is not implemented. Physical alias/hard-link/shared-file
resolution, provider-checksum provenance, backup protection in this panel, copy
copy removal and backup policy editing, stale/version reconciliation after offline edits, durable
verification resume/bandwidth scheduling and bulk verification remain incomplete.
No source content is deleted or moved by the new APIs. Live cloud assurance,
cross-platform packaging and production release certification remain external
gates. No new third-party production code or dependency was adopted; cloned
references and reuse decisions are recorded in
[repository research](../engineering/EXPLORER_REPOSITORY_RESEARCH.md).

## Implemented slice: reviewed additional copies

Manage Copies is wired to explorer details/context menus and indexed search.
It accepts an exact destination filename, displays a preflight preview, and
requires a separate **Queue this copy** action. CLI `manage-copies` is preview-only
unless `--apply` explicitly rechecks and queues the plan; repeated `--to` supports
up to 32 destinations. Execution uses the existing Transfers queue. Sources and
existing destination files are retained, and no space is claimed as reclaimed.

Preflight checks the previously verified source against live metadata, destination
conflicts, parent directories, capabilities and reported capacity. Known pending
bytes and all requested bytes for one account are considered. Unknown quotas,
quota failures and pending jobs with unknown sizes are disclosed. Capacity is a
snapshot, not a reservation or a synthetic sum across shared accounts/volumes.
Confirmation revalidates the preview and atomically queues every requested job,
or none if a target fails preflight or the database batch fails.

Jobs persist a full BLAKE3 source precondition in the existing journal. Actual
source bytes must match before destination writer finish; destination data is
then re-read/verified. This survives restart and is enforced even when ordinary
verification is disabled. Short/extended streams and cancellation abort staging;
abort failures are surfaced with primary errors.

Review exposed a local writer race: a destination created after opening the
writer could be replaced by the original OpenDAL commit. Local `Fail`/`Skip`
streaming writers now use an owned stage and atomic no-replace hard-link commit,
with explicit containment/cleanup checks. `create_no_replace` is an explicit
provider capability, defaulting false in older snapshots. Managed copies require
it both in preflight and actual execution. Local storage and the memory fixture
currently provide it; other adapters remain blocked for managed placement pending
conditional-create implementation/contract tests. Filesystems without hard links
fail safely. This is not certification of all legacy cloud upload/copy paths.

Regression/integration coverage includes dry-run non-mutation, multi-destination
queue/restart/execution, Unicode targets, same-size source edits after queueing,
source preservation, conflicts, offline sources, missing parents, unknown capacity,
large pending allocations, atomic database rollback, stream length mismatches,
abort error reporting, source-tag validation, local destination commit races,
legacy capability JSON, and stale UI preview replies. The CLI workflow verifies
preview → explicit queue → run → destination bytes and conflict preservation.
A Windows debug CLI stack overflow caught by that workflow was corrected by
placing command-dispatch futures on the heap; a bounded-future regression was added.

Performance: the final release-mode guarded-copy benchmark exited 0, measuring
1 KiB / 1 MiB copies including destination re-verification and fixture cleanup.
See [measurements and limits](../performance/CACHED_COPY_LOOKUP.md#guarded-copy-execution-and-cleanup).
The real Iced app rendered ready and conflict previews in isolated fixture mode;
these captures were inspected, without executing a copy against user data:

![Manage Copies, ready](screenshots/copy_placement_dark.png)
![Manage Copies, conflict preserved](screenshots/copy_placement_conflict.png)

Final verification on Windows, 2026-12-31:

| Command | Exit / result |
| --- | --- |
| `cargo fmt --all -- --check` | 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | 0 |
| `cargo check --workspace --all-targets` | 0 |
| `cargo test --workspace` | 0; **173 passed, 4 existing ignored large-file tests** |
| `cargo doc --workspace --no-deps` | 0 |
| `cargo deny check` | 0 |
| `cargo audit` | 0; 7 existing allowed warnings |

Raw final outputs are in `target/implementation-checks/placement-verified-*.log`.
The optional capture feature also passed clippy with warnings denied, and its
build/fixture capture exited 0. No new production dependency was introduced.

An intermediate parallel build encountered a Rust 1.100.1 compiler internal
error about metadata stubs. `cargo test --workspace --jobs 1` rebuilt and passed
all 173 tests; the unchanged standard workspace test command and all seven gates
subsequently passed too. Failed outputs remain in `placement-final-test.log`;
the serial result is in `placement-serial-test.log`. Intermediate compile/lint
issues and an initial expectation about the deliberately retained empty staging
directory were corrected. Pending allocation now uses checked unsigned addition
instead of SQLite's signed `SUM`, so large valid queued totals remain representable.
No tests were skipped or compiler diagnostics suppressed.

Remaining scope includes cloud adapter conditional commits, source-version
revalidation before legacy destructive moves, completed-copy index registration,
physical alias/shared-quota identity, backup protection controls, safe removal,
offline desired placement, pagination, resumable verification, navigation,
analytics, and full integration/release acceptance. No new production dependency
or external source code was added for this slice.

## Legacy move source revalidation — 2026-12-31

Added pre-copy source metadata capture and fresh source checks after destination
verification is durably journaled. Before deletion the scheduler compares kind,
path, size, modification time, file ID and ETag, re-reads the entire source with
BLAKE3, compares the verified copy digest, then checks metadata and cancellation
again. Copy/replicate jobs do not incur these extra source reads. No provider
capability gate was weakened and managed placement remains copy-only.

The real scheduler regression mutates a generated local source from the durable
`verifying` callback: same-size edit with restored modification time, source
removal, cancellation and source read failure. No case completes or deletes the
remaining source; the verified destination retains original bytes. The unchanged
move success case still removes its generated source after verification. A unit
regression covers changed file ID, ETag, kind, size, path and missing version.

DQ-029 remains **partially remediated**. These checks detect changes before/during
the extra verification read, but cannot atomically couple the final comparison
to deletion. Provider-specific conditional deletion or recoverable retention,
and destination mutation/recovery considerations, remain required for production
concurrent-edit safety. Do not extend managed placement to move/removal on this
basis. DQ-026 cloud conditional-create contracts also remain open.

All seven required quality commands exited 0. `cargo test --workspace` reported
**175 passed, 4 existing ignored large-file tests**; `cargo audit` retained seven
previously allowed warnings. Raw outputs:
`target/implementation-checks/move-guard-final-{fmt,clippy,check,test,doc,deny,audit}.log`.
Focused transfer integration tests also passed (5/5). An initial function-length
lint was resolved by extracting journal persistence; benchmark diagnostics were
corrected to explicitly fail on errors without adding lint suppressions.

The full local move Criterion benchmark exited 0 with generated 1 KiB/1 MiB
fixtures, including reset, real queue/journal operations, destination verification,
fresh source validation and cleanup. Mean estimates were 15.374 ms / 28.810 ms on
the documented Windows machine, with no speedup or cold/cloud claim. See
`docs/performance/CACHED_COPY_LOOKUP.md` and
`target/implementation-checks/move-guard-benchmark-final.log`.
Criterion is an existing workspace dev-only dependency, now used by the transfer
benchmark too; no production dependency or third-party source was added.

## S3 legacy conditional commits — 2026-12-31

S3 legacy streaming `Fail`/`Skip` writers and native copies now pass OpenDAL
`if_not_exists` through to server commit, rather than relying on an existence
check followed by an unconditional write. Explicit overwrite is unchanged.
The pinned backend carries the condition on PutObject, CopyObject and multipart
completion. The generic OpenDAL writer now attempts abort after failed close;
if cleanup also fails, it returns both error contexts instead of losing the
incomplete-session failure. No fallback drops the commit condition.

Four new loopback wire tests cover 1 KiB PUT / 12 MiB multipart streams across
`Fail`/`Skip`/`Overwrite`, ordinary success and a destination created at commit,
native copy conflicts, HTTP 412/409, explicit abort, existing targets and failed
abort. The racing object survives. Incomplete upload state is removed when abort
succeeds and explicitly remains when the fixture denies cleanup. Initial fixture
failures (missing bucket-list route and display-path versus key normalization)
were corrected; no compiler error or test was suppressed.

All seven exact quality commands exited 0; workspace tests reported **179 passed,
4 existing ignored large-file tests**. Audit retained seven allowed warnings.
Raw outputs are in
`target/implementation-checks/s3-conditional-final-{fmt,clippy,check,test,doc,deny,audit}.log`;
focused wire tests also passed 4/4 (`s3-conditional-focused.log`). No dependency
was added and no performance improvement or live-provider validation is claimed.

DQ-026 remains partially remediated: S3 endpoint-specific rollout/validation and
other cloud adapters' conditional-create contracts remain. S3 `create_no_replace`
stays false and managed placement stays blocked for every cloud adapter.
DQ-029's final source check-to-delete race remains unresolved. Complete these
data-safety gates before optional explorer/file-intelligence scope. The complete
application acceptance requirements remain unfinished.

## WebDAV and SFTP legacy conditional commits — 2026-12-31

`WebDAV` legacy streaming `Fail`/`Skip` writers now pass OpenDAL `if_not_exists`
(`If-None-Match: *`) and `MOVE` passes `if_not_exists` (`Overwrite: F`). Because
OpenDAL `0.60.0`'s `webdav_copy` hardcodes `Overwrite: T`, non-overwrite `WebDAV`
`COPY` requests now send RFC 4918 `COPY` with `Overwrite: F` directly using
percent-encoded root/path URLs, mapping `412`/`401`/`403`/`404` explicitly.
`SFTP` legacy streaming `Fail`/`Skip` writers now fail fast for existing targets
and pass OpenDAL `if_not_exists` (`OpenFlags::EXCLUDE`).

Three new loopback `WebDAV` wire tests in `webdav_conditional_writes.rs` cover
`PUT` (`If-None-Match: *`), `COPY` (`Overwrite: F` with spaces and Unicode paths),
and `MOVE` (`Overwrite: F`) across `Fail`/`Skip`/`Overwrite` racing-target
scenarios and unauthorized `COPY` responses. Both adapters keep
`create_no_replace = false` pending live server/endpoint validation; managed
placement remains restricted to local/memory. Dropbox, OneDrive, FTP, and Google
Drive conditional-create contracts remain open (OpenDAL `0.60.0` exposes no
`if_not_exists` support for Dropbox, OneDrive, or FTP).

## Automatic verified transfer indexing — 2026-12-31

Added `MetadataDb::register_verified_transfer` and
`MetadataDb::remove_indexed_file` reusing `metadata_to_record` and
`normalize_parent_key` from `indexer.rs`. Whenever a `Copy`, `Replicate`,
`Move`, or `Upload` transfer finishes with a full `BLAKE3` digest and a
matching destination `stat` carrying a size and modification time or `ETag`, the
scheduler atomically upserts the destination entry and links its verified
content identity in SQLite (skipping cleanly if the destination account is not
yet indexed). Completed `Move` jobs also remove the deleted source row so
**Find duplicates** never retains a ghost copy. Index-update errors are logged
and recorded on the `Completed` job without failing a succeeded transfer.

Regression tests cover unindexed destination skipping, bad-digest and missing-marker
rejection, nested path registration, cascade source removal, end-to-end `Move`
index synchronization, and the CLI `manage-copies` → `transfer run` → offline
`copies` lookup flow with no manual re-index or re-verify.

## Verified Duplicates view, backup protection, safe removal & upload warnings — 2026-12-31

Added migration `0005_backup_protection.sql` (`protected_copies` table),
`MetadataDb::set_copy_protected`, `list_verified_duplicate_groups` (strictly
excluding size-only candidates, protected backups, and the final copy from
reclaimable byte totals), and `find_verified_by_blake3`.

Added `drivequilt_transfer::remove_redundant_copy` (live-verifying both the
target copy and at least one distinct online retained copy before deleting) and
`check_local_upload_duplicates` (streaming `BLAKE3` upload check). Wired both
into the desktop app via a dedicated **Duplicates** smart view
(`apps/desktop/src/views/duplicates.rs`) with backup-protection toggles,
two-step removal confirmation, and a **Duplicate Upload Warning** modal.

Remaining external/hardware items:
- **Tele2Drive / Telegram storage:** Not implemented. Telegram Bot API imposes
  50 MiB upload / 20 MiB download limits on the hosted API and is not a
  hierarchical filesystem; implementing a real adapter requires owner approval
  for an opt-in Bot API provider (and live bot credentials to test beyond mock
  HTTP).
- **Native OS drive mounting (WinFsp):** WinFsp is not installed on this machine
  (`C:\Program Files (x86)\WinFsp` absent), so no Windows drive mount was built
  or claimed.
- **Live cloud-provider verification (`DQ-011`):** Requires authorized live
  OAuth/WebDAV/S3 credentials from the project owner.
