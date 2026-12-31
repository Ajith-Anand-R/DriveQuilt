//! Forward-only versioned `SQLite` schema migrations.

use rusqlite::Connection;

use crate::error::{MetadataError, MetadataResult};

/// Latest migration version shipped in this build.
pub const LATEST_SCHEMA_VERSION: i64 = 6;

struct Migration {
    version: i64,
    name: &'static str,
    sql: &'static str,
}

const MIGRATIONS: &[Migration] = &[
    // Keep migrations in ascending order so existing databases upgrade safely.
    Migration {
        version: 1,
        name: "0001_initial",
        sql: include_str!("../migrations/0001_initial.sql"),
    },
    Migration {
        version: 2,
        name: "0002_pool_sync",
        sql: include_str!("../migrations/0002_pool_sync.sql"),
    },
    Migration {
        version: 3,
        name: "0003_sync_pair_safety",
        sql: include_str!("../migrations/0003_sync_pair_safety.sql"),
    },
    Migration {
        version: 4,
        name: "0004_content_identity",
        sql: include_str!("../migrations/0004_content_identity.sql"),
    },
    Migration {
        version: 5,
        name: "0005_backup_protection",
        sql: include_str!("../migrations/0005_backup_protection.sql"),
    },
    Migration {
        version: 6,
        name: "0006_backup_recovery",
        sql: include_str!("../migrations/0006_backup_recovery.sql"),
    },
];

/// Applies all pending forward-only migrations atomically.
pub(crate) fn apply_migrations(conn: &mut Connection) -> MetadataResult<i64> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version     INTEGER PRIMARY KEY,
            name        TEXT NOT NULL,
            applied_at  INTEGER NOT NULL
        );",
    )?;

    let mut current: i64 = conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )?;

    let now_ms = unix_epoch_ms();
    for migration in MIGRATIONS {
        if migration.version <= current {
            continue;
        }
        let tx = conn.transaction().map_err(|err| MetadataError::Migration {
            version: migration.version,
            reason: format!("begin transaction failed: {err}"),
        })?;
        tx.execute_batch(migration.sql)
            .map_err(|err| MetadataError::Migration {
                version: migration.version,
                reason: format!("executing '{}' failed: {err}", migration.name),
            })?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![migration.version, migration.name, now_ms],
        )
        .map_err(|err| MetadataError::Migration {
            version: migration.version,
            reason: format!("recording migration '{}' failed: {err}", migration.name),
        })?;
        tx.commit().map_err(|err| MetadataError::Migration {
            version: migration.version,
            reason: format!("commit failed: {err}"),
        })?;
        current = migration.version;
    }

    Ok(current)
}

/// Returns current Unix epoch time in milliseconds.
#[must_use]
pub(crate) fn unix_epoch_ms() -> i64 {
    let nanos = time::OffsetDateTime::now_utc().unix_timestamp_nanos();
    i64::try_from(nanos / 1_000_000).unwrap_or(i64::MAX)
}
