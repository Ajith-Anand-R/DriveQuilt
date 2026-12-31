# Provider Interface

## Implemented writer commit capability

`ProviderCapabilities::create_no_replace` states that a streaming writer can
commit new content without replacing a destination created concurrently.
It defaults to `false` when absent from older serialized capability snapshots.
It is separate from `write`, `stat` and native `copy`: basic write support alone
does not prove atomic create-if-absent behavior. Managed content-bound placement
requires this flag at both preview and actual execution.

The local adapter implements an OpenDAL stage plus atomic hard-link commit for
`Fail`/`Skip`, revalidates containment before commit, and reports cleanup failures.
An unsupported filesystem fails safely; it must never fall back to a replacing
rename. The memory fixture serializes mutation for its writer lifetime. Other
adapters currently leave the flag false; enabling it requires adapter-specific
conditional-create implementation and contract tests, not just an upstream
capability flag. Generic legacy transfer paths have separate verification limits.

The S3, WebDAV, and SFTP adapters now send explicit conditional-create options
for legacy streaming writers with `Fail`/`Skip` (plus S3 native copy and WebDAV
RFC 4918 `COPY`/`MOVE` with `Overwrite: F`, bypassing OpenDAL's hardcoded
`Overwrite: T` on `webdav_copy`). Their `create_no_replace` flags remain false
pending endpoint-specific validation; protocol mock coverage is not live cloud
certification. Generic OpenDAL writers attempt abort after failed close and
surface cleanup errors with the primary commit error. See the
[S3 contract details](../providers/S3_COMPATIBLE.md) and
[WebDAV notes](../providers/WEBDAV.md).

DriveQuilt exposes a capability-based `StorageProvider` abstraction in `drivequilt_storage`, wrapping Apache OpenDAL (`0.60.0`) with DriveQuilt domain semantics.

## Capability Descriptor

Rather than assuming POSIX semantics everywhere, every provider publishes a `ProviderCapabilities` struct queried dynamically from OpenDAL (`op.info().capability()`) plus adapter-level overrides:

| Capability | Meaning | Fallback When Unsupported |
| --- | --- | --- |
| `read` | Full or streamed object read | Fatal / read-only unsupported |
| `write` | Create/overwrite file | Mark account read-only (e.g., `http`) |
| `list` | Directory/prefix listing | Single-item stat only |
| `delete` | Permanent delete | Surface `UnsupportedCapability` |
| `rename` | Native move/rename within account | Copy + verify + delete only if explicit |
| `copy` | Server-side copy within account | Stream read -> write via transfer engine |
| `range_read` | Byte-range reads for streaming/resume | Full sequential read (disable seek) |
| `multipart_upload` | Chunked upload for large files | Single-shot upload with provider size limit |
| `resumable_upload` | Durable pause/resume upload sessions | Restart upload from byte 0 on drop |
| `quota_reporting` | Total/used/free bytes + shared-quota flag | Display `Quota unavailable` honestly |
| `change_notifications` | Delta/changes cursor API (e.g., Drive Changes) | Periodic incremental scan |
| `file_versioning` | Historical object revisions | Disable version restore UI |
| `trash_recovery` | Soft delete / restore from trash | Prompt extra confirmation on delete |
| `auth_refresh` | Automatic OAuth token renewal | Prompt user re-authentication |
| `checksums` | Server-reported strong hashes (SHA-256, MD5, etc.) | Compute BLAKE3 locally during stream |
| `stable_file_ids` | Immutable IDs independent of path (Google Drive) | Key metadata by normalized `(account_id, path)` |

## Why OpenDAL Alone Is Not Enough

OpenDAL provides outstanding uniform byte I/O and 50+ backends, **but** a consumer storage manager also needs:
- Quota/shared-usage inspection (e.g., Google Drive `about.get` showing Gmail + Photos + Drive)
- Google Drive duplicate-name / immutable `fileId` / Google Docs native MIME export awareness
- Multi-account credential isolation & coordinated token refresh
- Resumable upload session URI persistence across app restarts

Therefore, `StorageProvider` wraps OpenDAL `Operator` for data-plane operations and allows small, well-scoped provider extensions for control-plane metadata (quota, changes cursor, native IDs).

## Normalized Entry Model

Every listed entry maps to `ProviderEntry`:
- `account_id`: UUID referencing the connected account
- `native_id`: Optional immutable provider ID (e.g., Google Drive file ID)
- `display_name`: Raw provider filename (untreated as OS path until sanitized)
- `logical_path`: Normalized virtual path within the account
- `kind`: `File | Directory | VirtualDocument | Symlink`
- `size_bytes`: `Option<u64>` (Google Docs native files may have no raw byte size)
- `modified_at`: `Option<OffsetDateTime>`
- `checksum`: Optional typed digest (`Md5`, `Sha1`, `Sha256`, `Blake3`, `ETag`)
- `trashed`: `bool`
