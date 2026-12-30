-- DriveQuilt Metadata Schema — Migration 0002 (Phases 6 & 7)
-- Adds intelligent storage pooling, Protection Mode replica health tracking,
-- backup/sync pairs, baselines, run logs, and explicit conflict records.
-- Zero credentials or tokens are ever stored in this database.

CREATE TABLE IF NOT EXISTS pools (
    id                       TEXT PRIMARY KEY,          -- Stable slug identifier (e.g. 'personal-pool')
    name                     TEXT NOT NULL,
    mode                     TEXT NOT NULL,             -- 'namespace','intelligent_pool','protection'
    policy                   TEXT NOT NULL,             -- e.g. 'mfs','epmfs','lfs','eplfs','ff','epff','epall','rand'
    min_replicas             INTEGER NOT NULL DEFAULT 1,
    distinct_failure_domains INTEGER NOT NULL DEFAULT 1,-- 1 = require distinct failure domains
    created_at               INTEGER NOT NULL,
    updated_at               INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS pool_members (
    pool_id              TEXT NOT NULL REFERENCES pools(id) ON DELETE CASCADE,
    account_id           TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    priority             INTEGER NOT NULL DEFAULT 0,
    safety_reserve_bytes INTEGER NOT NULL DEFAULT 0,
    failure_domain       TEXT,                          -- e.g. 'local_disk','google_drive','backblaze_b2'
    residency_tags_json  TEXT NOT NULL DEFAULT '[]',    -- JSON array of non-secret tag strings
    max_file_size_bytes  INTEGER,
    enabled              INTEGER NOT NULL DEFAULT 1,
    added_at             INTEGER NOT NULL,
    PRIMARY KEY (pool_id, account_id)
);
CREATE INDEX IF NOT EXISTS idx_pool_members_account
    ON pool_members(account_id);

CREATE TABLE IF NOT EXISTS sync_pairs (
    id                   TEXT PRIMARY KEY,              -- Stable sync pair identifier
    name                 TEXT NOT NULL,
    mode                 TEXT NOT NULL,                 -- 'one_way_backup','bidirectional'
    local_root           TEXT NOT NULL,
    remote_account_id    TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    remote_root          TEXT NOT NULL,
    ignore_patterns_json TEXT NOT NULL DEFAULT '[]',    -- JSON array of gitignore-style globs
    delete_guard_pct     INTEGER NOT NULL DEFAULT 20,   -- Pause run if deletions exceed threshold (0-100)
    soft_delete          INTEGER NOT NULL DEFAULT 1,    -- 1 = archive/soft-delete instead of hard delete
    enabled              INTEGER NOT NULL DEFAULT 1,
    last_run_at          INTEGER,
    created_at           INTEGER NOT NULL,
    updated_at           INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_sync_pairs_remote_account
    ON sync_pairs(remote_account_id);

CREATE TABLE IF NOT EXISTS sync_baselines (
    pair_id          TEXT NOT NULL REFERENCES sync_pairs(id) ON DELETE CASCADE,
    rel_path         TEXT NOT NULL,                     -- Normalized relative path inside pair root
    entry_kind       TEXT NOT NULL,                     -- 'file','dir'
    size_bytes       INTEGER,
    modified_at      INTEGER,                           -- Unix epoch ms
    checksum_kind    TEXT,                              -- 'blake3','sha256','md5','etag'
    checksum_value   TEXT,
    native_id        TEXT,                              -- Optional immutable remote file ID
    last_sync_run_id TEXT,
    updated_at       INTEGER NOT NULL,
    PRIMARY KEY (pair_id, rel_path)
);
CREATE INDEX IF NOT EXISTS idx_sync_baselines_pair_native
    ON sync_baselines(pair_id, native_id) WHERE native_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS sync_runs (
    id                   TEXT PRIMARY KEY,              -- UUIDv7
    pair_id              TEXT NOT NULL REFERENCES sync_pairs(id) ON DELETE CASCADE,
    state                TEXT NOT NULL,                 -- 'running','completed','paused_guard','cancelled','failed'
    dry_run              INTEGER NOT NULL DEFAULT 0,
    pushed_count         INTEGER NOT NULL DEFAULT 0,
    pulled_count         INTEGER NOT NULL DEFAULT 0,
    deleted_local_count  INTEGER NOT NULL DEFAULT 0,
    deleted_remote_count INTEGER NOT NULL DEFAULT 0,
    conflict_count       INTEGER NOT NULL DEFAULT 0,
    guard_triggered      INTEGER NOT NULL DEFAULT 0,
    error_message        TEXT,
    started_at           INTEGER NOT NULL,
    finished_at          INTEGER
);
CREATE INDEX IF NOT EXISTS idx_sync_runs_pair_started
    ON sync_runs(pair_id, started_at DESC);

CREATE TABLE IF NOT EXISTS sync_conflicts (
    id                 TEXT PRIMARY KEY,                -- UUIDv7
    pair_id            TEXT NOT NULL REFERENCES sync_pairs(id) ON DELETE CASCADE,
    run_id             TEXT REFERENCES sync_runs(id) ON DELETE SET NULL,
    rel_path           TEXT NOT NULL,
    conflict_kind      TEXT NOT NULL,                   -- 'modify_modify','local_mod_remote_del','local_del_remote_mod','type_mismatch'
    local_size         INTEGER,
    remote_size        INTEGER,
    local_modified_at  INTEGER,
    remote_modified_at INTEGER,
    local_checksum     TEXT,
    remote_checksum    TEXT,
    preserved_path     TEXT,                            -- Path of preserved conflict copy if created
    resolution         TEXT,                            -- NULL while unresolved; 'keep_both','keep_local','keep_remote'
    resolved_at        INTEGER,
    created_at         INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_sync_conflicts_pair_open
    ON sync_conflicts(pair_id, resolution) WHERE resolution IS NULL;

CREATE TABLE IF NOT EXISTS replica_health (
    pool_id              TEXT NOT NULL REFERENCES pools(id) ON DELETE CASCADE,
    pool_path            TEXT NOT NULL,
    entry_id             INTEGER NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
    account_id           TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    failure_domain       TEXT,
    status               TEXT NOT NULL,                 -- 'healthy','pending','degraded','missing','checksum_mismatch','offline'
    last_verified_blake3 TEXT,
    last_verified_at     INTEGER,
    error_message        TEXT,
    PRIMARY KEY (pool_id, pool_path, entry_id)
);
CREATE INDEX IF NOT EXISTS idx_replica_health_status
    ON replica_health(status);
CREATE INDEX IF NOT EXISTS idx_replica_health_pool_path
    ON replica_health(pool_id, pool_path);
