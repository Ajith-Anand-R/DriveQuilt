//! Formatting helpers for tabular byte sizes, timestamps, and virtual path navigation.

/// Formats a byte count using compact binary units (B, KiB, MiB, GiB, TiB).
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub(crate) fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;

    let b = bytes as f64;
    if bytes >= 1024u64.pow(4) {
        format!("{:.2} TiB", b / TIB)
    } else if bytes >= 1024u64.pow(3) {
        format!("{:.2} GiB", b / GIB)
    } else if bytes >= 1024u64.pow(2) {
        format!("{:.2} MiB", b / MIB)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Formats an optional byte count, rendering `"-"` when unknown or unavailable.
#[must_use]
pub(crate) fn format_opt_bytes(bytes: Option<u64>) -> String {
    bytes.map_or_else(|| "-".to_owned(), format_bytes)
}

/// Computes the parent virtual path for breadcrumb / "Up" navigation.
#[must_use]
pub(crate) fn parent_virtual_path(path: &str) -> String {
    let trimmed = path.trim_matches('/');
    if trimmed.is_empty() {
        return "/".to_owned();
    }
    match trimmed.rsplit_once('/') {
        Some((parent, _)) if !parent.is_empty() => format!("/{parent}"),
        _ => "/".to_owned(),
    }
}

/// Joins a child name onto an existing virtual directory path cleanly.
#[must_use]
pub(crate) fn join_virtual_path(base: &str, child: &str) -> String {
    let b = base.trim_matches('/');
    let c = child.trim_matches('/');
    if b.is_empty() {
        format!("/{c}")
    } else if c.is_empty() {
        format!("/{b}")
    } else {
        format!("/{b}/{c}")
    }
}

/// Shortens a UUID job ID for compact table display.
#[must_use]
pub(crate) fn short_id(id: &str) -> String {
    if id.len() > 8 {
        format!("{}…", &id[..8])
    } else {
        id.to_owned()
    }
}

/// Formats an optional Unix epoch millisecond timestamp as `YYYY-MM-DD HH:MM`.
#[must_use]
pub(crate) fn format_epoch_ms(ms: Option<i64>) -> String {
    let Some(millis) = ms else {
        return "-".to_owned();
    };
    let nanos = i128::from(millis) * 1_000_000;
    let Ok(dt) = time::OffsetDateTime::from_unix_timestamp_nanos(nanos) else {
        return "-".to_owned();
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        dt.year(),
        u8::from(dt.month()),
        dt.day(),
        dt.hour(),
        dt.minute()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_formatting_uses_compact_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KiB");
        assert_eq!(format_bytes(1024 * 1024), "1.00 MiB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 GiB");
        assert_eq!(format_opt_bytes(None), "-");
    }

    #[test]
    fn virtual_path_navigation_helpers() {
        assert_eq!(parent_virtual_path("/"), "/");
        assert_eq!(parent_virtual_path("/docs"), "/");
        assert_eq!(parent_virtual_path("/docs/2026/q4"), "/docs/2026");
        assert_eq!(join_virtual_path("/", "docs"), "/docs");
        assert_eq!(join_virtual_path("/docs", "report.pdf"), "/docs/report.pdf");
    }
}
