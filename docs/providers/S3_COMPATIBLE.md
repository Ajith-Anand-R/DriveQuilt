# S3-Compatible Provider Design (Phase 8)

Covers **Amazon S3**, **Cloudflare R2**, **Backblaze B2**, **MinIO**, and other S3-API compatible object stores.

## Integration Strategy
- Backend: Apache OpenDAL `services-s3` (and `services-b2` / `services-b2-s3` where native B2 features add value).
- Strongest capability set in OpenDAL: server-side copy, multipart upload, range reads, presigned URLs, conditional headers (`If-Match` / `If-None-Match`), and object versioning.

## Provider Differences
- **Virtual Directories:** Object stores have flat keys + `/` delimiter prefixes; empty folders require marker semantics or virtual UI representation.
- **Quotas:** S3/R2/B2 buckets generally do not expose fixed capacity quotas via API — display `Pay-as-you-go / bucket usage` instead of fake free-space numbers.
- **Credentials:** Encourage bucket/prefix-scoped IAM access keys stored in OS vault.
- **Cost Awareness:** Respect egress/Class A/Class B request costs (avoid redundant full-bucket listings; prefer incremental sync).

## Implemented conditional commits (2026-12-31)

The adapter now passes OpenDAL `if_not_exists(true)` for streaming writers and
native copies using `Fail` or `Skip`. Explicit `Overwrite` omits this condition.
The preliminary existence check is only an early conflict check: the server must
also enforce `If-None-Match: *` on the actual PutObject, CopyObject or
CompleteMultipartUpload commit. A racing target is an error, never an implicit
overwrite or an unconditional retry. An already-existing `Skip` native copy
returns its existing metadata; streaming writer creation reports `AlreadyExists`
because its handle cannot represent a skipped transfer.

The pinned OpenDAL 0.60.0 S3 backend sets the condition at one-shot PUT and
multipart completion, including multipart native copy. This matches the
[AWS conditional write contract](https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-writes.html)
and [multipart completion API](https://docs.aws.amazon.com/AmazonS3/latest/API/API_CompleteMultipartUpload.html).
The generic writer wrapper now attempts upload abort after a failed close and
preserves both commit and cleanup errors when abort fails. A failed abort can
leave an incomplete remote upload; it is reported, not silently cleaned up.

Loopback contracts exercise 1 KiB PUT and 12 MiB multipart streams, successful
commits, targets created at commit, `Fail`/`Skip`/`Overwrite`, native copy races,
412/409 responses, explicit abort, and abort failure. They assert that the racing
object survives and failed multipart sessions are aborted when cleanup succeeds.
These are protocol fixtures, not tests of real AWS, R2, B2 or arbitrary endpoints.
`create_no_replace` remains **false** for this adapter pending endpoint-specific
rollout/validation. Managed placement remains blocked; no cloud guarantee is
inferred from generic S3 compatibility. Other adapters' legacy conditional commit
contracts and legacy move conditional removal remain separate open work.
