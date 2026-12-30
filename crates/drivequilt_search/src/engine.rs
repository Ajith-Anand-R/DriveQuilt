//! Paginated `SQLite` FTS5 + B-tree global search engine.

use std::fmt::Write as _;
use std::time::Instant;

use drivequilt_metadata::MetadataDb;
use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

use crate::query::{ParsedQuery, SearchResult};

/// Maximum number of hits returned per page (keeps memory flat regardless of match count).
pub const MAX_PAGE_SIZE: usize = 100;
/// Default number of hits returned per page.
pub const DEFAULT_PAGE_SIZE: usize = 50;
/// Candidate cap for bounded BM25 ranking so broad 100k+ hit queries stay well under 100 ms.
///
/// Queries matching `<= RANK_CANDIDATE_WINDOW` rows are ranked across 100% of matches;
/// broader queries rank the first `RANK_CANDIDATE_WINDOW` matches unless paginating deeper.
pub const RANK_CANDIDATE_WINDOW: usize = 2_000;

/// Single search result row returned by [`SearchEngine::search`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    /// Entry row ID inside `SQLite`.
    pub entry_id: i64,
    /// Owning provider slug (`accounts.label`).
    pub account_label: String,
    /// Backend category (`local_fs`, `google_drive`, `webdav`, `alpha_cloud`, etc.).
    pub provider_kind: String,
    /// Last recorded account health state.
    pub health_state: String,
    /// Whether the provider was `offline/unavailable/needs_reauth` when last checked.
    pub is_offline: bool,
    /// Unified virtual path (e.g., `/personal/docs/report.pdf`).
    pub virtual_path: String,
    /// Display filename.
    pub name: String,
    /// Entry kind (`file`, `dir`, `virtual_doc`, `symlink`).
    pub entry_kind: String,
    /// Optional file size in bytes.
    pub size_bytes: Option<u64>,
    /// Optional lowercase file extension.
    pub extension: Option<String>,
    /// Optional Unix epoch ms modification timestamp.
    pub modified_at: Option<i64>,
    /// Optional checksum kind (`blake3`, `blake3-partial`, etc.).
    pub checksum_kind: Option<String>,
    /// Optional checksum value.
    pub checksum_value: Option<String>,
    /// Whether entry is in trash.
    pub is_trashed: bool,
}

/// Paginated search response with timing telemetry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchPage {
    /// Matching results for the requested page.
    pub hits: Vec<SearchHit>,
    /// Applied page size (`1..=100`).
    pub limit: usize,
    /// Applied row offset.
    pub offset: usize,
    /// Whether at least one additional matching row exists beyond this page.
    pub has_more: bool,
    /// Wall execution time inside `SQLite` in microseconds.
    pub elapsed_us: u64,
}

/// Global search engine backed by [`MetadataDb`] (`SQLite` FTS5 + B-tree indexes).
#[derive(Clone)]
pub struct SearchEngine {
    db: MetadataDb,
}

impl SearchEngine {
    /// Creates a new search engine backed by `db`.
    #[must_use]
    pub const fn new(db: MetadataDb) -> Self {
        Self { db }
    }

    /// Parses and executes a query string with flat bounded pagination.
    pub async fn search(
        &self,
        raw_query: &str,
        limit: usize,
        offset: usize,
    ) -> SearchResult<SearchPage> {
        let parsed = ParsedQuery::parse(raw_query)?;
        self.search_parsed(&parsed, limit, offset).await
    }

    /// Executes a pre-parsed [`ParsedQuery`] on a blocking reader thread.
    pub async fn search_parsed(
        &self,
        query: &ParsedQuery,
        limit: usize,
        offset: usize,
    ) -> SearchResult<SearchPage> {
        let capped_limit = limit.clamp(1, MAX_PAGE_SIZE);
        let q = query.clone();
        let db = self.db.clone();

        tokio::task::spawn_blocking(move || execute_search_blocking(&db, &q, capped_limit, offset))
            .await
            .map_err(|e| {
                drivequilt_metadata::MetadataError::NotFound(format!("search task failed: {e}"))
            })?
    }
}

/// Executes a parsed query synchronously against a read-only `SQLite` connection.
///
/// Exposed for reproducible Criterion/latency benchmarking without per-call task spawn overhead.
pub fn execute_search_blocking(
    db: &MetadataDb,
    query: &ParsedQuery,
    limit: usize,
    offset: usize,
) -> SearchResult<SearchPage> {
    let conn = db.open_reader()?;
    execute_search_on_conn(&conn, query, limit, offset)
}

/// Executes a parsed query synchronously against an already-open read-only [`rusqlite::Connection`].
pub fn execute_search_on_conn(
    conn: &rusqlite::Connection,
    query: &ParsedQuery,
    limit: usize,
    offset: usize,
) -> SearchResult<SearchPage> {
    let started = Instant::now();
    let capped_limit = limit.clamp(1, MAX_PAGE_SIZE);
    let (sql, params) = build_search_sql(query, capped_limit, offset);

    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(params), map_search_hit)?;

    let mut hits = Vec::with_capacity(capped_limit);
    let mut has_more = false;
    for row in rows {
        let hit = row?;
        if hits.len() == capped_limit {
            has_more = true;
            break;
        }
        hits.push(hit);
    }

    Ok(SearchPage {
        hits,
        limit: capped_limit,
        offset,
        has_more,
        elapsed_us: u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
    })
}

fn build_search_sql(
    query: &ParsedQuery,
    capped_limit: usize,
    offset: usize,
) -> (String, Vec<Value>) {
    let fetch_plus_one = i64::try_from(capped_limit.saturating_add(1)).unwrap_or(101);
    let offset_i64 = i64::try_from(offset).unwrap_or(0);
    let fts_match = query.to_fts5_match();
    let mut sql = String::with_capacity(512);
    let mut params: Vec<Value> = Vec::new();
    let mut where_clauses: Vec<String> = Vec::new();

    if fts_match.is_some() {
        params.push(Value::Text(fts_match.clone().unwrap_or_default()));
        where_clauses.push(format!("entries_fts MATCH ?{}", params.len()));
    }
    if !query.include_trashed {
        where_clauses.push("e.is_trashed = 0".to_owned());
    }
    if let Some(acct) = &query.account {
        params.push(Value::Text(acct.clone()));
        where_clauses.push(format!("a.label = ?{}", params.len()));
    }
    if let Some(kind) = &query.kind {
        params.push(Value::Text(kind.clone()));
        where_clauses.push(format!("e.entry_kind = ?{}", params.len()));
    }
    if !query.extensions.is_empty() {
        let mut placeholders = Vec::with_capacity(query.extensions.len());
        for ext in &query.extensions {
            params.push(Value::Text(ext.clone()));
            placeholders.push(format!("?{}", params.len()));
        }
        where_clauses.push(format!("e.extension IN ({})", placeholders.join(", ")));
    }
    for sf in &query.size_filters {
        params.push(Value::Integer(i64::try_from(sf.bytes).unwrap_or(i64::MAX)));
        where_clauses.push(format!("e.size_bytes {} ?{}", sf.op.as_sql(), params.len()));
    }
    if let Some(offline) = query.offline {
        where_clauses.push(if offline {
            "a.health_state != 'online'".to_owned()
        } else {
            "a.health_state = 'online'".to_owned()
        });
    }

    let where_sql = if where_clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", where_clauses.join(" AND "))
    };

    let use_bounded_rank =
        fts_match.is_some() && offset.saturating_add(capped_limit) < RANK_CANDIDATE_WINDOW;

    if use_bounded_rank {
        sql.push_str(
            "SELECT id, label, provider_kind, health_state, logical_path,
                    name, entry_kind, size_bytes, extension, modified_at,
                    checksum_kind, checksum_value, is_trashed
             FROM (
                SELECT e.id, a.label, a.provider_kind, a.health_state, e.logical_path,
                       e.name, e.name_folded, e.entry_kind, e.size_bytes, e.extension,
                       e.modified_at, e.checksum_kind, e.checksum_value, e.is_trashed,
                       bm25(entries_fts) AS fts_rank
                FROM entries e
                JOIN accounts a ON a.id = e.account_id
                JOIN entries_fts ON entries_fts.rowid = e.id",
        );
        sql.push_str(&where_sql);
        let window_i64 = i64::try_from(RANK_CANDIDATE_WINDOW).unwrap_or(2_000);
        params.push(Value::Integer(window_i64));
        let win_idx = params.len();
        let _ = write!(sql, " LIMIT ?{win_idx}");
        sql.push_str(") ORDER BY fts_rank, name_folded ASC");
    } else {
        sql.push_str(
            "SELECT e.id, a.label, a.provider_kind, a.health_state, e.logical_path,
                    e.name, e.entry_kind, e.size_bytes, e.extension, e.modified_at,
                    e.checksum_kind, e.checksum_value, e.is_trashed
             FROM entries e
             JOIN accounts a ON a.id = e.account_id",
        );
        if fts_match.is_some() {
            sql.push_str(" JOIN entries_fts ON entries_fts.rowid = e.id");
        }
        sql.push_str(&where_sql);
        if fts_match.is_some() {
            sql.push_str(" ORDER BY bm25(entries_fts), e.name_folded ASC");
        } else {
            sql.push_str(" ORDER BY e.modified_at DESC, e.name_folded ASC");
        }
    }

    params.push(Value::Integer(fetch_plus_one));
    let limit_idx = params.len();
    params.push(Value::Integer(offset_i64));
    let offset_idx = params.len();
    let _ = write!(sql, " LIMIT ?{limit_idx} OFFSET ?{offset_idx}");
    (sql, params)
}

fn map_search_hit(row: &rusqlite::Row<'_>) -> rusqlite::Result<SearchHit> {
    let account_label: String = row.get(1)?;
    let health_state: String = row.get(3)?;
    let logical_path: String = row.get(4)?;
    let virtual_path = if logical_path.starts_with('/') {
        format!("/{account_label}{logical_path}")
    } else {
        format!("/{account_label}/{logical_path}")
    };
    Ok(SearchHit {
        entry_id: row.get(0)?,
        account_label,
        provider_kind: row.get(2)?,
        is_offline: health_state != "online",
        health_state,
        virtual_path,
        name: row.get(5)?,
        entry_kind: row.get(6)?,
        size_bytes: row
            .get::<_, Option<i64>>(7)?
            .and_then(|v| u64::try_from(v).ok()),
        extension: row.get(8)?,
        modified_at: row.get(9)?,
        checksum_kind: row.get(10)?,
        checksum_value: row.get(11)?,
        is_trashed: row.get::<_, i64>(12)? != 0,
    })
}
