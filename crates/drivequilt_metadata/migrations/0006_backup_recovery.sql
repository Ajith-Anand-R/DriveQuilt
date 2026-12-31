-- DriveQuilt Metadata Schema — Migration 0006 (Automatic Backup & Recovery Engine)
-- Adds persistent backup schedules, immutable point-in-time recovery snapshot catalogs,
-- per-snapshot file manifests, and durable restore audit logs.
-- Zero credentials or tokens are ever stored in these tables.

CREATE TABLE IF NOT EXISTS backup_schedules (
    pair_id                TEXT PRIMARY KEY REFERENCES sync_pairs(id) ON DELETE CASCADE,
    interval_secs          INTEGER NOT NULL DEFAULT 3600,     -- Periodic backup cadence in seconds (0 = manual/watch only)
    watch_enabled          INTEGER NOT NULL DEFAULT 0,        -- 1 = trigger debounced backup on local FS changes
    debounce_secs          INTEGER NOT NULL DEFAULT 30,       -- Quiet window before starting watch-triggered backup
    engine_backend         TEXT NOT NULL DEFAULT 'native',    -- 'native' or 'rclone'
    retention_keep_versions INTEGER NOT NULL DEFAULT 7,       -- Minimum newest snapshots to retain (>= 1)
    retention_max_age_days INTEGER NOT NULL DEFAULT 30,       -- Optional max age in days (0 = unlimited)
    verify_after_backup    INTEGER NOT NULL DEFAULT 0,        -- 1 = verify snapshot integrity after each backup
    max_retries            INTEGER NOT NULL DEFAULT 3,        -- Max consecutive retry attempts on transient errors
    retry_backoff_secs     INTEGER NOT NULL DEFAULT 60,       -- Base exponential backoff delay in seconds
    next_run_at            INTEGER,                           -- Next scheduled run timestamp (Unix epoch ms)
    last_success_at        INTEGER,                           -- Last successful backup timestamp (Unix epoch ms)
    last_error             TEXT,                              -- Redacted last error message if any
    consecutive_failures   INTEGER NOT NULL DEFAULT 0,        -- Current consecutive failure streak
    updated_at             INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS backup_snapshots (
    id              TEXT PRIMARY KEY,                         -- UUIDv7 snapshot identifier
    pair_id         TEXT NOT NULL REFERENCES sync_pairs(id) ON DELETE CASCADE,
    run_id          TEXT REFERENCES sync_runs(id) ON DELETE SET NULL,
    label           TEXT,                                     -- Optional human-friendly label
    file_count      INTEGER NOT NULL DEFAULT 0,
    total_bytes     INTEGER NOT NULL DEFAULT 0,
    manifest_blake3 TEXT NOT NULL,                            -- Canonical BLAKE3 digest of sorted entry manifest
    verified_at     INTEGER,                                  -- Last successful integrity verification time (Unix epoch ms)
    created_at      INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_backup_snapshots_pair_created
    ON backup_snapshots(pair_id, created_at DESC);

CREATE TABLE IF NOT EXISTS backup_snapshot_entries (
    snapshot_id      TEXT NOT NULL REFERENCES backup_snapshots(id) ON DELETE CASCADE,
    rel_path         TEXT NOT NULL,                           -- Normalized forward-slash relative path
    entry_kind       TEXT NOT NULL,                           -- 'file' or 'dir'
    size_bytes       INTEGER,
    modified_at      INTEGER,                                 -- Unix epoch ms
    checksum_kind    TEXT,                                    -- e.g. 'blake3', 'sha256', 'md5'
    checksum_value   TEXT,                                    -- Lowercase hex digest
    storage_rel_path TEXT NOT NULL,                           -- Live remote path or archived version path
    PRIMARY KEY (snapshot_id, rel_path)
);

CREATE TABLE IF NOT EXISTS backup_restore_runs (
    id             TEXT PRIMARY KEY,                          -- UUIDv7 restore run identifier
    snapshot_id    TEXT NOT NULL REFERENCES backup_snapshots(id) ON DELETE CASCADE,
    pair_id        TEXT NOT NULL REFERENCES sync_pairs(id) ON DELETE CASCADE,
    target_root    TEXT NOT NULL,                             -- Destination root directory
    path_filter    TEXT,                                      -- Optional subtree prefix or file filter
    conflict_mode  TEXT NOT NULL,                             -- 'rename', 'skip', or 'overwrite'
    state          TEXT NOT NULL,                             -- 'running', 'completed', 'cancelled', 'failed'
    restored_count INTEGER NOT NULL DEFAULT 0,
    skipped_count  INTEGER NOT NULL DEFAULT 0,
    failed_count   INTEGER NOT NULL DEFAULT 0,
    bytes_restored INTEGER NOT NULL DEFAULT 0,
    error_message  TEXT,
    started_at     INTEGER NOT NULL,
    finished_at    INTEGER
);
CREATE INDEX IF NOT EXISTS idx_backup_restore_runs_pair_started
    ON backup_restore_runs(pair_id, started_at DESC);
