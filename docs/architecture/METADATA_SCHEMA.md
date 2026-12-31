# Metadata Database Schema

## Implemented content identity registry (migration 0004)

`content_identities` stores one BLAKE3 digest and byte size per verified content
identity (`UNIQUE(algorithm, digest, size_bytes)`). `entry_content` maps indexed
entry IDs to that identity with `verified_at` and an optional provider version
marker. Its reverse `(content_id, entry_id)` index supports cached copy lookup.
Existing checksum fields are not backfilled into this registry: their historical
provenance may be incomplete or only a partial fingerprint.

An explicit full-file verification streams through the existing storage facade,
counts bytes, compares before/after file identity, modification time, size and
ETag, and atomically commits on the existing single-writer thread only if the
indexed snapshot has not changed. Cancellation and read errors cannot commit
new evidence. A detected live content change clears the previous relationship.
Metadata updates invalidate the relationship on changed path, native identity,
kind, size, modification time, or checksum, and on unknown size/time. Deletes
cascade from entries. Account health changes retain offline evidence.

The cached query uses one read transaction, contacts no providers, excludes
trash and non-regular entries, and returns bounded lists of known copies and
unverified same-size candidates. A known copy means **previously verified**;
it does not assert current connectivity or current equality. Provider checksums,
partial fingerprints and equal names are not promoted to verified content.
This first slice does not count physical bytes reclaimable from hard links or
shared references and does not offer deletion. Later copy management must resolve
physical aliases and protected backup policies before destructive operations.

The core schema sketch below is the historical Phase 3 design; shipped migrations
under `crates/drivequilt_metadata/migrations/` are authoritative.

## Engine Choice

**SQLite via `rusqlite` (`0.44.0`, `bundled-full`)** with WAL journal mode, `synchronous = NORMAL`, foreign keys enabled (`PRAGMA foreign_keys = ON`), and versioned forward-only migrations stored in `schema_migrations`.

## Core Tables (Planned — Phase 3)

```sql
-- Connected accounts (zero secrets stored here; tokens live in OS keyring)
CREATE TABLE accounts (
    id              TEXT PRIMARY KEY,          -- UUIDv7
    provider_kind   TEXT NOT NULL,             -- 'local_fs', 'gdrive', 'alpha_cloud', ...
    label           TEXT NOT NULL UNIQUE,      -- User-chosen slug e.g. 'google-personal'
    display_name    TEXT NOT NULL,
    root_locator    TEXT NOT NULL,             -- Local path / drive ID / endpoint URL
    volume_uuid     TEXT,                      -- Removable disk identity tracking
    capabilities    TEXT NOT NULL,             -- JSON snapshot of ProviderCapabilities
    quota_total     INTEGER,                   -- Nullable if provider hides quota
    quota_used      INTEGER,
    quota_shared    INTEGER NOT NULL DEFAULT 0,-- 1 if shared (e.g. Google Gmail+Photos+Drive)
    health_state    TEXT NOT NULL,             -- 'online','offline','needs_reauth','degraded'
    priority        INTEGER NOT NULL DEFAULT 0,
    last_sync_at    INTEGER,                   -- Unix epoch ms
    change_cursor   TEXT,                      -- Provider delta token
    created_at      INTEGER NOT NULL
);

-- Indexed file & directory metadata
CREATE TABLE entries (
    id              INTEGER PRIMARY KEY,
    account_id      TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    native_id       TEXT,                      -- Immutable provider ID (e.g. Google Drive)
    parent_key      TEXT NOT NULL,             -- Normalized parent path or parent native_id
    name            TEXT NOT NULL,             -- Display filename
    name_folded     TEXT NOT NULL,             -- Case-folded name for fast lookups
    logical_path    TEXT NOT NULL,
    entry_kind      TEXT NOT NULL,             -- 'file','dir','virtual_doc','symlink'
    size_bytes      INTEGER,
    mime_type       TEXT,
    extension       TEXT,
    modified_at     INTEGER,
    checksum_kind   TEXT,                      -- 'blake3','sha256','md5','etag'
    checksum_value  TEXT,
    is_trashed      INTEGER NOT NULL DEFAULT 0,
    is_shared       INTEGER NOT NULL DEFAULT 0,
    indexed_at      INTEGER NOT NULL,
    UNIQUE(account_id, native_id),
    UNIQUE(account_id, logical_path)           -- Used when native_id IS NULL
);

-- Logical pool mappings & Protection Mode replicas
CREATE TABLE pool_entries (
    pool_id         TEXT NOT NULL,
    pool_path       TEXT NOT NULL,
    entry_id        INTEGER NOT NULL REFERENCES entries(id) ON DELETE RESTRICT,
    replica_role    TEXT NOT NULL,             -- 'primary','replica'
    verified_at     INTEGER,
    PRIMARY KEY (pool_id, pool_path, entry_id)
);

-- Durable transfer journal
CREATE TABLE transfer_jobs (
    id              TEXT PRIMARY KEY,          -- UUIDv7
    op_kind         TEXT NOT NULL,             -- 'copy','move','upload','download','replicate'
    state           TEXT NOT NULL,             -- 'queued','running','paused','verifying','completed','failed','cancelled'
    src_account_id  TEXT,
    src_locator     TEXT NOT NULL,
    dst_account_id  TEXT,
    dst_locator     TEXT NOT NULL,
    total_bytes     INTEGER,
    transferred_bytes INTEGER NOT NULL DEFAULT 0,
    resume_token    TEXT,                      -- Encrypted/opaque session URI ref if non-secret, else keyring ref
    expected_hash   TEXT,
    error_message   TEXT,
    retry_count     INTEGER NOT NULL DEFAULT 0,
    next_retry_at   INTEGER,
    routing_reason  TEXT,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);

-- Full-text search index (Phase 3 baseline)
CREATE VIRTUAL TABLE entries_fts USING fts5(
    name,
    logical_path,
    extension,
    content='entries',
    content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);
```

## Indexes for 1M+ Records

- `idx_entries_account_parent ON entries(account_id, parent_key, is_trashed)` — instant folder listing.
- `idx_entries_size ON entries(size_bytes)` — zero-network duplicate candidate grouping.
- `idx_entries_ext ON entries(extension, modified_at DESC)` — category & analytics filters.
- `idx_entries_checksum ON entries(checksum_kind, checksum_value) WHERE checksum_value IS NOT NULL`.
- `idx_transfer_state ON transfer_jobs(state, next_retry_at)`.

## Note on SQLite `UNIQUE` with Nullable Columns
In SQLite, multiple `NULL` values are treated as distinct in `UNIQUE(account_id, native_id)`, so Phase 3 migrations must enforce partial unique indexes (`WHERE native_id IS NOT NULL` and `WHERE native_id IS NULL`) to guarantee strict uniqueness!

## Recovery Principle

The metadata DB is rebuildable from connected providers for ordinary files. Pool manifests and encrypted file manifests should also be exported as small portable sidecar JSON manifests on target storage so local DB corruption is never catastrophic.
