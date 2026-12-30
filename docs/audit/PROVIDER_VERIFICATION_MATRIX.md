# Provider verification matrix

“Mock” means a controlled local fixture; it is not a live service test. Provider capabilities must be checked at runtime before invoking optional operations.

| Provider | Construction / app routing | Operation evidence | Live status |
| --- | --- | --- | --- |
| Local filesystem | CLI and desktop | Temp-directory contract/regression and CLI tests | Local fixture only |
| Memory | Test-only | Shared contract fixtures | Not an end-user account |
| Google Drive | CLI and desktop account flow | `cloud_mock_tests.rs`: pagination, duplicates, virtual docs, quota, rate limit, OAuth refresh and transfers; unsafe overwrite/cross-folder rename rejection | No controlled live account this pass; existing-target overwrite and cross-folder rename unsupported |
| WebDAV | CLI and desktop setup | `cloud_mock_tests.rs` mock server | No controlled live server this pass |
| Alpha Cloud | WebDAV `/dav/` configuration | WebDAV mock coverage only | No live Alpha Cloud verification |
| S3 compatible / B2 S3 | CLI configuration/adapter | `phase8_mock_tests.rs`: mock CRUD, quota, conflicts and safe rejection of unsupported rename | No live endpoint this pass |
| OneDrive / Dropbox | CLI configuration/adapter | Constructor and managed-auth behavior tests | No live account or full CRUD contract this pass |
| SFTP | CLI configuration/adapter | Configuration, auth and host-key defaults tested | No controlled SFTP operation test this pass |
| FTP | CLI configuration/adapter | Plaintext opt-in and unsupported operation tests | No controlled FTP operation test this pass |
| HTTP read-only | CLI configuration/adapter | Mock stat/read/range and mutation rejection | No external endpoint test this pass |
| SMB | No adapter | None | Unsupported |

Credentials or personal cloud data were not used. Missing live coverage remains a release gate for any provider advertised as production-ready.
