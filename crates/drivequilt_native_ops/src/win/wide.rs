//! UTF-16 conversion and exact long-path (`\\?\`) prefixing for Win32 file calls.
//!
//! Adapted from MIT-licensed `RustyFiles` (`gelenmedya/rustyfiles` @
//! `03ba0a3b34fe286dcbbce846059f08ed0445d697`, `crates/rf-win/src/wide.rs`).
//!
//! Copyright (c) 2026 Özer Güzel (gelenmedya) — MIT License.

use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf, Prefix};

use crate::rename::is_device_name;

/// Encodes an OS string as a NUL-terminated UTF-16 buffer.
pub(crate) fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

/// Decodes a (possibly NUL-terminated) UTF-16 buffer lossily into a UTF-8 `String`.
pub(crate) fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Adds the `\\?\` (or `\\?\UNC\`) prefix so paths exceeding `MAX_PATH` and trailing
/// dots/spaces are passed literally to Win32 APIs.
pub(crate) fn long_path(p: &Path) -> Vec<u16> {
    let mut raw: Vec<u16> = p.as_os_str().encode_wide().collect();
    for c in &mut raw {
        if *c == u16::from(b'/') {
            *c = u16::from(b'\\');
        }
    }
    let has_prefix = raw.starts_with(&[
        u16::from(b'\\'),
        u16::from(b'\\'),
        u16::from(b'?'),
        u16::from(b'\\'),
    ]);
    let is_unc = raw.starts_with(&[u16::from(b'\\'), u16::from(b'\\')]);
    let mut out: Vec<u16> = Vec::with_capacity(raw.len() + 9);
    if has_prefix {
        out.extend_from_slice(&raw);
    } else if is_unc {
        out.extend(r"\\?\UNC".encode_utf16());
        out.extend_from_slice(&raw[1..]);
    } else {
        out.extend(r"\\?\".encode_utf16());
        out.extend_from_slice(&raw);
    }
    out.push(0);
    out
}

fn ends_with_dot_or_space(name: &OsStr) -> bool {
    if name == OsStr::new(".") || name == OsStr::new("..") {
        return false;
    }
    matches!(
        name.encode_wide().last(),
        Some(c) if c == u16::from(b'.') || c == u16::from(b' ')
    )
}

fn needs_exact_prefix(path: &Path) -> bool {
    let raw = path.as_os_str().as_encoded_bytes();
    if raw.starts_with(br"\\?\") {
        return false;
    }
    if raw.len() >= 240 {
        return true;
    }
    for comp in path.components() {
        match comp {
            Component::Normal(name) => {
                if ends_with_dot_or_space(name) {
                    return true;
                }
                if is_device_name(&name.to_string_lossy()) {
                    return true;
                }
            }
            Component::Prefix(prefix) => {
                if let Prefix::UNC(_, share) | Prefix::VerbatimUNC(_, share) = prefix.kind()
                    && ends_with_dot_or_space(share)
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Returns `path` verbatim when safe, or wrapped in `\\?\` when a component exceeds
/// safe path length, ends with a dot/space, or matches a reserved device name.
pub(crate) fn exact(path: &Path) -> Cow<'_, Path> {
    if !needs_exact_prefix(path) {
        return Cow::Borrowed(path);
    }
    let mut wide_buf = long_path(path);
    if wide_buf.last() == Some(&0) {
        wide_buf.pop();
    }
    Cow::Owned(PathBuf::from(OsString::from_wide(&wide_buf)))
}

/// Builds a double-NUL-terminated UTF-16 path list required by `SHFileOperationW`.
pub(crate) fn double_nul_list(paths: &[PathBuf]) -> Vec<u16> {
    let mut out = Vec::new();
    for p in paths {
        // Note: SHFileOperationW does not accept `\\?\` verbatim prefixes for normal paths.
        out.extend(p.as_os_str().encode_wide());
        out.push(0);
    }
    out.push(0);
    out
}
