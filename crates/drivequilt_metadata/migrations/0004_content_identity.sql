-- Only explicit complete streaming verification populates this registry.
-- Do not backfill old checksums: their verification provenance is unknown.
CREATE TABLE content_identities (
    id INTEGER PRIMARY KEY,
    algorithm TEXT NOT NULL CHECK (algorithm = 'blake3'),
    digest TEXT NOT NULL CHECK (length(digest) = 64),
    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
    UNIQUE (algorithm, digest, size_bytes)
);

CREATE TABLE entry_content (
    entry_id INTEGER PRIMARY KEY REFERENCES entries(id) ON DELETE CASCADE,
    content_id INTEGER NOT NULL REFERENCES content_identities(id),
    verified_at INTEGER NOT NULL,
    provider_version TEXT
);
CREATE INDEX idx_entry_content_identity ON entry_content(content_id, entry_id);

-- Retain a verification across unchanged metadata scans, but invalidate it as
-- soon as any indexed content evidence changes. A changed path is conservative:
-- path-only providers do not expose a stable physical file identity.
CREATE TRIGGER entries_content_invalidate AFTER UPDATE ON entries
WHEN NEW.entry_kind != 'file'
  OR NEW.size_bytes IS NULL OR NEW.modified_at IS NULL
  OR NEW.native_id IS NOT OLD.native_id
  OR NEW.logical_path IS NOT OLD.logical_path
  OR NEW.size_bytes IS NOT OLD.size_bytes
  OR NEW.modified_at IS NOT OLD.modified_at
  OR NEW.checksum_kind IS NOT OLD.checksum_kind
  OR NEW.checksum_value IS NOT OLD.checksum_value
BEGIN
    DELETE FROM entry_content WHERE entry_id = NEW.id;
END;
