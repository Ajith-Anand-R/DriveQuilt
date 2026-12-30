# Provider Overview

DriveQuilt organizes storage providers into four categories unified behind `drivequilt_storage` and Apache OpenDAL (`0.60.0`):

1. **Consumer Cloud Storage:** Google Drive (multi-account), Microsoft OneDrive, Dropbox, Box (future), MEGA (future), pCloud (future).
2. **Personal Storage:** Alpha Cloud (optional first-party integration), local folders, external HDDs, USB drives, SD cards, NAS devices, Android personal servers (via WebDAV/SFTP/Alpha Cloud).
3. **Professional / Developer Object Storage:** Amazon S3, Cloudflare R2, Backblaze B2, Azure Blob Storage, Google Cloud Storage.
4. **Standard Network Protocols:** WebDAV, SFTP, SMB, HTTP (read-only), FTP (explicitly discouraged plaintext warning).

## OpenDAL 0.60.0 Feature Coverage (Verified 2026-12-30)
Confirmed built-in Cargo features in `opendal 0.60.0`:
- `services-memory`, `services-fs`, `services-gdrive`, `services-onedrive`, `services-dropbox`, `services-s3`, `services-gcs`, `services-gcs-grpc`, `services-gcs-s3`, `services-azblob`, `services-azdls`, `services-b2`, `services-b2-s3`, `services-webdav`, `services-sftp`, `services-ftp`, `services-http`.
- **Not built into OpenDAL 0.60.0:** `SMB`, `Box`, `MEGA`, `pCloud`, `Alpha Cloud` (custom adapters required later where official APIs allow).

## Policy Compliance
- No Gmail attachment storage hacks.
- No scraping private/undocumented vendor web endpoints.
- Official APIs and documented authentication flows only.
