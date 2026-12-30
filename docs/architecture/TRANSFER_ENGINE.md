# Transfer Engine

## Pipeline Diagram

```mermaid
flowchart LR
    Q["SQLite Durable Queue (transfer_jobs)"]
    SCH["Tokio Scheduler (Global + Per-Account Permits)"]
    LIM["Rate Limiter & Backoff"]
    RD["Provider Reader Stream (bounded chunk)"]
    HASH["Incremental BLAKE3 Hasher"]
    ENC["Optional Encryptor (Phase 9)"]
    WR["Provider Writer / Multipart / Staging"]
    VER["Integrity Verifier (Size + Checksum)"]
    DEL["Source Delete (move only, post-verify)"]

    Q --> SCH --> LIM --> RD --> HASH --> ENC --> WR --> VER
    VER -->|Verified OK| Q
    VER -->|Move only| DEL
```

## Core Guarantees

1. **Bounded Memory:** Stream in fixed chunks (e.g., 1–8 MiB tunable per provider; never `read_to_end` on files). Backpressure propagates via bounded channels (`tokio::sync::mpsc::channel`).
2. **Non-Destructive Moves:** For cross-provider moves, source deletion is strictly gated behind durable destination verification and journal commit.
3. **No Silent Overwrites:** Conflict policy defaults to `Prompt` / `Skip` / `Rename` unless user explicitly selects `Overwrite`.
4. **Resumability:** Where provider supports multipart/resumable uploads (Google Drive resumable session, S3 multipart, OneDrive upload session), persist session state and committed part offsets.
5. **Cancellation Safety:** Every job carries a `CancellationToken`. Cancelling aborts streaming cleanly, aborts incomplete multipart sessions where supported, removes local `.part` files, and marks job `cancelled`.
6. **Configurable Concurrency:** Separate limits for global active transfers, per-provider concurrent requests, and small-file vs large-file lanes to avoid head-of-line blocking.

## Verified implementation limits

- Transfer state notifications and completed counts follow successful SQLite journal updates. A journal update failure now stops queue dispatch, waits for active workers, and returns an error; restart recovery handles jobs left nonterminal.
- Local download replacement commits the verified staging file with one rename. If the OS rejects replacement, the previous destination remains and the transfer fails. On Windows, replacement of a file held open by another process can fail.
- Google Drive upload currently buffers the complete file before a multipart request. Large Google Drive uploads therefore do not meet the bounded-memory goal and require a resumable streaming implementation before release.

## Retry & Backoff Policy

- **Retryable:** HTTP 408, 429, 500, 502, 503, 504; transient TCP resets/timeouts. Always honor `Retry-After` header first (critical for OneDrive & Dropbox!).
- **Non-retryable (pause/fail fast):** HTTP 401/403 (after single token refresh), 404 source missing, `InsufficientQuota`, path/validation errors, checksum mismatch.
- **Backoff:** Decorrelated exponential backoff with cap (e.g., 1s -> 2s -> 4s ... max 5 min) and explicit max retries.
