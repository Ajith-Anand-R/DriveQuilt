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
- Google Drive uploads now use bounded resumable chunks; the original buffering finding was remediated under DQ-005. Live-account verification remains outstanding.

## Reviewed content-bound copy placement

`drivequilt_transfer::preview_copy_placement` reads the existing metadata content
identity registry and live provider metadata/capabilities. It reads no file content
and queues nothing. Destinations are exact filenames, with 1–32 distinct targets
per plan. Source stat must agree with previously verified metadata. Each target
must be absent, writable and inspectable, with an existing parent directory and
an explicit `create_no_replace` writer capability. Current local and memory
adapters provide this capability. Other adapters remain blocked for managed
placement until their conditional-create commit contract is implemented and tested.
Known pending journal bytes and all requested bytes for the same destination
account are compared with reported free space. Unknown quota, quota errors and
unknown-size queued jobs are disclosed; no capacity reservation is claimed.
Shared quotas are not added into a synthetic pooled capacity total.

`enqueue_copy_placement` requires a successful reviewed preview, repeats preflight,
checks source identity/digest/size and queues the whole batch in one SQLite writer
transaction. Failure queues none. Confirmation creates only `copy` jobs using
`overwrite=fail`; it never removes sources or other existing copies. Execution is
started separately through the ordinary transfer queue.

The journal's existing `routing_reason` stores
`overwrite=fail;source-blake3=<full-lowercase-hex>`. This is non-secret policy
metadata, not a resumable credential. The scheduler rejects malformed or duplicate
identity tags and any guarded operation other than a no-overwrite copy. It forces
verification even when the general verification preference is disabled.
`copy_between_providers_checked` hashes actual streaming bytes and compares them
with the selected content identity **before writer finish**. A changed stream,
length mismatch, read/write error or cancellation aborts the staged writer;
cleanup failures retain both error contexts. Destination bytes are then re-read
and verified through the existing transfer verifier before success is journaled.

A preview is a snapshot, not a quota reservation or a remote transaction. Provider
changes can still fail execution. Provider abort/commit guarantees differ; failures
are surfaced and source data is retained. New copies are not automatically added
to the content index in this slice; index and explicitly verify them to inspect
them through cached duplicate lookup. Hard-link/shared-reference resolution,
copy removal, moving, backup protection controls and deferred offline placement
remain separate work.

Local streaming `Fail`/`Skip` writers now close an owned OpenDAL stage inside the
hidden staging directory and create the final destination with a no-replace hard
link. A destination created while data streams is preserved and returns
`AlreadyExists`; no unsafe rename fallback is used. Unsupported filesystem links
fail safely. Overwrite remains an explicitly different policy. Staging-directory
validation and commit cleanup errors are surfaced. This fixes the local provider
writer race in addition to the earlier local-download race; it does not certify
generic cloud adapters' ordinary upload/copy paths against all concurrent writes.

## Retry & Backoff Policy

Legacy cross-provider moves capture source metadata before copy and revalidate
identity/version, full content digest and metadata after destination verification
is durably journaled, immediately before source deletion. Read/stat failures,
changes and cancellation stop removal and retain the destination. Successful
moves now incur an additional full source read. This is a bounded streaming
check, not atomic conditional deletion; a final check-to-delete race remains
tracked as DQ-029. Managed placement does not enable move/removal operations.

- **Retryable:** HTTP 408, 429, 500, 502, 503, 504; transient TCP resets/timeouts. Always honor `Retry-After` header first (critical for OneDrive & Dropbox!).
- **Non-retryable (pause/fail fast):** HTTP 401/403 (after single token refresh), 404 source missing, `InsufficientQuota`, path/validation errors, checksum mismatch.
- **Backoff:** Decorrelated exponential backoff with cap (e.g., 1s -> 2s -> 4s ... max 5 min) and explicit max retries.
