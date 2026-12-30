# Network Optimization

- **Connection Pooling:** Reuse `reqwest::Client` instances per provider/account (HTTP/2 multiplexing + TLS session reuse).
- **Server-Side Copy:** Prefer native API copy within the same account/provider instead of downloading and re-uploading bytes.
- **Adaptive Rate Limiting:** Per-account concurrency caps + honor `Retry-After` headers strictly (prevents wasted retry traffic that worsens Dropbox/OneDrive throttling).
- **Incremental Listing:** Use delta/change cursors (e.g., Google Drive `changes.list`, OneDrive `delta`) instead of full recursive directory walks.
- **Streaming & Partial Reads:** Never fetch entire multi-GB files for previews, headers, or metadata checks.
- **Compression:** Enable HTTP response compression for JSON/XML metadata listings; avoid double-compressing already compressed media/archives.
