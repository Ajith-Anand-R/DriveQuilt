//! Ephemeral 256-bit session token generation and constant-time validation.

use std::fmt;

use rand::RngExt;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

/// Size of the ephemeral session token in raw bytes (256 bits).
pub const SESSION_TOKEN_BYTES: usize = 32;

/// Length of the hex-encoded ephemeral session token in ASCII characters.
pub const SESSION_TOKEN_HEX_LEN: usize = SESSION_TOKEN_BYTES * 2;

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

/// Cryptographically random per-session bearer token.
///
/// The secret bytes and encoded hex string are zeroized on drop via [`Zeroizing`],
/// and both [`fmt::Debug`] and [`fmt::Display`] always emit `[REDACTED]`.
pub struct SessionToken {
    hex: Zeroizing<String>,
}

impl SessionToken {
    /// Generates a fresh 256-bit cryptographically random session token.
    #[must_use]
    pub fn generate() -> Self {
        let mut raw = Zeroizing::new([0u8; SESSION_TOKEN_BYTES]);
        rand::rng().fill(&mut *raw);
        let hex = Zeroizing::new(encode_hex_lower(&*raw));
        Self { hex }
    }

    /// Explicitly exposes the hex-encoded token string for client setup.
    ///
    /// Never log, print, or persist the returned value.
    #[must_use]
    pub fn expose_secret(&self) -> &str {
        self.hex.as_str()
    }

    /// Validates a candidate token in constant time using [`subtle::ConstantTimeEq`].
    #[must_use]
    pub fn verify(&self, candidate: &str) -> bool {
        let expected = self.hex.as_bytes();
        let actual = candidate.as_bytes();
        bool::from(expected.ct_eq(actual))
    }
}

impl fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionToken([REDACTED])")
    }
}

impl fmt::Display for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Encodes arbitrary bytes into a lowercase hexadecimal string without allocations beyond output.
fn encode_hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(char::from(HEX_LOWER[usize::from(b >> 4)]));
        out.push(char::from(HEX_LOWER[usize::from(b & 0x0f)]));
    }
    out
}

/// Extracts a bearer token from an HTTP `Authorization` header value.
///
/// Accepts case-insensitive `Bearer <token>` with a single non-empty token argument.
#[must_use]
pub(crate) fn extract_bearer_token(header_value: &str) -> Option<&str> {
    let (scheme, rest) = header_value.trim().split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = rest.trim_start_matches(' ');
    if token.is_empty() || token.contains(char::is_whitespace) {
        return None;
    }
    Some(token)
}

/// Extracts a single `token` query parameter value from a raw URI query string.
///
/// Returns `None` if no `token` parameter is present, if multiple `token` parameters
/// are supplied (preventing parameter pollution), or if the value is empty or contains
/// non-ASCII/percent-encoded characters.
#[must_use]
pub(crate) fn extract_query_token(query: &str) -> Option<&str> {
    let mut found: Option<&str> = None;
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=')?;
        if key == "token" {
            if found.is_some() || value.is_empty() {
                return None;
            }
            // Hex session tokens never require percent-encoding or whitespace.
            if !value.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return None;
            }
            found = Some(value);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_64_hex_chars_and_unique() {
        let a = SessionToken::generate();
        let b = SessionToken::generate();
        assert_eq!(a.expose_secret().len(), SESSION_TOKEN_HEX_LEN);
        assert!(
            a.expose_secret()
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        );
        assert_ne!(a.expose_secret(), b.expose_secret());
    }

    #[test]
    fn token_debug_and_display_are_redacted() {
        let tok = SessionToken::generate();
        let debug = format!("{tok:?}");
        let display = format!("{tok}");
        assert!(!debug.contains(tok.expose_secret()));
        assert!(!display.contains(tok.expose_secret()));
        assert!(debug.contains("[REDACTED]"));
        assert_eq!(display, "[REDACTED]");
    }

    #[test]
    fn verify_constant_time_accepts_exact_and_rejects_mismatches() {
        let tok = SessionToken::generate();
        assert!(tok.verify(tok.expose_secret()));
        assert!(!tok.verify(""));
        assert!(!tok.verify(&tok.expose_secret()[..10]));
        let mut wrong = tok.expose_secret().to_owned();
        let replacement = if wrong.ends_with('a') { "b" } else { "a" };
        wrong.pop();
        wrong.push_str(replacement);
        assert!(!tok.verify(&wrong));
    }

    #[test]
    fn bearer_extraction_cases() {
        assert_eq!(extract_bearer_token("Bearer abc123"), Some("abc123"));
        assert_eq!(extract_bearer_token("bearer   abc123"), Some("abc123"));
        assert_eq!(extract_bearer_token("Basic abc123"), None);
        assert_eq!(extract_bearer_token("Bearer "), None);
        assert_eq!(extract_bearer_token("Bearer a b"), None);
    }

    #[test]
    fn query_token_extraction_cases() {
        assert_eq!(extract_query_token("token=abc123"), Some("abc123"));
        assert_eq!(
            extract_query_token("foo=1&token=abc123&bar=2"),
            Some("abc123")
        );
        assert_eq!(extract_query_token("token=a&token=b"), None);
        assert_eq!(extract_query_token("token="), None);
        assert_eq!(extract_query_token("foo=bar"), None);
    }
}
