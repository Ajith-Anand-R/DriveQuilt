//! Minimal identity translation shim for vendored `rf-win-ops`.

#[inline]
pub fn tr(s: &str) -> &str {
    s
}
