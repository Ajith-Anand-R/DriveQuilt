//! Bulk rename engine: pure name computation, validation, swap-safe planning, execution & undo.
//!
//! Adapted from MIT-licensed `RustyFiles` (`gelenmedya/rustyfiles` @
//! `03ba0a3b34fe286dcbbce846059f08ed0445d697`, `crates/rf-core/src/rename.rs`).
//!
//! Copyright (c) 2026 Özer Güzel (gelenmedya) — MIT License.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use regex::RegexBuilder;

use crate::error::{NativeOpError, NativeOpResult};
use crate::types::RenameUndoPair;

/// Input descriptor for one item participating in a bulk rename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameItem {
    /// Current filename (basename only).
    pub name: String,
    /// True if directory (extensions are not split for directories).
    pub is_dir: bool,
    /// Last modification timestamp (epoch ms, used by `{date}`).
    pub modified_ms: i64,
    /// Creation timestamp (epoch ms, used by `{created}`; 0 when unknown).
    pub created_ms: i64,
}

impl RenameItem {
    /// Creates a rename item with optional modified time.
    #[must_use]
    pub fn new(name: impl Into<String>, is_dir: bool, modified_ms: i64) -> Self {
        Self {
            name: name.into(),
            is_dir,
            modified_ms,
            created_ms: 0,
        }
    }

    /// Attaches creation timestamp (for `{created}`).
    #[must_use]
    pub fn with_created(mut self, created_ms: i64) -> Self {
        self.created_ms = created_ms;
        self
    }
}

/// Case transformation mode for [`RenameMode::Case`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseKind {
    /// lowercase
    Lower,
    /// UPPERCASE
    Upper,
    /// Title Case
    Title,
}

/// Bulk rename transformation mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameMode {
    /// Literal or regex find-and-replace.
    FindReplace {
        /// Pattern or literal substring to match.
        find: String,
        /// Replacement text (supports `$1` capture groups when `regex = true`).
        replace: String,
        /// Match ignoring ASCII/Unicode case.
        case_insensitive: bool,
        /// Interpret `find` as a regular expression.
        regex: bool,
    },
    /// Template expansion: `{n}`, `{n:03}`, `{name}`, `{ext}`, `{date}`, `{created}`, `{today}`.
    Pattern {
        /// Pattern string.
        pattern: String,
        /// Starting counter value.
        start: i64,
        /// Counter step per item.
        step: i64,
    },
    /// Convert stem (or full name) casing.
    Case(CaseKind),
    /// Add prefix and/or suffix.
    PrefixSuffix {
        /// Text prepended to stem (or full name).
        prefix: String,
        /// Text appended to stem (or full name).
        suffix: String,
    },
    /// Explicit per-item override names (`None` leaves item unchanged).
    Names(Vec<Option<String>>),
}

/// Full specification for a bulk rename preview/plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameSpec {
    /// Transformation to apply.
    pub mode: RenameMode,
    /// Apply transformation to the full filename including extension (default `false`: stem only).
    pub include_ext: bool,
    /// Sibling filenames NOT in the batch (checked case-insensitively for collisions).
    pub existing: Vec<String>,
}

impl RenameSpec {
    /// Creates a spec with default settings (stem only, no external siblings).
    #[must_use]
    pub fn new(mode: RenameMode) -> Self {
        Self {
            mode,
            include_ext: false,
            existing: Vec::new(),
        }
    }
}

/// Per-item validation failure during bulk rename computation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RenameError {
    /// Resulting filename is empty or whitespace-only.
    #[error("name cannot be empty")]
    Empty,
    /// Contains Windows-forbidden characters or ASCII control characters.
    #[error("invalid character: < > : \" / \\ | ? * or control character")]
    InvalidChars,
    /// Ends with a trailing dot or space.
    #[error("name cannot end with a dot or space")]
    TrailingDotSpace,
    /// Matches a reserved Windows device name (`CON`, `NUL`, `COM1`, ...).
    #[error("reserved Windows device name")]
    Reserved,
    /// Exceeds 255 UTF-16 code units.
    #[error("name exceeds 255 UTF-16 code units")]
    TooLong,
    /// Collides with another item's computed target name.
    #[error("another item in the batch produces the same name")]
    Duplicate,
    /// Collides with an existing sibling file not in the batch.
    #[error("an item with this name already exists in the folder")]
    Exists,
    /// Regex failed to compile.
    #[error("invalid regular expression: {0}")]
    BadRegex(String),
}

/// Windows reserved device names (including `CONIN$`/`CONOUT$` and superscript digits).
const RESERVED: [&str; 32] = [
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM0", "COM1", "COM2", "COM3", "COM4",
    "COM5", "COM6", "COM7", "COM8", "COM9", "COM¹", "COM²", "COM³", "LPT0", "LPT1", "LPT2", "LPT3",
    "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "LPT¹", "LPT²", "LPT³",
];

/// Splits `(stem, ext_with_dot)`. Directories and leading-dot dotfiles keep the full name as stem.
#[must_use]
pub fn split_ext(name: &str, is_dir: bool) -> (&str, &str) {
    if is_dir {
        return (name, "");
    }
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// Returns `true` when `name` is a reserved Windows device name.
#[must_use]
pub fn is_device_name(name: &str) -> bool {
    let base = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_uppercase();
    RESERVED.contains(&base.as_str())
}

/// Validates a single filename against cross-platform and Windows safety rules.
pub fn validate(name: &str) -> Result<(), RenameError> {
    if name.trim().is_empty() {
        return Err(RenameError::Empty);
    }
    if name.chars().any(|c| {
        matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 32
    }) {
        return Err(RenameError::InvalidChars);
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(RenameError::TrailingDotSpace);
    }
    if is_device_name(name) {
        return Err(RenameError::Reserved);
    }
    if name.encode_utf16().count() > 255 {
        return Err(RenameError::TooLong);
    }
    Ok(())
}

/// Finds the first available `"stem (2).ext"`, `"stem (3).ext"`, ... not rejected by `taken`.
#[must_use]
pub fn free_name(name: &str, is_dir: bool, taken: impl Fn(&str) -> bool) -> Option<String> {
    let (stem, ext) = split_ext(name, is_dir);
    (2..10_000u32).find_map(|n| {
        let tail = format!(" ({n}){ext}");
        let tail_u16 = tail.encode_utf16().count();
        if tail_u16 > 255 {
            return None;
        }
        let mut room = 255usize.saturating_sub(tail_u16);
        let short: String = stem
            .chars()
            .take_while(|c| {
                let left = room.checked_sub(c.len_utf16());
                room = left.unwrap_or(0);
                left.is_some()
            })
            .collect();
        let candidate = format!("{}{tail}", short.trim_end());
        (!taken(&candidate)).then_some(candidate)
    })
}

/// Replaces Windows-forbidden characters with safe alternatives and trims trailing dots/spaces.
#[must_use]
pub fn tidy_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut joined = false;
    for c in name.chars() {
        if c == ' ' && joined && out.ends_with(' ') {
            continue;
        }
        joined = matches!(c, ':' | '*' | '?' | '<' | '>') || (c as u32) < 0x20;
        match c {
            ':' => out.push_str(if out.ends_with(' ') { "- " } else { " - " }),
            '/' | '\\' | '|' => out.push('-'),
            '"' => out.push('\''),
            '*' | '?' | '<' | '>' => {}
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    let name = out.trim_start().trim_end_matches([' ', '.']);
    match name.rfind('.') {
        Some(dot) if name[..dot].ends_with(' ') && !name[..dot].trim_end().is_empty() => {
            format!("{}{}", name[..dot].trim_end(), &name[dot..])
        }
        _ => name.to_owned(),
    }
}

/// Expands `{token}` placeholders in `pattern`, keeping unknown or unclosed braces verbatim.
pub fn expand_template(pattern: &str, mut lookup: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let tok = &after[..close];
        if let Some(text) = lookup(tok) {
            out.push_str(&text);
        } else {
            out.push('{');
            out.push_str(tok);
            out.push('}');
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut word_start = true;
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            if word_start {
                for up in ch.to_uppercase() {
                    out.push(up);
                }
                word_start = false;
            } else {
                for lo in ch.to_lowercase() {
                    out.push(lo);
                }
            }
        } else {
            out.push(ch);
            word_start = true;
        }
    }
    out
}

fn format_date(ms: i64) -> String {
    if ms == 0 {
        return String::new();
    }
    let nanos = i128::from(ms) * 1_000_000;
    time::OffsetDateTime::from_unix_timestamp_nanos(nanos)
        .map(|d| {
            let date = d.date();
            format!(
                "{:04}-{:02}-{:02}",
                date.year(),
                u8::from(date.month()),
                date.day()
            )
        })
        .unwrap_or_default()
}

fn expand_pattern(
    pattern: &str,
    n: i64,
    stem: &str,
    ext: &str,
    modified: &str,
    created: &str,
    today: &str,
) -> String {
    expand_template(pattern, |tok| match tok {
        "name" => Some(stem.to_owned()),
        "ext" => Some(ext.trim_start_matches('.').to_owned()),
        "date" => Some(modified.to_owned()),
        "created" => Some(created.to_owned()),
        "today" => Some(today.to_owned()),
        "n" => Some(n.to_string()),
        t if t.starts_with("n:") => t[2..]
            .parse::<usize>()
            .ok()
            .map(|w| format!("{n:0w$}", w = w.min(32))),
        _ => None,
    })
}

fn fold_key(s: &str) -> String {
    s.to_lowercase()
}

/// Computes the proposed new name (or validation error) for every input item.
///
/// Unchanged items that keep their exact original name are permitted even if they share
/// case-insensitive collisions with unchanged siblings (matches `RustyFiles` #5754 fix).
#[must_use]
pub fn compute(items: &[RenameItem], spec: &RenameSpec) -> Vec<Result<String, RenameError>> {
    let now = time::OffsetDateTime::now_utc().date();
    let today = format!(
        "{:04}-{:02}-{:02}",
        now.year(),
        u8::from(now.month()),
        now.day()
    );
    let compiled = match &spec.mode {
        RenameMode::FindReplace {
            find,
            case_insensitive,
            regex,
            ..
        } if !find.is_empty() => {
            let pat = if *regex {
                find.clone()
            } else {
                regex::escape(find)
            };
            match RegexBuilder::new(&pat)
                .case_insensitive(*case_insensitive)
                .build()
            {
                Ok(re) => Some(re),
                Err(e) => {
                    let msg = e.to_string().lines().last().unwrap_or("").trim().to_owned();
                    return vec![Err(RenameError::BadRegex(msg)); items.len()];
                }
            }
        }
        _ => None,
    };

    let mut results: Vec<Result<String, RenameError>> = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let (stem, ext) = if spec.include_ext {
            (item.name.as_str(), "")
        } else {
            split_ext(&item.name, item.is_dir)
        };

        let new_name = match &spec.mode {
            RenameMode::FindReplace { replace, regex, .. } => {
                if let Some(re) = &compiled {
                    let replaced = if *regex {
                        re.replace_all(stem, replace.as_str()).into_owned()
                    } else {
                        re.replace_all(stem, regex::NoExpand(replace.as_str()))
                            .into_owned()
                    };
                    format!("{replaced}{ext}")
                } else {
                    item.name.clone()
                }
            }
            RenameMode::Pattern {
                pattern,
                start,
                step,
            } => {
                let n = start.saturating_add(step.saturating_mul(i64::try_from(idx).unwrap_or(0)));
                let modified = format_date(item.modified_ms);
                let created = format_date(item.created_ms);
                let base = expand_pattern(pattern, n, stem, ext, &modified, &created, &today);
                format!("{base}{ext}")
            }
            RenameMode::Case(kind) => {
                let transformed = match kind {
                    CaseKind::Lower => stem.to_lowercase(),
                    CaseKind::Upper => stem.to_uppercase(),
                    CaseKind::Title => title_case(stem),
                };
                format!("{transformed}{ext}")
            }
            RenameMode::PrefixSuffix { prefix, suffix } => {
                format!("{prefix}{stem}{suffix}{ext}")
            }
            RenameMode::Names(names) => match names.get(idx).and_then(Option::as_deref) {
                Some(override_name) => format!("{override_name}{ext}"),
                None => item.name.clone(),
            },
        };

        // Items that remain unchanged are not flagged as errors for pre-existing quirks.
        if new_name == item.name {
            results.push(Ok(new_name));
            continue;
        }
        match validate(&new_name) {
            Ok(()) => results.push(Ok(new_name)),
            Err(e) => results.push(Err(e)),
        }
    }

    // Collision detection against existing non-batch siblings and within the batch.
    let existing_keys: HashSet<String> = spec.existing.iter().map(|s| fold_key(s)).collect();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for (idx, res) in results.iter().enumerate() {
        if let Ok(name) = res {
            // Only count items that changed or share a target with a changed item.
            let _ = idx;
            *counts.entry(fold_key(name)).or_insert(0) += 1;
        }
    }

    let changed_keys: HashSet<String> = results
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let name = r.as_ref().ok()?;
            (name != &items[i].name).then(|| fold_key(name))
        })
        .collect();

    for (i, res) in results.iter_mut().enumerate() {
        let Ok(name) = res.as_ref() else { continue };
        let changed = name != &items[i].name;
        let k = fold_key(name);
        if changed && existing_keys.contains(&k) {
            *res = Err(RenameError::Exists);
        } else if changed_keys.contains(&k) && counts.get(&k).copied().unwrap_or(0) > 1 {
            *res = Err(RenameError::Duplicate);
        }
    }

    results
}

/// One single rename step emitted by [`plan_swaps`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameStep {
    /// Current filename inside the directory.
    pub from: String,
    /// Target filename inside the directory.
    pub to: String,
}

/// Turns `(old_name, new_name)` pairs into a swap-safe ordered sequence of rename steps.
///
/// Cycles (e.g., `a -> b`, `b -> a`) and case-only renames (`file -> FILE`) are routed
/// through unique temporary names so no file is ever overwritten or collides mid-batch.
#[must_use]
pub fn plan_swaps(pairs: &[(String, String)], tag: &str) -> Vec<RenameStep> {
    let active: Vec<(&str, &str)> = pairs
        .iter()
        .filter(|(a, b)| a != b)
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    if active.is_empty() {
        return Vec::new();
    }

    let mut pending: Vec<(String, String)> = active
        .iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect();
    let mut steps = Vec::with_capacity(pending.len() + 2);
    let mut occupied: HashSet<String> = active.iter().map(|(a, _)| fold_key(a)).collect();
    let mut temp_idx = 0usize;

    while !pending.is_empty() {
        // Prefer any step whose destination is currently unoccupied (or case-only self-rename).
        let ready = pending.iter().position(|(from, to)| {
            let fk = fold_key(from);
            let tk = fold_key(to);
            tk == fk || !occupied.contains(&tk)
        });
        if let Some(pos) = ready {
            let (from, to) = pending.remove(pos);
            occupied.remove(&fold_key(&from));
            occupied.insert(fold_key(&to));
            steps.push(RenameStep { from, to });
        } else {
            // Break cycle by moving the first pending item to a temporary name.
            let (from, final_to) = pending.remove(0);
            let tmp = format!(".dq-ren-{tag}-{temp_idx}.tmp");
            temp_idx += 1;
            occupied.remove(&fold_key(&from));
            occupied.insert(fold_key(&tmp));
            steps.push(RenameStep {
                from,
                to: tmp.clone(),
            });
            pending.push((tmp, final_to));
        }
    }

    steps
}

/// Executes a swap-safe bulk rename inside `dir`, returning undo pairs on success.
///
/// If any step fails mid-way, already-executed steps are rolled back in reverse order.
pub fn apply_bulk_rename(
    dir: &Path,
    pairs: &[(String, String)],
) -> NativeOpResult<Vec<RenameUndoPair>> {
    let tag = format!("{}", std::process::id());
    let steps = plan_swaps(pairs, &tag);
    if steps.is_empty() {
        return Ok(Vec::new());
    }

    let mut applied: Vec<RenameStep> = Vec::with_capacity(steps.len());
    for step in &steps {
        let from_p = dir.join(&step.from);
        let to_p = dir.join(&step.to);
        if let Err(err) = crate::rename_raw(&from_p, &to_p) {
            // Roll back completed steps in reverse order so the folder remains consistent.
            for done in applied.iter().rev() {
                let _ = crate::rename_raw(&dir.join(&done.to), &dir.join(&done.from));
            }
            return Err(NativeOpError::from_io(
                format!("rename '{}' -> '{}'", step.from, step.to),
                from_p,
                err,
            ));
        }
        applied.push(step.clone());
    }

    Ok(pairs
        .iter()
        .filter(|(a, b)| a != b)
        .map(|(a, b)| RenameUndoPair {
            from: dir.join(a),
            to: dir.join(b),
        })
        .collect())
}

/// Reverses a previous [`apply_bulk_rename`] using swap-safe planning.
pub fn undo_bulk_rename(undo_pairs: &[RenameUndoPair]) -> NativeOpResult<usize> {
    if undo_pairs.is_empty() {
        return Ok(0);
    }
    let dir: PathBuf = undo_pairs[0]
        .to
        .parent()
        .ok_or_else(|| NativeOpError::InvalidName {
            reason: "undo path has no parent directory".to_owned(),
        })?
        .to_path_buf();
    let reversed: Vec<(String, String)> = undo_pairs
        .iter()
        .filter_map(|p| {
            let from = p.to.file_name()?.to_string_lossy().into_owned();
            let to = p.from.file_name()?.to_string_lossy().into_owned();
            Some((from, to))
        })
        .collect();
    let count = reversed.len();
    let _ = apply_bulk_rename(&dir, &reversed)?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_typed_one_by_one_and_swaps() {
        let items = [
            RenameItem::new("a.jpg", false, 0),
            RenameItem::new("b.jpg", false, 0),
            RenameItem::new("v1.2", true, 0),
        ];
        let mut spec = RenameSpec::new(RenameMode::Names(vec![
            Some("b".into()),
            Some("a".into()),
            Some("v1.3".into()),
        ]));
        spec.existing = vec!["Taken.jpg".into()];
        assert_eq!(
            compute(&items, &spec),
            vec![Ok("b.jpg".into()), Ok("a.jpg".into()), Ok("v1.3".into())]
        );
    }

    #[test]
    fn tidy_name_replaces_windows_invalid_chars() {
        assert_eq!(
            tidy_name("Report: draft 2026?.txt"),
            "Report - draft 2026.txt"
        );
        assert_eq!(tidy_name("Notes: Q4 \"final\""), "Notes - Q4 'final'");
        assert_eq!(tidy_name("AC/DC 1\\2 | live"), "AC-DC 1-2 - live");
        assert_eq!(tidy_name("trailing dots..  "), "trailing dots");
        assert_eq!(tidy_name("doc2   .docx"), "doc2.docx");
    }

    #[test]
    fn pattern_and_collision_checks() {
        let items = [
            RenameItem::new("img1.png", false, 0),
            RenameItem::new("img2.png", false, 0),
        ];
        let spec = RenameSpec::new(RenameMode::Pattern {
            pattern: "photo_{n:03}".into(),
            start: 1,
            step: 1,
        });
        assert_eq!(
            compute(&items, &spec),
            vec![Ok("photo_001.png".into()), Ok("photo_002.png".into())]
        );

        let mut conflict = RenameSpec::new(RenameMode::PrefixSuffix {
            prefix: "x_".into(),
            suffix: String::new(),
        });
        conflict.existing = vec!["X_img1.png".into()];
        assert_eq!(
            compute(&items, &conflict),
            vec![Err(RenameError::Exists), Ok("x_img2.png".into())]
        );
    }

    #[test]
    fn unchanged_case_variants_do_not_block_unrelated_renames() {
        let items = [
            RenameItem::new("Makefile", false, 0),
            RenameItem::new("makefile", false, 0),
            RenameItem::new("IMG_1.png", false, 0),
        ];
        let spec = RenameSpec::new(RenameMode::FindReplace {
            find: "IMG_".into(),
            replace: "Photo ".into(),
            case_insensitive: false,
            regex: false,
        });
        assert_eq!(
            compute(&items, &spec),
            vec![
                Ok("Makefile".into()),
                Ok("makefile".into()),
                Ok("Photo 1.png".into()),
            ]
        );
    }

    #[test]
    fn swap_safe_bulk_rename_and_undo_on_disk() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.txt"), b"alpha").expect("write a");
        std::fs::write(dir.path().join("b.txt"), b"beta").expect("write b");

        let undo = apply_bulk_rename(
            dir.path(),
            &[
                ("a.txt".into(), "b.txt".into()),
                ("b.txt".into(), "a.txt".into()),
            ],
        )
        .expect("swap rename");
        assert_eq!(
            std::fs::read(dir.path().join("a.txt")).expect("read a"),
            b"beta"
        );
        assert_eq!(
            std::fs::read(dir.path().join("b.txt")).expect("read b"),
            b"alpha"
        );

        undo_bulk_rename(&undo).expect("undo swap");
        assert_eq!(
            std::fs::read(dir.path().join("a.txt")).expect("read a"),
            b"alpha"
        );
        assert_eq!(
            std::fs::read(dir.path().join("b.txt")).expect("read b"),
            b"beta"
        );
    }

    #[test]
    fn reserved_device_names_rejected() {
        for bad in ["CON", "con.txt", "NUL", "COM1", "LPT9.log", "COM¹"] {
            assert_eq!(validate(bad), Err(RenameError::Reserved), "{bad}");
        }
        assert!(validate("notes.txt").is_ok());
    }
}
