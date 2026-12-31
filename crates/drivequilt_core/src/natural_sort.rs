//! Natural filename comparison adapted from **`RustyFiles`** (`MIT`).
//!
//! Source: `https://github.com/gelenmedya/rustyfiles` commit
//! `03ba0a3b34fe286dcbbce846059f08ed0445d697`, `crates/rf-core/src/sort.rs`.
//! Copyright (c) 2026 Özer Güzel (gelenmedya). See `THIRD_PARTY_NOTICES.md`.
//!
//! Pure, zero-dependency, allocation-free on ASCII filenames:
//! - Compares stems before extensions (`report.pdf` sorts before `report_v2.pdf`).
//! - Compares digit runs numerically without integer overflow (`file2` < `file10`).
//! - Preserves dotfiles (`.gitignore`) and version numbers (`1.9.1` < `1.10`).

use std::cmp::Ordering;

/// Compares two filenames in natural human/Explorer order (case-insensitive,
/// numeric digit runs, stem before extension, deterministic byte tie-break).
#[must_use]
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (a_stem, a_ext) = split_name(a);
    let (b_stem, b_ext) = split_name(b);
    natural_cmp_part(a_stem, b_stem)
        .then_with(|| natural_cmp_part(a_ext, b_ext))
        .then_with(|| a.cmp(b))
}

/// Splits `(stem, extension)` without treating leading dots (`.gitignore`) or
/// numeric version tails (`1.10`) as file extensions.
fn split_name(name: &str) -> (&str, &str) {
    let Some(dot) = name.rfind('.') else {
        return (name, "");
    };
    if dot == 0
        || matches!(name.as_bytes()[dot - 1], b'/' | b'\\')
        || !is_extension(&name[dot + 1..])
    {
        return (name, "");
    }
    (&name[..dot], &name[dot + 1..])
}

/// Recognizes typical letter-leading extensions plus common digit-leading formats.
fn is_extension(ext: &str) -> bool {
    const FROM_A_DIGIT: [&str; 6] = ["7z", "3gp", "3g2", "3ds", "3mf", "3dm"];
    (ext.starts_with(char::is_alphabetic) && ext.chars().all(char::is_alphanumeric))
        || FROM_A_DIGIT.iter().any(|e| ext.eq_ignore_ascii_case(e))
}

fn natural_cmp_part(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        return natural_ascii(a.as_bytes(), b.as_bytes());
    }
    let mut ai = a.char_indices().peekable();
    let mut bi = b.char_indices().peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some((ia, ca)), Some((ib, cb))) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let ea = digit_end(a.as_bytes(), ia);
                    let eb = digit_end(b.as_bytes(), ib);
                    let ord = cmp_digits(&a.as_bytes()[ia..ea], &b.as_bytes()[ib..eb]);
                    if ord != Ordering::Equal {
                        return ord;
                    }
                    while ai.peek().is_some_and(|(i, _)| *i < ea) {
                        ai.next();
                    }
                    while bi.peek().is_some_and(|(i, _)| *i < eb) {
                        bi.next();
                    }
                } else {
                    let ord = char_rank(ca).cmp(&char_rank(cb));
                    if ord != Ordering::Equal {
                        return ord;
                    }
                    ai.next();
                    bi.next();
                }
            }
        }
    }
}

fn natural_ascii(a: &[u8], b: &[u8]) -> Ordering {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        let (ca, cb) = (a[i], b[j]);
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let ea = digit_end(a, i);
            let eb = digit_end(b, j);
            let ord = cmp_digits(&a[i..ea], &b[j..eb]);
            if ord != Ordering::Equal {
                return ord;
            }
            i = ea;
            j = eb;
        } else {
            if ca != cb {
                let ord = char_rank(char::from(ca)).cmp(&char_rank(char::from(cb)));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

fn digit_end(bytes: &[u8], mut idx: usize) -> usize {
    while idx < bytes.len() && bytes[idx].is_ascii_digit() {
        idx += 1;
    }
    idx
}

/// Numeric comparison of two arbitrary-length ASCII digit runs (no overflow).
fn cmp_digits(x: &[u8], y: &[u8]) -> Ordering {
    let tx = &x[x.iter().take_while(|&&c| c == b'0').count()..];
    let ty = &y[y.iter().take_while(|&&c| c == b'0').count()..];
    tx.len()
        .cmp(&ty.len())
        .then_with(|| tx.cmp(ty))
        .then_with(|| x.len().cmp(&y.len()))
}

fn char_rank(c: char) -> u32 {
    const DIGITS: u32 = 0x100;
    const LETTERS: u32 = 0x1000;
    const OTHER: u32 = 0x2000;
    let lower = if c.is_ascii() {
        c.to_ascii_lowercase()
    } else {
        c.to_lowercase().next().unwrap_or(c)
    };
    match lower {
        'a'..='z' => LETTERS + (u32::from(lower) - u32::from('a')) * 4,
        '0'..='9' => DIGITS + u32::from(lower),
        _ if lower.is_ascii() => u32::from(lower),
        _ => OTHER + u32::from(lower),
    }
}

#[cfg(test)]
mod tests {
    use super::natural_cmp;
    use std::cmp::Ordering;

    #[test]
    fn sorts_numbers_versions_stems_and_unicode_naturally() {
        assert_eq!(natural_cmp("file2.txt", "file10.txt"), Ordering::Less);
        assert_eq!(natural_cmp("app-1.9.1", "app-1.10"), Ordering::Less);
        assert_eq!(natural_cmp("report.pdf", "report_v2.pdf"), Ordering::Less);
        assert_eq!(natural_cmp("IMG_001.png", "img_02.png"), Ordering::Less);
        assert_eq!(natural_cmp(".gitignore", "a.txt"), Ordering::Less);
        assert_eq!(natural_cmp("café2.txt", "café10.txt"), Ordering::Less);
        assert_eq!(
            natural_cmp(
                "n999999999999999999999999.bin",
                "n1000000000000000000000000.bin"
            ),
            Ordering::Less
        );
    }
}
