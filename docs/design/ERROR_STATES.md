# Error States & Empty States

Every error message answers three questions: **What happened?**, **Is my data safe?**, and **What can I do next?**

| State | Message Pattern | Action |
| --- | --- | --- |
| Account Offline / Unplugged | `"USB Backup (1 TB)" is disconnected. Showing cached index from <time>.` | `Retry` / `Inspect Offline` |
| Auth Expired | `"google-personal" needs sign-in again. Queued transfers are paused; no files were deleted.` | `Sign In Again` |
| Quota Exceeded | `Not enough space on "google-1" (320 MB free, 1.0 GB safety reserve). Transfer paused safely.` | `Choose Another Destination` |
| Rate Limited | `OneDrive asked Alpha Nexus to pause for 42 s. Resuming automatically.` | `Pause` / `Reduce Concurrency` |
| Integrity Mismatch | `Checksum mismatch after copy. Source file is untouched and bad temp file was removed.` | `Retry Transfer` / `View Details` |
| Unsupported Capability | `This HTTP source is read-only and does not support uploads.` | `Dismiss` |
| Empty Folder / Search | Helpful empty illustration/text with clear next step (upload, clear filters, connect account) | Primary CTA |
