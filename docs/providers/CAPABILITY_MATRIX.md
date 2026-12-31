# Provider Capability Matrix

**Managed copy placement:** the new `create_no_replace` writer capability is
implemented by local storage and the memory fixture. Other adapters currently
report false and are blocked by Manage Copies, even when ordinary writing is
available. Their conditional-create commits need implementation and contract
verification before this restriction can be removed. This is distinct from
native server-side copy support. Local filesystems without hard links fail safely.
S3, WebDAV, and SFTP legacy writer paths (plus S3 native copy and WebDAV
`COPY`/`MOVE`) now carry conditional-create options for `Fail`/`Skip`. Their
managed-copy capability remains false until endpoint-specific validation;
Dropbox, OneDrive, FTP, and Google Drive legacy conditional-create contracts
remain open.

Distinguishes **implemented DriveQuilt behavior** from **confirmed OpenDAL `0.60.0` availability / planned phases**.

| Provider | Backend | Auth | Read/Write | Server Copy | Range Read | Multipart/Resume | Quota API | Stable IDs | Status |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Memory (test) | OpenDAL `services-memory` | None | R/W | No (stream copy) | Yes | N/A | Unknown | No | **Implemented (Phase 1)** |
| Local / USB / HDD / SD | OpenDAL `services-fs` | OS perms | R/W | No (stream copy) | Yes | Atomic `.drivequilt-part-*` | Unknown (OS stat deferred) | No | **Implemented (Phase 1)** |
| Google Drive | Drive REST API v3 + `drivequilt_auth` | OAuth2 PKCE (`S256`) + OS keyring | R/W | Yes | Yes | Multipart yes / Resumable deferred | Yes (`about.get`, shared w/ Gmail/Photos) | **Yes** (`fileId`) | **Implemented (Phase 2; mock-verified, live BYO pending)** |
| Alpha Cloud (v7.0) | OpenDAL `services-webdav` (`/dav/`) | HTTP Basic / App Password + OS keyring | R/W | Server-dep. | Server-dep. (HTTP `206`) | No (std PUT) | Unknown | No | **Implemented (Phase 2; mock-verified, live pending)** |
| WebDAV | OpenDAL `services-webdav` | HTTP Basic + OS keyring | R/W | Server-dep. | Server-dep. | No (std PUT) | Unknown (`RFC 4331` deferred) | No | **Implemented (Phase 2; mock-verified)** |
| OneDrive | `services-onedrive` | OAuth2 PKCE | R/W | Yes (async) | Yes | Upload session | Yes (Graph) | Yes | Planned (Phase 8) |
| Dropbox | `services-dropbox` | OAuth2 PKCE | R/W | Yes | Yes | Upload session | Yes (API) | Yes (`id:`) | Planned (Phase 8) |
| S3 / R2 / B2 | OpenDAL `services-s3` | Access key | R/W | Yes | Yes | Multipart | No fixed quota; no fake capacity | No (key path / ETag) | **Implemented; mock-verified, live pending; conditional-create requests added, managed placement blocked** |
| SFTP | `services-sftp` | SSH key / pwd | R/W | No (stream) | Yes | Offset write | Opt. ext. | No | Planned (Phase 8) |
| SMB | Custom adapter | NTLM/Kerberos | R/W | Server-dep. | Yes | No | Yes (share) | No | Planned (Phase 8) |
| HTTP | `services-http` | None / Header | **Read-only** | No | Server-dep. | No | No | No | Planned (Phase 8) |
| FTP | `services-ftp` | Plain/FTPS | R/W | No | Server-dep. | Offset opt. | No | No | Planned (Phase 8, warn) |
| Box / MEGA / pCloud | Custom / eval | OAuth / E2EE | Planned | TBD | TBD | TBD | TBD | TBD | Planned (Phase 11+) |
| Azure Blob / GCS | `services-azblob` / `gcs` | Key / OAuth | Planned | Yes | Yes | Multipart | No (billing) | No | Planned (Phase 11+) |

*Runtime capabilities are returned honestly by `StorageProvider::descriptor().capabilities` and verified by `drivequilt_testkit` contract tests and `axum` mock integration tests.*

> **Why Google Drive uses a thin Drive REST API v3 client alongside OpenDAL:** `OpenDAL 0.60.0`'s `services-gdrive` accepts static tokens and does not expose `about.get` shared-quota metadata, `drive.file` duplicate-name disambiguation, Google Workspace `VirtualDocument` classification, safe `trashed = true` soft-deletion, or single-flight OS-keyring token refresh coordination.
