-- Persist sync safety settings that migration 0002 could not store.
-- Existing rows get a conservative guard minimum because their prior custom
-- value cannot be recovered from the old schema.
ALTER TABLE sync_pairs ADD COLUMN delete_guard_min_files INTEGER NOT NULL DEFAULT 0;
ALTER TABLE sync_pairs ADD COLUMN device_label TEXT NOT NULL DEFAULT 'local';
ALTER TABLE sync_pairs ADD COLUMN archive_prefix TEXT NOT NULL DEFAULT '.drivequilt-archive';
