//! Interactive terminal secret prompting (never echoing or passing secrets via CLI args).

use std::io::{self, Write};

use secrecy::SecretString;

use crate::types::AuthError;

/// Prompts for a secret value on the terminal without echoing input characters.
pub fn prompt_secret(prompt: &str) -> Result<SecretString, AuthError> {
    let mut err = io::stderr().lock();
    let _ = write!(err, "{prompt}");
    let _ = err.flush();
    drop(err);

    let raw = rpassword::read_password()
        .map_err(|e| AuthError::InvalidConfig(format!("failed to read secret input: {e}")))?;
    if raw.is_empty() {
        return Err(AuthError::InvalidConfig(
            "secret input cannot be empty".to_owned(),
        ));
    }
    Ok(SecretString::from(raw))
}

/// Prompts for an optional secret value; pressing Enter returns `Ok(None)`.
pub fn prompt_optional_secret(prompt: &str) -> Result<Option<SecretString>, AuthError> {
    let mut err = io::stderr().lock();
    let _ = write!(err, "{prompt}");
    let _ = err.flush();
    drop(err);

    let raw = rpassword::read_password()
        .map_err(|e| AuthError::InvalidConfig(format!("failed to read secret input: {e}")))?;
    if raw.is_empty() {
        Ok(None)
    } else {
        Ok(Some(SecretString::from(raw)))
    }
}
