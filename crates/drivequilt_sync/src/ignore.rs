//! `.gitignore`-style ignore pattern matcher backed by `globset`.

use globset::{GlobBuilder, GlobMatcher};

use crate::error::{SyncError, SyncResult};

/// Default built-in ignore patterns applied to every sync pair unless overridden.
pub const DEFAULT_IGNORE_PATTERNS: &[&str] = &[
    "*.tmp",
    "*.part",
    "Thumbs.db",
    ".DS_Store",
    ".drivequilt-stage/",
    "desktop.ini",
];

#[derive(Debug, Clone)]
struct IgnoreRule {
    negated: bool,
    dir_only: bool,
    matcher: GlobMatcher,
}

/// Compiled `.gitignore`-style ignore rule set supporting defaults, custom globs,
/// directory-only patterns (trailing `/`), root-anchored patterns (leading `/`),
/// and negation rules (leading `!`).
#[derive(Debug, Clone)]
pub struct IgnoreMatcher {
    raw_patterns: Vec<String>,
    rules: Vec<IgnoreRule>,
}

impl Default for IgnoreMatcher {
    fn default() -> Self {
        // Default patterns are statically verified in unit tests.
        match Self::from_patterns(DEFAULT_IGNORE_PATTERNS.iter().copied()) {
            Ok(matcher) => matcher,
            Err(_) => Self {
                raw_patterns: Vec::new(),
                rules: Vec::new(),
            },
        }
    }
}

impl IgnoreMatcher {
    /// Builds an [`IgnoreMatcher`] combining [`DEFAULT_IGNORE_PATTERNS`] with
    /// caller-supplied custom `.gitignore`-style globs.
    pub fn with_defaults<I, S>(custom_patterns: I) -> SyncResult<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut combined: Vec<String> = DEFAULT_IGNORE_PATTERNS
            .iter()
            .map(|p| (*p).to_owned())
            .collect();
        for pattern in custom_patterns {
            combined.push(pattern.as_ref().to_owned());
        }
        Self::from_patterns(combined)
    }

    /// Builds an [`IgnoreMatcher`] using only the provided patterns (no defaults).
    pub fn from_patterns<I, S>(patterns: I) -> SyncResult<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut raw_patterns = Vec::new();
        let mut rules = Vec::new();

        for item in patterns {
            let original = item.as_ref();
            raw_patterns.push(original.to_owned());
            if let Some(compiled) = compile_rule(original)? {
                rules.extend(compiled);
            }
        }

        Ok(Self {
            raw_patterns,
            rules,
        })
    }

    /// Returns the original pattern list used to construct this matcher.
    #[must_use]
    pub fn patterns(&self) -> &[String] {
        &self.raw_patterns
    }

    /// Returns `true` if `rel_path` (normalized relative path inside a sync root)
    /// should be ignored according to the compiled rules.
    ///
    /// Also checks every ancestor directory segment so files inside an ignored
    /// directory (such as `.drivequilt-stage/tmp.bin` or `target/debug/app`)
    /// are excluded consistently.
    #[must_use]
    pub fn is_ignored(&self, rel_path: &str, is_dir: bool) -> bool {
        let normalized = normalize_rel_path(rel_path);
        if normalized.is_empty() {
            return false;
        }

        // Check ancestor directories first; if any parent dir is ignored, skip children
        // unless the child path itself matches an explicit negation rule.
        let mut ignored = false;
        let parts: Vec<&str> = normalized.split('/').collect();
        for depth in 1..parts.len() {
            let prefix = parts[..depth].join("/");
            if self.matches_single(&prefix, true) {
                ignored = true;
                break;
            }
        }

        if ignored {
            return !self.is_explicitly_unignored(&normalized, is_dir);
        }

        self.matches_single(&normalized, is_dir)
    }

    /// Convenience helper treating `rel_path` as a file path.
    #[must_use]
    pub fn is_path_ignored(&self, rel_path: &str) -> bool {
        self.is_ignored(rel_path, false)
    }

    fn matches_single(&self, normalized: &str, is_dir: bool) -> bool {
        let mut matched = false;
        for rule in &self.rules {
            if rule.dir_only && !is_dir {
                continue;
            }
            if rule.matcher.is_match(normalized) {
                matched = !rule.negated;
            }
        }
        matched
    }

    fn is_explicitly_unignored(&self, normalized: &str, is_dir: bool) -> bool {
        let mut unignored = false;
        for rule in &self.rules {
            if rule.dir_only && !is_dir {
                continue;
            }
            if rule.matcher.is_match(normalized) {
                unignored = rule.negated;
            }
        }
        unignored
    }
}

fn compile_rule(raw: &str) -> SyncResult<Option<Vec<IgnoreRule>>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return Ok(None);
    }

    let (negated, after_bang) = if let Some(rest) = trimmed.strip_prefix('!') {
        (true, rest)
    } else {
        (false, trimmed)
    };

    let normalized = after_bang.replace('\\', "/");
    let (dir_only, without_trailing) = if let Some(rest) = normalized.strip_suffix('/') {
        (true, rest)
    } else {
        (false, normalized.as_str())
    };

    if without_trailing.is_empty() {
        return Ok(None);
    }

    let (anchored, body) = if let Some(rest) = without_trailing.strip_prefix('/') {
        (true, rest)
    } else {
        (false, without_trailing)
    };

    if body.is_empty() {
        return Ok(None);
    }

    let has_inner_slash = body.contains('/');
    let mut patterns_to_compile = Vec::with_capacity(2);
    if anchored || has_inner_slash {
        patterns_to_compile.push(body.to_owned());
        if dir_only {
            patterns_to_compile.push(format!("{body}/**"));
        }
    } else {
        patterns_to_compile.push(body.to_owned());
        patterns_to_compile.push(format!("**/{body}"));
        if dir_only {
            patterns_to_compile.push(format!("{body}/**"));
            patterns_to_compile.push(format!("**/{body}/**"));
        }
    }

    let mut out = Vec::with_capacity(patterns_to_compile.len());
    for (idx, glob_str) in patterns_to_compile.iter().enumerate() {
        let glob = GlobBuilder::new(glob_str)
            .literal_separator(true)
            .build()
            .map_err(|err| SyncError::InvalidPattern {
                pattern: raw.to_owned(),
                reason: err.to_string(),
            })?;
        // For directory-only patterns, the `/ ** ` expansion matches child files directly.
        let rule_dir_only = dir_only && !glob_str.ends_with("/**") && idx < 2;
        out.push(IgnoreRule {
            negated,
            dir_only: rule_dir_only,
            matcher: glob.compile_matcher(),
        });
    }

    Ok(Some(out))
}

/// Normalizes a relative path to forward slashes without leading or trailing slashes.
#[must_use]
pub fn normalize_rel_path(raw: &str) -> String {
    raw.replace('\\', "/")
        .split('/')
        .filter(|seg| !seg.is_empty() && *seg != ".")
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_patterns_match_expected_junk() {
        let matcher = IgnoreMatcher::default();
        assert!(matcher.is_ignored("draft.tmp", false));
        assert!(matcher.is_ignored("a/b/cache.part", false));
        assert!(matcher.is_ignored("photos/Thumbs.db", false));
        assert!(matcher.is_ignored(".DS_Store", false));
        assert!(matcher.is_ignored("docs/desktop.ini", false));
        assert!(matcher.is_ignored(".drivequilt-stage", true));
        assert!(matcher.is_ignored(".drivequilt-stage/abc.bin", false));
        assert!(!matcher.is_ignored("docs/report.pdf", false));
        assert!(!matcher.is_ignored("tmp/notes.txt", false));
    }

    #[test]
    fn custom_patterns_anchored_dir_and_negation() {
        let matcher = IgnoreMatcher::with_defaults([
            "node_modules/",
            "/root-only.log",
            "*.log",
            "!keep.log",
            "# comment line",
            "   ",
        ])
        .expect("valid patterns");

        assert!(matcher.is_ignored("app/node_modules", true));
        assert!(matcher.is_ignored("app/node_modules/pkg/index.js", false));
        assert!(matcher.is_ignored("root-only.log", false));
        assert!(matcher.is_ignored("sub/debug.log", false));
        assert!(!matcher.is_ignored("sub/keep.log", false));
        assert!(matcher.is_ignored("notes.tmp", false));
    }

    #[test]
    fn invalid_glob_returns_error() {
        let res = IgnoreMatcher::from_patterns(["[unclosed"]);
        assert!(matches!(res, Err(SyncError::InvalidPattern { .. })));
    }
}
