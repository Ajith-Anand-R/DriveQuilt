//! Formatting helpers for tabular byte sizes, speeds, ETAs, timestamps, and paths.

/// Strips Windows extended-length verbatim path prefix (`\\?\`) for clean consumer display.
#[must_use]
pub(crate) fn display_location(loc: &str) -> String {
    loc.strip_prefix(r"\\?\").unwrap_or(loc).to_owned()
}

/// Formats pluralized item counts cleanly (`"1 file"` vs `"2 files"`).
#[must_use]
pub(crate) fn plural(count: u64, singular: &str, plural_form: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {plural_form}")
    }
}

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

/// Formats an optional byte count, rendering `"—"` when unknown or unavailable.
#[must_use]
pub(crate) fn format_opt_bytes(bytes: Option<u64>) -> String {
    bytes.map_or_else(|| "—".to_owned(), format_bytes)
}

/// Formats a transfer throughput in bytes per second.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub(crate) fn format_speed(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec <= 0.0 {
        return "—".to_owned();
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rounded = bytes_per_sec.round() as u64;
    format!("{}/s", format_bytes(rounded))
}

/// Formats an estimated time remaining in seconds.
#[must_use]
pub(crate) fn format_eta(seconds: Option<u64>) -> String {
    let Some(secs) = seconds else {
        return "—".to_owned();
    };
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        let m = secs / 60;
        let s = secs % 60;
        format!("{m}m {s:02}s")
    } else {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        format!("{h}h {m:02}m")
    }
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

/// Splits a virtual path into breadcrumb `(label, full_path)` segments.
#[must_use]
pub(crate) fn path_breadcrumbs(path: &str) -> Vec<(String, String)> {
    let trimmed = path.trim_matches('/');
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut acc = String::new();
    let mut out = Vec::new();
    for seg in trimmed.split('/').filter(|s| !s.is_empty()) {
        acc.push('/');
        acc.push_str(seg);
        out.push((seg.to_owned(), acc.clone()));
    }
    out
}

/// Extracts the filename segment from a virtual or OS locator path.
#[must_use]
pub(crate) fn basename(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rsplit_once(['/', '\\']) {
        Some((_, name)) if !name.is_empty() => name,
        _ => trimmed,
    }
}

/// Extracts a lowercase file extension (without leading dot).
#[must_use]
pub(crate) fn file_extension(name: &str) -> Option<String> {
    let dot = name.rfind('.')?;
    if dot == 0 || dot + 1 >= name.len() {
        return None;
    }
    let ext = &name[dot + 1..];
    if ext.len() > 16 || ext.contains('/') || ext.contains('\\') {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

/// Classifies a filename or extension into a consumer-friendly storage category.
#[must_use]
pub(crate) fn file_category(ext: Option<&str>) -> &'static str {
    match ext.unwrap_or("") {
        "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" | "odt" | "pages" | "tex" | "csv" | "tsv"
        | "xls" | "xlsx" | "ods" | "ppt" | "pptx" | "odp" => "Documents",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "heic" | "avif"
        | "tif" | "tiff" | "raw" => "Images",
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "flv" | "m4v" => "Video",
        "mp3" | "wav" | "flac" | "ogg" | "opus" | "m4a" | "aac" | "wma" => "Audio",
        "zip" | "tar" | "gz" | "xz" | "zst" | "bz2" | "7z" | "rar" => "Archives",
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "json" | "toml" | "yaml" | "yml" | "xml"
        | "html" | "css" | "scss" | "sql" | "sh" | "ps1" | "c" | "cpp" | "h" | "hpp" | "go"
        | "java" | "kt" | "swift" | "dart" | "ini" | "cfg" | "lock" | "log" => "Code & Data",
        _ => "Other",
    }
}

/// Returns `true` if a file extension is safe for bounded UTF-8 text preview.
#[must_use]
pub(crate) fn is_previewable_text(name: &str) -> bool {
    matches!(
        file_extension(name).as_deref(),
        Some(
            "txt"
                | "md"
                | "json"
                | "toml"
                | "yaml"
                | "yml"
                | "xml"
                | "csv"
                | "tsv"
                | "log"
                | "rs"
                | "py"
                | "js"
                | "ts"
                | "html"
                | "css"
                | "sql"
                | "sh"
                | "ps1"
                | "ini"
                | "cfg"
                | "env"
                | "gitignore"
        )
    )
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

/// Converts a folder name or display name into a valid provider slug ID.
#[must_use]
pub(crate) fn slugify_id(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').to_owned()
}

/// Formats an optional Unix epoch millisecond timestamp as `YYYY-MM-DD HH:MM`.
#[must_use]
pub(crate) fn format_epoch_ms(ms: Option<i64>) -> String {
    let Some(millis) = ms else {
        return "—".to_owned();
    };
    let nanos = i128::from(millis) * 1_000_000;
    let Ok(dt) = time::OffsetDateTime::from_unix_timestamp_nanos(nanos) else {
        return "—".to_owned();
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

/// Formats an optional Unix epoch millisecond timestamp relative to `now_ms`.
#[must_use]
pub(crate) fn format_relative_ms(ms: Option<i64>, now_ms: i64) -> String {
    let Some(ts) = ms else {
        return "—".to_owned();
    };
    let diff_secs = (now_ms - ts) / 1000;
    if diff_secs < 0 {
        return format_epoch_ms(ms);
    }
    if diff_secs < 60 {
        "Just now".to_owned()
    } else if diff_secs < 3600 {
        format!("{}m ago", diff_secs / 60)
    } else if diff_secs < 86_400 {
        format!("{}h ago", diff_secs / 3600)
    } else if diff_secs < 172_800 {
        "Yesterday".to_owned()
    } else if diff_secs < 604_800 {
        format!("{}d ago", diff_secs / 86_400)
    } else {
        format_epoch_ms(ms)
    }
}

/// Returns current Unix epoch time in milliseconds.
#[must_use]
pub(crate) fn now_epoch_ms() -> i64 {
    let nanos = time::OffsetDateTime::now_utc().unix_timestamp_nanos();
    i64::try_from(nanos / 1_000_000).unwrap_or(i64::MAX)
}

/// Human-friendly provider kind label.
#[must_use]
pub(crate) fn provider_kind_label(kind: &str) -> &'static str {
    match kind {
        "local_fs" | "local" => "Local Storage",
        "google_drive" | "gdrive" => "Google Drive",
        "alpha_cloud" => "Alpha Cloud",
        "webdav" => "WebDAV",
        "memory" => "Memory",
        _ => "Storage",
    }
}

/// Computes utilization percentage clamped cleanly into `[0.0, 100.0]`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub(crate) fn usage_percent(used: Option<u64>, total: Option<u64>) -> Option<f32> {
    let u = used?;
    let t = total?;
    if t == 0 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some(((u as f64 / t as f64) * 100.0).clamp(0.0, 100.0) as f32)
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
        assert_eq!(format_opt_bytes(None), "—");
    }

    #[test]
    fn virtual_path_navigation_helpers() {
        assert_eq!(parent_virtual_path("/"), "/");
        assert_eq!(parent_virtual_path("/docs"), "/");
        assert_eq!(parent_virtual_path("/docs/2026/q4"), "/docs/2026");
        assert_eq!(join_virtual_path("/", "docs"), "/docs");
        assert_eq!(join_virtual_path("/docs", "report.pdf"), "/docs/report.pdf");
        assert_eq!(
            path_breadcrumbs("/docs/2026/q4"),
            vec![
                ("docs".to_owned(), "/docs".to_owned()),
                ("2026".to_owned(), "/docs/2026".to_owned()),
                ("q4".to_owned(), "/docs/2026/q4".to_owned()),
            ]
        );
        assert_eq!(basename("/docs/reports/q4.pdf"), "q4.pdf");
        assert_eq!(display_location(r"\\?\C:\Users\demo"), r"C:\Users\demo");
        assert_eq!(plural(1, "file", "files"), "1 file");
        assert_eq!(plural(3, "file", "files"), "3 files");
    }

    #[test]
    fn speed_eta_slug_and_category_helpers() {
        assert_eq!(format_speed(0.0), "—");
        assert_eq!(format_speed(1024.0 * 1024.0), "1.00 MiB/s");
        assert_eq!(format_eta(None), "—");
        assert_eq!(format_eta(Some(42)), "42s");
        assert_eq!(format_eta(Some(125)), "2m 05s");
        assert_eq!(format_eta(Some(3725)), "1h 02m");
        assert_eq!(slugify_id("My Backup Drive!"), "my-backup-drive");
        assert_eq!(file_category(Some("pdf")), "Documents");
        assert_eq!(file_category(Some("rs")), "Code & Data");
        assert_eq!(file_category(Some("png")), "Images");
    }
}
