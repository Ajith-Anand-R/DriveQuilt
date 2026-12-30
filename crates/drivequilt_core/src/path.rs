//! Safe virtual namespace paths and provider-relative paths.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{DriveQuiltError, ProviderId};

/// Windows reserved device basenames (case-insensitive, with or without extension).
const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Validates a single normalized path segment (no slashes, traversal, NUL, or control chars).
fn validate_segment(
    segment: &str,
    full_path: &str,
    is_virtual: bool,
) -> Result<(), DriveQuiltError> {
    let make_err = |reason: String| {
        if is_virtual {
            DriveQuiltError::InvalidVirtualPath {
                path: full_path.to_owned(),
                reason,
            }
        } else {
            DriveQuiltError::InvalidProviderPath {
                path: full_path.to_owned(),
                reason,
            }
        }
    };

    if segment.is_empty() {
        return Err(make_err("path contains empty segment".to_owned()));
    }
    if segment == "." || segment == ".." {
        return Err(make_err(format!(
            "path traversal segment '{segment}' is not allowed"
        )));
    }
    if segment.contains('\0') {
        return Err(make_err("path contains NUL byte".to_owned()));
    }
    if segment.chars().any(|c| c.is_ascii_control()) {
        return Err(make_err("path contains ASCII control character".to_owned()));
    }
    if segment.contains('\\') {
        return Err(make_err(
            "backslash '\\' is not allowed inside virtual or provider paths".to_owned(),
        ));
    }
    Ok(())
}

/// Returns `true` if a filename segment would be unsafe/reserved on Windows filesystems.
#[must_use]
pub fn is_windows_unsafe_segment(segment: &str) -> bool {
    if segment.ends_with('.') || segment.ends_with(' ') {
        return true;
    }
    if segment.contains(':') {
        return true;
    }
    if segment
        .chars()
        .any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
    {
        return true;
    }
    let stem = segment.split('.').next().unwrap_or(segment);
    WINDOWS_RESERVED_NAMES
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
}

/// A validated, normalized relative path inside a single storage provider.
///
/// - Root is represented as `""` (empty string) and formatted as `"/"`.
/// - Non-root paths never start or end with `/` (e.g., `"reports/2026/summary.pdf"`).
/// - Segments are separated strictly by `/`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProviderPath(String);

impl ProviderPath {
    /// Returns the provider root path.
    #[must_use]
    pub const fn root() -> Self {
        Self(String::new())
    }

    /// Parses and normalizes a provider-relative path.
    ///
    /// Accepts `""`, `"/"`, `"/a/b/"`, `"a/b"`, and collapses redundant slashes
    /// while rejecting traversal (`..`, `.`), backslashes, NUL bytes, and control characters.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, DriveQuiltError> {
        let input = raw.as_ref();
        if input.contains('\0') {
            return Err(DriveQuiltError::InvalidProviderPath {
                path: input.to_owned(),
                reason: "path contains NUL byte".to_owned(),
            });
        }
        if input.contains('\\') {
            return Err(DriveQuiltError::InvalidProviderPath {
                path: input.to_owned(),
                reason: "backslash '\\' is not allowed; use '/' separators".to_owned(),
            });
        }
        let trimmed = input.trim_matches('/');
        if trimmed.is_empty() {
            return Ok(Self::root());
        }

        let mut normalized = Vec::new();
        for segment in trimmed.split('/') {
            if segment.is_empty() {
                continue;
            }
            validate_segment(segment, input, false)?;
            normalized.push(segment);
        }
        Ok(Self(normalized.join("/")))
    }

    /// Returns `true` if this path represents the provider root.
    #[must_use]
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns the normalized relative string (`""` for root).
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the normalized string with a trailing slash for directories (`""` for root).
    #[must_use]
    pub fn as_opendal_dir(&self) -> String {
        if self.0.is_empty() {
            "/".to_owned()
        } else {
            format!("{}/", self.0)
        }
    }

    /// Iterates over individual validated path segments.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|s| !s.is_empty())
    }

    /// Returns the final filename or directory name, or `None` for the root path.
    #[must_use]
    pub fn file_name(&self) -> Option<&str> {
        if self.0.is_empty() {
            None
        } else {
            self.0.rsplit('/').next()
        }
    }

    /// Returns the parent directory path, or `None` if already at root.
    #[must_use]
    pub fn parent(&self) -> Option<Self> {
        if self.0.is_empty() {
            return None;
        }
        match self.0.rsplit_once('/') {
            Some((dir, _)) => Some(Self(dir.to_owned())),
            None => Some(Self::root()),
        }
    }

    /// Joins a validated child segment or relative path onto this path.
    pub fn join(&self, child: impl AsRef<str>) -> Result<Self, DriveQuiltError> {
        let child_path = Self::parse(child)?;
        if child_path.is_root() {
            return Ok(self.clone());
        }
        if self.is_root() {
            return Ok(child_path);
        }
        Ok(Self(format!("{}/{}", self.0, child_path.0)))
    }

    /// Validates that every segment is safe to materialize on Windows filesystems.
    pub fn ensure_windows_safe(&self) -> Result<(), DriveQuiltError> {
        for segment in self.segments() {
            if is_windows_unsafe_segment(segment) {
                return Err(DriveQuiltError::InvalidProviderPath {
                    path: self.0.clone(),
                    reason: format!("segment '{segment}' is reserved or invalid on Windows"),
                });
            }
        }
        Ok(())
    }
}

impl Default for ProviderPath {
    fn default() -> Self {
        Self::root()
    }
}

impl fmt::Display for ProviderPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            f.write_str("/")
        } else {
            write!(f, "/{}", self.0)
        }
    }
}

impl FromStr for ProviderPath {
    type Err = DriveQuiltError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl TryFrom<String> for ProviderPath {
    type Error = DriveQuiltError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(value)
    }
}

impl From<ProviderPath> for String {
    fn from(path: ProviderPath) -> Self {
        path.0
    }
}

/// An absolute path in the unified `DriveQuilt` namespace (e.g., `/documents/notes.txt`).
///
/// The first segment identifies the registered [`ProviderId`], and the remaining
/// segments form the [`ProviderPath`] inside that provider.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct VirtualPath(String);

impl VirtualPath {
    /// Returns the namespace root `/`.
    #[must_use]
    pub fn root() -> Self {
        Self("/".to_owned())
    }

    /// Parses and normalizes an absolute virtual path.
    ///
    /// - Must start with `/`.
    /// - Redundant slashes are collapsed (`//documents//a.txt` -> `/documents/a.txt`).
    /// - Rejects `.`, `..`, `\`, NUL bytes, and ASCII control characters.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, DriveQuiltError> {
        let input = raw.as_ref();
        if !input.starts_with('/') {
            return Err(DriveQuiltError::InvalidVirtualPath {
                path: input.to_owned(),
                reason: "virtual path must start with '/'".to_owned(),
            });
        }
        if input.contains('\0') {
            return Err(DriveQuiltError::InvalidVirtualPath {
                path: input.to_owned(),
                reason: "path contains NUL byte".to_owned(),
            });
        }
        if input.contains('\\') {
            return Err(DriveQuiltError::InvalidVirtualPath {
                path: input.to_owned(),
                reason: "backslash '\\' is not allowed; use '/' separators".to_owned(),
            });
        }

        let mut segments = Vec::new();
        for segment in input.split('/') {
            if segment.is_empty() {
                continue;
            }
            validate_segment(segment, input, true)?;
            segments.push(segment);
        }

        if segments.is_empty() {
            Ok(Self::root())
        } else {
            Ok(Self(format!("/{}", segments.join("/"))))
        }
    }

    /// Builds a virtual path from a [`ProviderId`] and [`ProviderPath`].
    #[must_use]
    pub fn from_parts(provider: &ProviderId, path: &ProviderPath) -> Self {
        if path.is_root() {
            Self(format!("/{provider}"))
        } else {
            Self(format!("/{provider}/{}", path.as_str()))
        }
    }

    /// Returns `true` if this path is the namespace root `/`.
    #[must_use]
    pub fn is_root(&self) -> bool {
        self.0 == "/"
    }

    /// Returns the normalized path string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Splits a non-root virtual path into its `(ProviderId, ProviderPath)`.
    ///
    /// Returns `Ok(None)` for the namespace root `/`.
    pub fn resolve(&self) -> Result<Option<(ProviderId, ProviderPath)>, DriveQuiltError> {
        if self.is_root() {
            return Ok(None);
        }
        let without_leading = self.0.trim_start_matches('/');
        let (provider_raw, rest) = match without_leading.split_once('/') {
            Some((p, r)) => (p, r),
            None => (without_leading, ""),
        };
        let provider = ProviderId::new(provider_raw)?;
        let provider_path = ProviderPath::parse(rest)?;
        Ok(Some((provider, provider_path)))
    }

    /// Returns the final segment name, or `None` for `/`.
    #[must_use]
    pub fn file_name(&self) -> Option<&str> {
        if self.is_root() {
            None
        } else {
            self.0.rsplit('/').next()
        }
    }

    /// Returns the parent directory path, or `None` for `/`.
    #[must_use]
    pub fn parent(&self) -> Option<Self> {
        if self.is_root() {
            return None;
        }
        let trimmed = self.0.trim_start_matches('/');
        match trimmed.rsplit_once('/') {
            Some((dir, _)) => Some(Self(format!("/{dir}"))),
            None => Some(Self::root()),
        }
    }

    /// Joins a validated relative child path onto this virtual path.
    pub fn join(&self, child: impl AsRef<str>) -> Result<Self, DriveQuiltError> {
        let rel = ProviderPath::parse(child)?;
        if rel.is_root() {
            return Ok(self.clone());
        }
        if self.is_root() {
            return Ok(Self(format!("/{}", rel.as_str())));
        }
        Ok(Self(format!("{}/{}", self.0, rel.as_str())))
    }
}

impl fmt::Display for VirtualPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for VirtualPath {
    type Err = DriveQuiltError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl TryFrom<String> for VirtualPath {
    type Error = DriveQuiltError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(value)
    }
}

impl From<VirtualPath> for String {
    fn from(path: VirtualPath) -> Self {
        path.0
    }
}
