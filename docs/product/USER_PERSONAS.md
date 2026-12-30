# User Personas

## 1. Everyday Multi-Cloud Consumer ("Priya")
- **Context:** Student/young professional juggling 3–4 free Google accounts, a 5 GB OneDrive account, a 2 GB Dropbox account, and a 1 TB external HDD.
- **Pain:** Loses track of where photos/assignments live; hits "storage full" warnings; hates paying for SaaS aggregators or learning CLI flags.
- **Goals:** Connect accounts via a simple wizard, search globally, copy files between clouds visually, and see real free space.

## 2. Self-Hosting Enthusiast ("Arjun")
- **Context:** Runs Alpha Cloud / Nextcloud / TrueNAS on home hardware plus offsite S3/B2 backups.
- **Pain:** Needs one fast desktop app that bridges LAN shares (SMB/WebDAV/SFTP), personal servers, and offsite cloud buckets with client-side encryption.
- **Goals:** Protection Mode replication across local + cloud, checksum verification, offline catalog of disconnected external drives.

## 3. Developer & Power User ("Maya")
- **Context:** Uses S3, Cloudflare R2, Backblaze B2, and local repos across Windows/WSL/Linux.
- **Pain:** Switching between web consoles, `aws s3`, and `rclone` commands slows down workflows; wants deterministic scripting and low RAM usage.
- **Goals:** Clean CLI with JSON output, configurable concurrency, resumeable transfers, zero background bloat, and inspectable open-source code.

## 4. Freelancer / Small Studio ("David")
- **Context:** Archives large media projects across external disks, Google Drive, and B2.
- **Pain:** Duplicate assets waste terabytes; interrupted 20 GB uploads force restarts; accidental deletions are catastrophic.
- **Goals:** Duplicate finder, resumable transfers, integrity verification, non-destructive moves, and readable transfer history.
