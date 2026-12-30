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
