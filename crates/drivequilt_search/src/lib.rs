//! Structured query parser and paginated `SQLite` FTS5 global search engine for `DriveQuilt`.
//!
//! Directly re-exports verbatim MIT-licensed `glint-query` (`shadijhade/glint`) for rich
//! filter syntax, marks, terms, folding, and typo edit budgets alongside `DriveQuilt`'s
//! paginated `SQLite` FTS5 search and pure-Rust content search.

mod content;
mod engine;
mod fuzzy;
mod query;

pub use content::{ContentMatch, ContentSearchOptions, search_content};
pub use engine::{
    DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE, RANK_CANDIDATE_WINDOW, SearchEngine, SearchHit, SearchPage,
    execute_search_blocking, execute_search_on_conn,
};
pub use fuzzy::{bounded_damerau_distance, score_filename};
pub use glint_query::{
    self, Day, Filters, Has, Item, Kind, MAX_NEAR, MarkTerms, MarksFilter, Prop,
    Query as GlintQuery, QueryError as GlintQueryError, Range, Taken, TimeUnit, edits, fold,
    fold_lower, parse as parse_glint_query, terms as glint_terms,
};
pub use query::{ParsedQuery, SearchError, SearchResult, SizeFilter, SizeOp};

/// Returns Glint's typo edit budget from the vendored `glint-query` crate (`0` for 0..=3, `1` for 4..=7, `2` for 8+).
#[must_use]
pub fn typo_edit_budget(letters: usize) -> u8 {
    edits(letters)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn parses_structured_filters_and_phrases() {
        let q = ParsedQuery::parse(
            "\"annual report\" budget ext:.PDF account:personal kind:vdoc size:>10MiB offline:true trashed:false",
        )
        .expect("parse");
        assert_eq!(q.phrases, vec!["annual report"]);
        assert_eq!(q.terms, vec!["budget"]);
        assert_eq!(q.extensions, vec!["pdf"]);
        assert_eq!(q.account.as_deref(), Some("personal"));
        assert_eq!(q.kind.as_deref(), Some("virtual_doc"));
        assert_eq!(q.size_filters.len(), 1);
        assert_eq!(q.size_filters[0].op, SizeOp::Gt);
        assert_eq!(q.size_filters[0].bytes, 10 * 1024 * 1024);
        assert_eq!(q.offline, Some(true));
        assert!(!q.include_trashed);
        assert_eq!(
            q.to_fts5_match().as_deref(),
            Some("\"budget\"* AND \"annual report\"")
        );
    }

    #[test]
    fn escapes_malicious_fts5_punctuation() {
        let q = ParsedQuery::parse("report* OR (drop);\"test").expect("parse");
        let expr = q.to_fts5_match().expect("match expr");
        assert!(expr.contains("\"report\"*"));
        assert!(!expr.contains("drop);"));
    }

    #[test]
    fn rejects_invalid_filters_cleanly() {
        assert!(ParsedQuery::parse("size:>nope").is_err());
        assert!(ParsedQuery::parse("kind:rocket").is_err());
        assert!(ParsedQuery::parse("offline:maybe").is_err());
        assert!(ParsedQuery::parse("ext:").is_err());
    }
}
