# Large File Handling

- **Zero Whole-File Buffering:** Never load full file contents into `Vec<u8>` or `String`.
- **Fixed-Size Streaming Chunks:** Stream in 1–8 MiB chunks tuned per provider (e.g., 5–16 MiB multipart parts for S3; 8–10 MiB resumable chunks aligned to 256 KiB multiples for Google Drive!).
- **64-Bit Sizes Everywhere:** Always use `u64` (never `usize` or `u32`) for file sizes, offsets, and quotas so 4 GiB+ files behave identically on 32-bit and 64-bit targets.
- **Disk Space Pre-Flight:** Check destination free disk space before staging large local downloads (`.part` files).
- **Provider File-Size Ceilings:** Enforce known provider maximums (e.g., S3 single-PUT 5 GiB vs multipart 5 TiB) during Storage Router pre-flight checks.
