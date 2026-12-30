//! Structured query parser for `DriveQuilt` global search.
//!
//! Supported syntax:
//! - Free-text terms: `annual report 2026` (matched via `SQLite` FTS5 prefix queries)
//! - Exact quoted phrases: `"tax return"`
//! - `ext:pdf` — extension filter (case-insensitive, leading dot optional)
//! - `account:personal` — exact account/provider label
//! - `kind:file|dir|vdoc|symlink` — entry kind filter
//! - `size:>10MB`, `size:>=1KiB`, `size:<500KB`, `size:=0` — file size comparison
//! - `offline:true|false` — filter by last recorded provider health state
//! - `trashed:true|false` — include/exclude trashed items (default: excluded)

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors returned when parsing or executing a search query.
#[derive(Debug, Error)]
pub enum SearchError {
    /// Invalid structured query syntax.
    #[error("invalid search query: {0}")]
    InvalidQuery(String),

    /// Metadata database error.
    #[error(transparent)]
    Metadata(#[from] drivequilt_metadata::MetadataError),

    /// Underlying `SQLite` error.
    #[error("search query execution failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

/// Convenience alias for search results.
pub type SearchResult<T> = Result<T, SearchError>;

/// Comparison operator for `size:` filters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SizeOp {
    /// Strictly greater than (`>`).
    Gt,
    /// Greater than or equal (`>=`).
    Ge,
    /// Strictly less than (`<`).
    Lt,
    /// Less than or equal (`<=`).
    Le,
    /// Equal (`=`).
    Eq,
}

impl SizeOp {
    /// SQL comparison symbol.
    #[must_use]
    pub const fn as_sql(self) -> &'static str {
        match self {
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Eq => "=",
        }
    }
}

/// Parsed size filter predicate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizeFilter {
    /// Comparison operator.
    pub op: SizeOp,
    /// Target size in bytes.
    pub bytes: u64,
}

/// Structured query AST consumed by [`crate::SearchEngine`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedQuery {
    /// Free-text search terms (combined with AND via FTS5).
    pub terms: Vec<String>,
    /// Quoted exact phrases (combined with AND via FTS5).
    pub phrases: Vec<String>,
    /// Lowercase extensions without leading dot (combined with OR when multiple given).
    pub extensions: Vec<String>,
    /// Account label filter (`accounts.label`).
    pub account: Option<String>,
    /// Normalized entry kind filter (`file`, `dir`, `virtual_doc`, `symlink`).
    pub kind: Option<String>,
    /// Size comparison predicates (combined with AND).
    pub size_filters: Vec<SizeFilter>,
    /// Optional offline filter (`Some(true)` -> `offline/unavailable/needs_reauth`).
    pub offline: Option<bool>,
    /// Whether to match trashed entries (default: `false`).
    pub include_trashed: bool,
}

impl ParsedQuery {
    /// Parses a user query string into a validated [`ParsedQuery`].
    pub fn parse(input: &str) -> SearchResult<Self> {
        let mut parsed = Self::default();
        let tokens = tokenize(input);

        for token in tokens {
            if let Some(phrase) = token.quoted {
                let trimmed = phrase.trim();
                if !trimmed.is_empty() {
                    parsed.phrases.push(trimmed.to_owned());
                }
                continue;
            }
            let raw = token.text;
            if let Some((key, val)) = raw.split_once(':') {
                let key_lc = key.to_ascii_lowercase();
                if matches!(
                    key_lc.as_str(),
                    "ext" | "account" | "kind" | "size" | "offline" | "trashed"
                ) {
                    apply_filter(&mut parsed, &key_lc, val)?;
                    continue;
                }
            }
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                parsed.terms.push(trimmed.to_owned());
            }
        }

        Ok(parsed)
    }

    /// Builds a safely escaped `SQLite` FTS5 `MATCH` expression, or `None` if no text terms exist.
    #[must_use]
    pub fn to_fts5_match(&self) -> Option<String> {
        let mut parts = Vec::with_capacity(self.terms.len() + self.phrases.len());
        for term in &self.terms {
            let escaped = sanitize_fts_term(term);
            if !escaped.is_empty() {
                parts.push(format!("\"{escaped}\"*"));
            }
        }
        for phrase in &self.phrases {
            let escaped = sanitize_fts_phrase(phrase);
            if !escaped.is_empty() {
                parts.push(format!("\"{escaped}\""));
            }
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" AND "))
        }
    }
}

struct Token {
    text: String,
    quoted: Option<String>,
}

fn tokenize(input: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut chars = input.chars().peekable();

    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '"' {
            chars.next();
            let mut phrase = String::new();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                phrase.push(c);
            }
            out.push(Token {
                text: String::new(),
                quoted: Some(phrase),
            });
            continue;
        }
        let mut word = String::new();
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() {
                break;
            }
            word.push(c);
            chars.next();
        }
        out.push(Token {
            text: word,
            quoted: None,
        });
    }
    out
}

fn apply_filter(parsed: &mut ParsedQuery, key: &str, val: &str) -> SearchResult<()> {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Err(SearchError::InvalidQuery(format!(
            "filter '{key}:' requires a value"
        )));
    }
    match key {
        "ext" => {
            let norm = trimmed.trim_start_matches('.').to_ascii_lowercase();
            if norm.is_empty() {
                return Err(SearchError::InvalidQuery(
                    "extension filter cannot be empty".to_owned(),
                ));
            }
            parsed.extensions.push(norm);
        }
        "account" => {
            parsed.account = Some(trimmed.to_owned());
        }
        "kind" => {
            let mapped = match trimmed.to_ascii_lowercase().as_str() {
                "file" => "file",
                "dir" | "directory" | "folder" => "dir",
                "vdoc" | "virtual_doc" | "doc" => "virtual_doc",
                "symlink" | "link" => "symlink",
                other => {
                    return Err(SearchError::InvalidQuery(format!(
                        "unknown kind '{other}' (expected file, dir, vdoc, or symlink)"
                    )));
                }
            };
            parsed.kind = Some(mapped.to_owned());
        }
        "size" => {
            parsed.size_filters.push(parse_size_filter(trimmed)?);
        }
        "offline" => {
            parsed.offline = Some(parse_bool(key, trimmed)?);
        }
        "trashed" => {
            parsed.include_trashed = parse_bool(key, trimmed)?;
        }
        _ => {}
    }
    Ok(())
}

fn parse_bool(key: &str, val: &str) -> SearchResult<bool> {
    match val.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Ok(true),
        "false" | "0" | "no" => Ok(false),
        other => Err(SearchError::InvalidQuery(format!(
            "invalid boolean '{other}' for '{key}:' (expected true or false)"
        ))),
    }
}

fn parse_size_filter(raw: &str) -> SearchResult<SizeFilter> {
    let (op, rest) = if let Some(r) = raw.strip_prefix(">=") {
        (SizeOp::Ge, r)
    } else if let Some(r) = raw.strip_prefix("<=") {
        (SizeOp::Le, r)
    } else if let Some(r) = raw.strip_prefix('>') {
        (SizeOp::Gt, r)
    } else if let Some(r) = raw.strip_prefix('<') {
        (SizeOp::Lt, r)
    } else if let Some(r) = raw.strip_prefix('=') {
        (SizeOp::Eq, r)
    } else {
        (SizeOp::Eq, raw)
    };

    let bytes = parse_byte_size(rest.trim())?;
    Ok(SizeFilter { op, bytes })
}

fn parse_byte_size(input: &str) -> SearchResult<u64> {
    let split_idx = input
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(input.len());
    let (num_str, unit_str) = input.split_at(split_idx);
    if num_str.is_empty() {
        return Err(SearchError::InvalidQuery(format!(
            "invalid size value '{input}'"
        )));
    }
    let multiplier: u64 = match unit_str.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "kib" => 1024,
        "mib" => 1024 * 1024,
        "gib" => 1024 * 1024 * 1024,
        "tib" => 1024u64 * 1024 * 1024 * 1024,
        "kb" | "k" => 1_000,
        "mb" | "m" => 1_000_000,
        "gb" | "g" => 1_000_000_000,
        "tb" | "t" => 1_000_000_000_000,
        other => {
            return Err(SearchError::InvalidQuery(format!(
                "unknown size unit '{other}'"
            )));
        }
    };

    if let Ok(int_val) = num_str.parse::<u64>() {
        return int_val
            .checked_mul(multiplier)
            .ok_or_else(|| SearchError::InvalidQuery(format!("size '{input}' overflows u64")));
    }

    let float_val: f64 = num_str
        .parse()
        .map_err(|_| SearchError::InvalidQuery(format!("invalid numeric size '{num_str}'")))?;
    if !float_val.is_finite() || float_val < 0.0 {
        return Err(SearchError::InvalidQuery(format!(
            "invalid size value '{input}'"
        )));
    }
    #[allow(clippy::cast_precision_loss)]
    let scaled = float_val * (multiplier as f64);
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    if scaled > u64::MAX as f64 {
        return Err(SearchError::InvalidQuery(format!(
            "size '{input}' overflows u64"
        )));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(scaled.round() as u64)
}

fn sanitize_fts_term(term: &str) -> String {
    term.chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
        .collect()
}

fn sanitize_fts_phrase(phrase: &str) -> String {
    phrase.replace('"', "\"\"")
}
