-- Alpha Nexus Metadata Schema — Migration 0001 (Phase 3)
-- Finalized engine: SQLite (bundled-full) + WAL + FTS5.
-- Zero credentials or tokens are ever stored in this database.

CREATE TABLE IF NOT EXISTS accounts (
    id              TEXT PRIMARY KEY,          -- UUIDv7 or stable provider slug binding
    provider_kind   TEXT NOT NULL,             -- 'local_fs', 'google_drive', 'webdav', 'alpha_cloud', 'memory'
    label           TEXT NOT NULL UNIQUE,      -- User-chosen ProviderId slug e.g. 'personal'
    display_name    TEXT NOT NULL,
    root_locator    TEXT NOT NULL,             -- Non-secret path / drive ID / endpoint URL
    volume_uuid     TEXT,                      -- Removable disk identity tracking
    capabilities    TEXT NOT NULL,             -- JSON snapshot of ProviderCapabilities
    quota_total     INTEGER,                   -- Nullable when unknown/unlimited
    quota_used      INTEGER,
    quota_shared    INTEGER NOT NULL DEFAULT 0,-- 1 if shared (e.g. Google Gmail+Photos+Drive)
    health_state    TEXT NOT NULL,             -- 'healthy','offline','needs_reauth','degraded','unavailable'
    priority        INTEGER NOT NULL DEFAULT 0,
    last_sync_at    INTEGER,                   -- Unix epoch ms
    change_cursor   TEXT,                      -- Provider delta token (non-secret)
    created_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS entries (
    id              INTEGER PRIMARY KEY,
    account_id      TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    native_id       TEXT,                      -- Immutable provider ID (e.g. Google Drive fileId)
    parent_key      TEXT NOT NULL,             -- Normalized parent path ('/' for root children)
    name            TEXT NOT NULL,             -- Display filename
    name_folded     TEXT NOT NULL,             -- Lowercase folded name for case-insensitive lookup
    logical_path    TEXT NOT NULL,             -- Provider-relative normalized path (e.g. '/docs/a.pdf')
    entry_kind      TEXT NOT NULL,             -- 'file','dir','virtual_doc','symlink'
    size_bytes      INTEGER,
    mime_type       TEXT,
    extension       TEXT,                      -- Lowercase extension without leading dot
    modified_at     INTEGER,                   -- Unix epoch ms
    checksum_kind   TEXT,                      -- 'blake3','blake3-partial','sha256','md5','etag'
    checksum_value  TEXT,
    is_trashed      INTEGER NOT NULL DEFAULT 0,
    is_shared       INTEGER NOT NULL DEFAULT 0,
    indexed_at      INTEGER NOT NULL
);

-- Strict uniqueness handling SQLite's distinct-NULL behavior.
CREATE UNIQUE INDEX IF NOT EXISTS idx_entries_account_native_id
    ON entries(account_id, native_id) WHERE native_id IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS idx_entries_account_logical_path
    ON entries(account_id, logical_path) WHERE native_id IS NULL;

-- Query & analytics indexes tuned for 1M+ records.
CREATE INDEX IF NOT EXISTS idx_entries_account_parent
    ON entries(account_id, parent_key, is_trashed);
CREATE INDEX IF NOT EXISTS idx_entries_name_folded
    ON entries(name_folded);
CREATE INDEX IF NOT EXISTS idx_entries_size
    ON entries(size_bytes) WHERE entry_kind = 'file' AND size_bytes IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_entries_ext_mod
    ON entries(extension, modified_at DESC) WHERE extension IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_entries_checksum
    ON entries(checksum_kind, checksum_value) WHERE checksum_value IS NOT NULL;

-- Logical pool mappings & Protection Mode replicas (prep for Phase 6).
CREATE TABLE IF NOT EXISTS pool_entries (
    pool_id         TEXT NOT NULL,
    pool_path       TEXT NOT NULL,
    entry_id        INTEGER NOT NULL REFERENCES entries(id) ON DELETE RESTRICT,
    replica_role    TEXT NOT NULL,             -- 'primary','replica'
    verified_at     INTEGER,
    PRIMARY KEY (pool_id, pool_path, entry_id)
);

-- Durable indexing run checkpoints (Spacedrive-inspired tiered scan tracking).
CREATE TABLE IF NOT EXISTS index_runs (
    id              TEXT PRIMARY KEY,          -- UUIDv7
    account_id      TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    mode            TEXT NOT NULL,             -- 'shallow','content','deep'
    state           TEXT NOT NULL,             -- 'running','completed','cancelled','failed'
    entries_seen    INTEGER NOT NULL DEFAULT 0,
    entries_written INTEGER NOT NULL DEFAULT 0,
    bytes_scanned   INTEGER NOT NULL DEFAULT 0,
    cursor_json     TEXT,                      -- Remaining pending directory queue for safe resume/audit
    error_message   TEXT,
    started_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    finished_at     INTEGER
);
CREATE INDEX IF NOT EXISTS idx_index_runs_account_state
    ON index_runs(account_id, state, started_at DESC);

-- Durable transfer journal table (schema reserved for Phase 4; unused in Phase 3).
CREATE TABLE IF NOT EXISTS transfer_jobs (
    id                TEXT PRIMARY KEY,        -- UUIDv7
    op_kind           TEXT NOT NULL,           -- 'copy','move','upload','download','replicate'
    state             TEXT NOT NULL,           -- 'queued','running','paused','verifying','completed','failed','cancelled'
    src_account_id    TEXT,
    src_locator       TEXT NOT NULL,
    dst_account_id    TEXT,
    dst_locator       TEXT NOT NULL,
    total_bytes       INTEGER,
    transferred_bytes INTEGER NOT NULL DEFAULT 0,
    resume_token      TEXT,
    expected_hash     TEXT,
    error_message     TEXT,
    retry_count       INTEGER NOT NULL DEFAULT 0,
    next_retry_at     INTEGER,
    routing_reason    TEXT,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_transfer_state
    ON transfer_jobs(state, next_retry_at);

-- External-content FTS5 full-text search index synced atomically by triggers.
CREATE VIRTUAL TABLE IF NOT EXISTS entries_fts USING fts5(
    name,
    logical_path,
    extension,
    content='entries',
    content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);

CREATE TRIGGER IF NOT EXISTS trg_entries_ai AFTER INSERT ON entries BEGIN
    INSERT INTO entries_fts(rowid, name, logical_path, extension)
    VALUES (new.id, new.name, new.logical_path, COALESCE(new.extension, ''));
END;

CREATE TRIGGER IF NOT EXISTS trg_entries_ad AFTER DELETE ON entries BEGIN
    INSERT INTO entries_fts(entries_fts, rowid, name, logical_path, extension)
    VALUES ('delete', old.id, old.name, old.logical_path, COALESCE(old.extension, ''));
END;

CREATE TRIGGER IF NOT EXISTS trg_entries_au AFTER UPDATE OF name, logical_path, extension ON entries BEGIN
    INSERT INTO entries_fts(entries_fts, rowid, name, logical_path, extension)
    VALUES ('delete', old.id, old.name, old.logical_path, COALESCE(old.extension, ''));
    INSERT INTO entries_fts(rowid, name, logical_path, extension)
    VALUES (new.id, new.name, new.logical_path, COALESCE(new.extension, ''));
END;
