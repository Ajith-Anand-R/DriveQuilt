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

The supplied product requirements are broader than the existing alpha. Next:
copy placement previews through the existing metadata and transfer engines.
Further work includes storage tree
navigation, safe copy placement execution, incremental indexing, bounded and
resumable verification, analytics, and acceptance testing. Each implemented slice
must document its actual behavior and limitations rather than imply the entire
product is complete.

Current slice limitations: lists show the first 50 locations (API cap 100), with
truncation flags; paging is not implemented. Physical alias/hard-link/shared-file
resolution, provider-checksum provenance, backup protection in this panel, copy
placement operations, stale/version reconciliation after offline edits, durable
verification resume/bandwidth scheduling and bulk verification remain incomplete.
No source content is deleted or moved by the new APIs. Live cloud assurance,
cross-platform packaging and production release certification remain external
gates. No new third-party production code or dependency was adopted; cloned
references and reuse decisions are recorded in
[repository research](../engineering/EXPLORER_REPOSITORY_RESEARCH.md).
