//! Typo-tolerant Damerau-Levenshtein matching and filename relevance scoring.
//!
//! Uses Glint's [`crate::typo_edit_budget`] thresholds (`0` for 0..=3, `1` for 4..=7, `2` for 8+)
//! to rank exact, prefix, substring, and close-edit filename matches without external tools.

use glint_query::{MAX_NEAR, edits as typo_edit_budget};

/// Bounded optimal string alignment (restricted Damerau-Levenshtein) distance.
///
/// Returns `Some(distance)` if `distance <= max_edits`, or `None` immediately when
/// the length difference or row minimum exceeds `max_edits`.
#[must_use]
pub fn bounded_damerau_distance(a: &str, b: &str, max_edits: u8) -> Option<u8> {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.len() > MAX_NEAR || bc.len() > MAX_NEAR {
        return None;
    }
    let max_d = usize::from(max_edits);
    if ac.len().abs_diff(bc.len()) > max_d {
        return None;
    }
    if ac.is_empty() {
        return u8::try_from(bc.len()).ok().filter(|&d| d <= max_edits);
    }
    if bc.is_empty() {
        return u8::try_from(ac.len()).ok().filter(|&d| d <= max_edits);
    }

    let m = ac.len();
    let n = bc.len();
    let mut prev2 = vec![0usize; n + 1];
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n + 1];

    for i in 1..=m {
        curr[0] = i;
        let mut row_min = curr[0];
        for j in 1..=n {
            let cost = usize::from(ac[i - 1] != bc[j - 1]);
            let mut best = (prev[j] + 1).min(curr[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && ac[i - 1] == bc[j - 2] && ac[i - 2] == bc[j - 1] {
                best = best.min(prev2[j - 2] + 1);
            }
            curr[j] = best;
            row_min = row_min.min(best);
        }
        if row_min > max_d {
            return None;
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut curr);
    }
    u8::try_from(prev[n]).ok().filter(|&d| d <= max_edits)
}

/// Scores a filename against a query term (exact > prefix > substring > typo-tolerant).
///
/// Returns `None` when the filename does not match within the Glint edit budget.
#[must_use]
pub fn score_filename(filename: &str, query: &str, allow_typos: bool) -> Option<u32> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(100);
    }
    let f = filename.to_lowercase();
    if f == q {
        return Some(1000);
    }
    if f.starts_with(&q) {
        return Some(
            750u32.saturating_sub(
                u32::try_from(f.len().saturating_sub(q.len()))
                    .unwrap_or(100)
                    .min(200),
            ),
        );
    }
    if let Some(pos) = f.find(&q) {
        return Some(500u32.saturating_sub(u32::try_from(pos).unwrap_or(100).min(200)));
    }
    if !allow_typos {
        return None;
    }
    let budget = typo_edit_budget(q.chars().count());
    if budget == 0 {
        return None;
    }
    // Check individual word tokens split on non-alphanumeric separators.
    let mut best: Option<u8> = None;
    for token in f.split(|c: char| !c.is_alphanumeric()) {
        if token.is_empty() {
            continue;
        }
        if let Some(dist) = bounded_damerau_distance(&q, token, budget) {
            best = Some(best.map_or(dist, |b| b.min(dist)));
            if dist == 0 {
                break;
            }
        }
    }
    best.map(|d| 300u32.saturating_sub(u32::from(d) * 80))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_single_transposition_and_substitution_within_budget() {
        // "reprot" -> "report" (1 transposition, length 6 -> budget 1)
        assert_eq!(bounded_damerau_distance("reprot", "report", 1), Some(1));
        assert!(score_filename("annual_report_2026.pdf", "reprot", true).is_some());
        assert!(score_filename("annual_report_2026.pdf", "reprot", false).is_none());

        // Short words (<=3 chars) require exact match under Glint budget.
        assert!(score_filename("cat_notes.txt", "cot", true).is_none());
        assert!(score_filename("cat_notes.txt", "cat", true).is_some());
    }

    #[test]
    fn ranks_exact_above_prefix_above_substring_above_typo() {
        let exact = score_filename("report", "report", true).expect("exact");
        let prefix = score_filename("report_2026.pdf", "report", true).expect("prefix");
        let sub = score_filename("q4_report.pdf", "report", true).expect("sub");
        let typo = score_filename("q4_reprot.pdf", "report", true).expect("typo");
        assert!(exact > prefix && prefix > sub && sub > typo);
    }
}
