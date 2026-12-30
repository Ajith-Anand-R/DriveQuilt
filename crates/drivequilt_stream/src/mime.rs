//! Lightweight MIME content-type inference for media and document streaming.

use drivequilt_core::ProviderPath;

/// Resolves an HTTP `Content-Type` header value using provider metadata first,
/// falling back to a safe extension table and `application/octet-stream`.
#[must_use]
pub(crate) fn resolve_content_type(path: &ProviderPath, hint: Option<&str>) -> String {
    if let Some(h) = hint.map(str::trim).filter(|s| !s.is_empty())
        && !h.eq_ignore_ascii_case("application/octet-stream")
    {
        return h.to_owned();
    }

    let ext = path
        .file_name()
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, ext)| ext.to_ascii_lowercase());

    let inferred = match ext.as_deref() {
        Some("mp4" | "m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mkv") => "video/x-matroska",
        Some("mov") => "video/quicktime",
        Some("avi") => "video/x-msvideo",
        Some("mp3") => "audio/mpeg",
        Some("m4a" | "aac") => "audio/mp4",
        Some("flac") => "audio/flac",
        Some("ogg" | "oga") => "audio/ogg",
        Some("ogv") => "video/ogg",
        Some("opus") => "audio/opus",
        Some("wav") => "audio/wav",
        Some("pdf") => "application/pdf",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("avif") => "image/avif",
        Some("txt" | "md" | "log") => "text/plain; charset=utf-8",
        Some("json") => "application/json",
        Some("csv") => "text/csv; charset=utf-8",
        Some("srt" | "vtt") => "text/vtt; charset=utf-8",
        _ => "application/octet-stream",
    };

    inferred.to_owned()
}
