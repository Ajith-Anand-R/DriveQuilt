//! Minimal identity translation shim for vendored `rf-core-lite`.
//! Returns the English source string directly without pulling GUI localization crates.

#[inline]
pub fn tr(s: &str) -> &str {
    s
}

#[inline]
pub fn tr_fmt(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = template.to_owned();
    for (k, v) in args {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}
