# Data Integrity Guarantees

1. **Streaming Checksums:** Compute `BLAKE3` on every copied/uploaded byte stream when moving across providers or verifying replicas. Also cross-check provider-reported `SHA-256` / `MD5` / `size` where available.
2. **Write-Then-Verify-Then-Commit:**
   - Local writes write to a sibling `.part` temporary file, flush/fsync, verify size/hash, and atomically rename into place.
   - Remote writes verify returned metadata (`size_bytes` + checksum if exposed) before marking journal `completed`.
3. **Move Safety Invariant:** Source deletion is strictly forbidden until destination verification is durably committed in SQLite.
4. **Duplicate Detection Safety:** Size match narrows candidates only; content equality requires matching strong hash (`BLAKE3` or verified `SHA-256`) before labeling files "Exact Duplicate."
5. **Bit-Rot / Replica Audits (Protection Mode):** Optional scheduled verification re-reads replicas and alerts on any checksum mismatch or missing remote object.
6. **Corruption Response:** On mismatch, quarantine/delete invalid `.part` artifact, keep source untouched, log diagnostic event, and surface clear user alert.

## Cached checksum freshness

Metadata upserts treat checksum algorithm and value as an indivisible pair.
Incomplete or empty pairs fail before any part of the batch is written. A
metadata-only rescan preserves an existing checksum only for regular files with
equal, known size and modification time. A changed kind, changed size/time, or
unknown size/time clears both fields. A supplied complete pair replaces both.
Unchanged metadata is a cache hint, not proof of current byte equality: edits
that preserve size and timestamp still require explicit content verification.

## Reviewed additional copies

Manage Copies currently creates additional copies only. A full content digest
from prior explicit verification is persisted as a source precondition in each
durable job. Streaming bytes must match it before the destination writer commits;
the completed destination is then re-read and verified. Length mismatch and
cleanup errors are explicit failures. Confirmation rechecks metadata/conflicts
and atomically queues the complete plan; previews never mutate user files.

Destinations must expose `create_no_replace`. Local `Fail`/`Skip` streaming writes
use an owned OpenDAL stage and atomic no-replace hard-link commit, preserving a
target created during the operation. Other adapters remain excluded from managed
placement until their commit guarantees are tested. This is not certification of
all legacy cloud writes. No duplicate cleanup, source deletion, backup removal or
storage reclamation is performed by these APIs.

S3 legacy `Fail`/`Skip` streaming writes and native copies now request
create-if-absent at the actual server commit, including multipart completion.
No failed condition is retried as an unconditional overwrite. Failed OpenDAL
writer close attempts abort; an abort error is reported alongside the commit
error and may leave an incomplete remote session. The S3 managed-placement flag
remains disabled pending endpoint-specific validation. Mock contracts do not
establish that arbitrary compatible endpoints honor conditional headers.

## Legacy move source revalidation

The transfer scheduler captures source metadata before copying. After destination
verification and durable `verifying` journal persistence, it checks the original
path, kind, size, modification time, file ID and ETag, re-reads the entire source
with BLAKE3, and checks metadata again. A changed source, failed read/stat or
cancellation prevents source deletion. The verified destination is retained.
Even an edit preserving size and timestamp must pass the fresh content check.

This adds one full source read to a successful cross-provider move. It narrows
the concurrent-edit window but does not provide an atomic compare-and-delete:
another process can still modify or replace the source after the final check.
Provider-specific conditional deletion or a recoverable retention design remains
necessary before certifying concurrent-edit safety. Managed placement remains
copy-only, and no automated duplicate removal is enabled.
