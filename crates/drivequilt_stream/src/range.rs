//! RFC 9110 HTTP `Range` header parsing and `Content-Range` formatting.

use std::ops::Range;

/// Result of parsing a single HTTP `Range` header against a known resource length.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RangeOutcome {
    /// No applicable range restriction (serve `200 OK` with full body).
    None,
    /// Valid single byte range `[start..end)` (serve `206 Partial Content`).
    Partial(Range<u64>),
    /// Malformed or unsatisfiable byte range (serve `416 Range Not Satisfiable`).
    Unsatisfiable,
}

/// Parses an HTTP `Range` header according to RFC 9110 Section 14.1.2.
///
/// Supports single byte-range specifications:
/// - `bytes=start-end` (inclusive; `end` clamped to `total_len - 1`)
/// - `bytes=start-` (through end of resource)
/// - `bytes=-suffix` (last `suffix` bytes, clamped to `total_len`)
///
/// Unknown range units (e.g., `items=0-5`) are ignored per RFC 9110 Section 14.2
/// and return [`RangeOutcome::None`]. Multiple comma-separated byte ranges or
/// invalid/out-of-bounds byte ranges return [`RangeOutcome::Unsatisfiable`].
#[must_use]
pub fn parse_range_header(header_value: &str, total_len: u64) -> RangeOutcome {
    let trimmed = header_value.trim();
    let Some((unit, spec)) = trimmed.split_once('=') else {
        return RangeOutcome::Unsatisfiable;
    };
    if !unit.eq_ignore_ascii_case("bytes") {
        return RangeOutcome::None;
    }

    let spec = spec.trim();
    if spec.is_empty() || spec.contains(',') {
        return RangeOutcome::Unsatisfiable;
    }

    let Some((start_str, end_str)) = spec.split_once('-') else {
        return RangeOutcome::Unsatisfiable;
    };

    if start_str.is_empty() && end_str.is_empty() {
        return RangeOutcome::Unsatisfiable;
    }

    if total_len == 0 {
        return RangeOutcome::Unsatisfiable;
    }

    if start_str.is_empty() {
        // Suffix range: bytes=-suffix
        let Some(suffix) = parse_strict_u64(end_str) else {
            return RangeOutcome::Unsatisfiable;
        };
        if suffix == 0 {
            return RangeOutcome::Unsatisfiable;
        }
        let len = suffix.min(total_len);
        let start = total_len - len;
        return RangeOutcome::Partial(start..total_len);
    }

    let Some(start) = parse_strict_u64(start_str) else {
        return RangeOutcome::Unsatisfiable;
    };
    if start >= total_len {
        return RangeOutcome::Unsatisfiable;
    }

    if end_str.is_empty() {
        // Open-ended range: bytes=start-
        return RangeOutcome::Partial(start..total_len);
    }

    let Some(end_inclusive) = parse_strict_u64(end_str) else {
        return RangeOutcome::Unsatisfiable;
    };
    if start > end_inclusive {
        return RangeOutcome::Unsatisfiable;
    }

    let clamped_end = end_inclusive.min(total_len - 1);
    // `clamped_end < total_len`, so `clamped_end + 1` cannot overflow unless `total_len == u64::MAX`.
    let Some(end_exclusive) = clamped_end.checked_add(1) else {
        return RangeOutcome::Unsatisfiable;
    };
    RangeOutcome::Partial(start..end_exclusive)
}

/// Formats a `Content-Range` header value for a `206 Partial Content` response.
#[must_use]
pub fn format_content_range(range: &Range<u64>, total_len: u64) -> String {
    let end_inclusive = range.end.saturating_sub(1);
    format!("bytes {}-{end_inclusive}/{total_len}", range.start)
}

/// Formats a `Content-Range` header value for a `416 Range Not Satisfiable` response.
#[must_use]
pub fn format_unsatisfiable_content_range(total_len: u64) -> String {
    format!("bytes */{total_len}")
}

fn parse_strict_u64(raw: &str) -> Option<u64> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_ranges() {
        assert_eq!(
            parse_range_header("bytes=0-0", 10),
            RangeOutcome::Partial(0..1)
        );
        assert_eq!(
            parse_range_header("bytes=0-4", 10),
            RangeOutcome::Partial(0..5)
        );
        assert_eq!(
            parse_range_header("Bytes=5-999", 10),
            RangeOutcome::Partial(5..10)
        );
        assert_eq!(
            parse_range_header("bytes=2-5", 10),
            RangeOutcome::Partial(2..6)
        );
    }

    #[test]
    fn open_ended_ranges() {
        assert_eq!(
            parse_range_header("bytes=0-", 10),
            RangeOutcome::Partial(0..10)
        );
        assert_eq!(
            parse_range_header("bytes=5-", 10),
            RangeOutcome::Partial(5..10)
        );
        assert_eq!(
            parse_range_header("bytes=10-", 10),
            RangeOutcome::Unsatisfiable
        );
    }

    #[test]
    fn suffix_ranges() {
        assert_eq!(
            parse_range_header("bytes=-4", 10),
            RangeOutcome::Partial(6..10)
        );
        assert_eq!(
            parse_range_header("bytes=-100", 10),
            RangeOutcome::Partial(0..10)
        );
        assert_eq!(
            parse_range_header("bytes=-0", 10),
            RangeOutcome::Unsatisfiable
        );
    }

    #[test]
    fn invalid_and_empty_ranges() {
        assert_eq!(
            parse_range_header("bytes=0-0", 0),
            RangeOutcome::Unsatisfiable
        );
        assert_eq!(
            parse_range_header("bytes=-1", 0),
            RangeOutcome::Unsatisfiable
        );
        assert_eq!(
            parse_range_header("bytes=10-12", 10),
            RangeOutcome::Unsatisfiable
        );
        assert_eq!(
            parse_range_header("bytes=7-3", 10),
            RangeOutcome::Unsatisfiable
        );
        assert_eq!(
            parse_range_header("bytes=-", 10),
            RangeOutcome::Unsatisfiable
        );
        assert_eq!(
            parse_range_header("bytes=abc-def", 10),
            RangeOutcome::Unsatisfiable
        );
        assert_eq!(
            parse_range_header("bytes=0-1, 4-5", 10),
            RangeOutcome::Unsatisfiable
        );
        assert_eq!(
            parse_range_header("garbage", 10),
            RangeOutcome::Unsatisfiable
        );
        assert_eq!(parse_range_header("items=0-5", 10), RangeOutcome::None);
    }

    #[test]
    fn format_headers() {
        assert_eq!(format_content_range(&(2..6), 10), "bytes 2-5/10");
        assert_eq!(format_unsatisfiable_content_range(10), "bytes */10");
        assert_eq!(format_unsatisfiable_content_range(0), "bytes */0");
    }
}
