-- Explicit user-designated backup protection flags for physical file copies.
-- Kept separate from `entry_content` so protection survives re-verification.
CREATE TABLE protected_copies (
    entry_id     INTEGER PRIMARY KEY REFERENCES entries(id) ON DELETE CASCADE,
    note         TEXT,
    protected_at INTEGER NOT NULL
);
