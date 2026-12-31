//! Typo edit-distance budget adapted from **Glint** (`MIT`).
//!
//! Source: `https://github.com/shadijhade/glint` commit
//! `fec9eff0b8e8d724f9807c3b04ad52c514875dd5`, `crates/glint-query/src/typos.rs`.
//! Copyright (c) 2025-2026 Shadi Sadi. See `THIRD_PARTY_NOTICES.md`.

/// Maximum word length considered for typo-tolerant matching.
pub const MAX_NEAR: usize = 32;

/// Returns how many character edits a search term may differ from a candidate
/// filename word during close-match search:
/// - `0..=3` characters: exact match required (`0`).
/// - `4..=7` characters: up to `1` edit allowed.
/// - `8+` characters: up to `2` edits allowed.
#[must_use]
pub const fn typo_edit_budget(letters: usize) -> u8 {
    match letters {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_NEAR, typo_edit_budget};

    #[test]
    fn edit_budget_matches_glint_thresholds() {
        assert_eq!(typo_edit_budget(0), 0);
        assert_eq!(typo_edit_budget(3), 0);
        assert_eq!(typo_edit_budget(4), 1);
        assert_eq!(typo_edit_budget(7), 1);
        assert_eq!(typo_edit_budget(8), 2);
        assert_eq!(typo_edit_budget(MAX_NEAR), 2);
    }
}
