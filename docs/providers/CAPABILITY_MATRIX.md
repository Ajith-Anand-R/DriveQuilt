# Provider Capability Matrix

Distinguishes **confirmed OpenDAL `0.60.0` support / API facts** from **planned Alpha Nexus integration phase**.

| Provider | OpenDAL 0.60 | Auth | Read/Write | Server Copy | Range Read | Multipart/Resume | Quota API | Stable IDs | Planned Phase |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Memory (test) | `services-memory` | None | R/W | Yes | Yes | N/A | Simulated | No | Phase 1 |
| Local / USB / HDD / SD | `services-fs` | OS perms | R/W | No (copy local) | Yes | Atomic `.part` | OS statvfs/disk | Partial (inode/vol) | Phase 1 |
| Google Drive | `services-gdrive` | OAuth2 PKCE | R/W | Yes | Yes | Resumable session | Yes (shared w/ Gmail/Photos) | **Yes** (`fileId`) | Phase 2 |
| Alpha Cloud | Custom / WebDAV | Per spec | R/W | TBD | TBD | TBD | TBD | TBD | Phase 2 |
| OneDrive | `services-onedrive` | OAuth2 PKCE | R/W | Yes (async) | Yes | Upload session | Yes (Graph) | Yes | Phase 8 |
| Dropbox | `services-dropbox` | OAuth2 PKCE | R/W | Yes | Yes | Upload session | Yes (API) | Yes (`id:`) | Phase 8 |
| S3 / R2 / B2 | `services-s3` / `services-b2` | Access key | R/W | Yes | Yes | Multipart | Provider-specific / No | No (key path) | Phase 8 |
| WebDAV | `services-webdav` | Basic / Bearer | R/W | Server-dep. | Server-dep. | No (std) | RFC 4331 opt. | No | Phase 8 |
| SFTP | `services-sftp` | SSH key / pwd | R/W | No (stream) | Yes | Offset write | Opt. ext. | No | Phase 8 |
| SMB | Custom adapter | NTLM/Kerberos | R/W | Server-dep. | Yes | No | Yes (share) | No | Phase 8 |
| HTTP | `services-http` | None / Header | **Read-only** | No | Server-dep. | No | No | No | Phase 8 |
| FTP | `services-ftp` | Plain/FTPS | R/W | No | Server-dep. | Offset opt. | No | No | Phase 8 (warn) |
| Box / MEGA / pCloud | Custom / eval | OAuth / E2EE | Planned | TBD | TBD | TBD | TBD | TBD | Phase 11+ |
| Azure Blob / GCS | `services-azblob` / `gcs` | Key / OAuth | Planned | Yes | Yes | Multipart | No (billing) | No | Phase 11+ |

*OpenDAL flags confirm backend availability; exact runtime capabilities are queried dynamically via `op.info().capability()` and verified by contract tests in each implementation phase.*
