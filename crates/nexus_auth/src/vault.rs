//! Native OS credential vault abstraction and deterministic in-memory test double.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use secrecy::{ExposeSecret, SecretString};

use crate::types::{AuthError, CredentialId, KEYRING_SERVICE_NAME};

/// Secure credential store interface.
///
/// Production builds use [`OsKeyringStore`] backed by Windows Credential Manager,
/// macOS Keychain, or Linux Secret Service. **No silent plaintext fallback exists.**
pub trait CredentialStore: Send + Sync {
    /// Checks whether the backing credential store is accessible right now.
    fn is_available(&self) -> Result<(), AuthError>;

    /// Stores a secret under `id`, replacing any previous value.
    fn save(&self, id: &CredentialId, secret: &SecretString) -> Result<(), AuthError>;

    /// Retrieves a stored secret for `id`.
    fn load(&self, id: &CredentialId) -> Result<SecretString, AuthError>;

    /// Updates an existing secret (fails cleanly if store is unavailable).
    fn update(&self, id: &CredentialId, secret: &SecretString) -> Result<(), AuthError> {
        self.save(id, secret)
    }

    /// Deletes a stored secret. Missing entries return `Ok(())` idempotently.
    fn delete(&self, id: &CredentialId) -> Result<(), AuthError>;
}

/// Native OS credential vault backed by `keyring 4.2.0`.
///
/// Note on Windows Credential Manager: per-entry blob limits (~2560 bytes UTF-16) apply;
/// Alpha Nexus stores compact JSON payloads per isolated `CredentialId`.
#[derive(Debug, Clone)]
pub struct OsKeyringStore {
    service: String,
}

impl Default for OsKeyringStore {
    fn default() -> Self {
        Self::new(KEYRING_SERVICE_NAME)
    }
}

impl OsKeyringStore {
    /// Creates a keyring store scoped to `service`.
    #[must_use]
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, id: &CredentialId) -> Result<keyring::Entry, AuthError> {
        keyring::Entry::new(&self.service, id.as_str())
            .map_err(|e| AuthError::VaultUnavailable(e.to_string()))
    }
}

impl CredentialStore for OsKeyringStore {
    fn is_available(&self) -> Result<(), AuthError> {
        let probe = CredentialId::new("__alpha_nexus_vault_probe__")?;
        let entry = self.entry(&probe)?;
        match entry.get_password() {
            Ok(_) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(keyring::Error::PlatformFailure(e) | keyring::Error::NoStorageAccess(e)) => {
                Err(AuthError::VaultUnavailable(e.to_string()))
            }
            Err(e) => Err(AuthError::VaultError(e.to_string())),
        }
    }

    fn save(&self, id: &CredentialId, secret: &SecretString) -> Result<(), AuthError> {
        let entry = self.entry(id)?;
        entry
            .set_password(secret.expose_secret())
            .map_err(|e| map_keyring_error(id, &e))
    }

    fn load(&self, id: &CredentialId) -> Result<SecretString, AuthError> {
        let entry = self.entry(id)?;
        let raw = entry
            .get_password()
            .map_err(|e| map_keyring_error(id, &e))?;
        Ok(SecretString::from(raw))
    }

    fn delete(&self, id: &CredentialId) -> Result<(), AuthError> {
        let entry = self.entry(id)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(map_keyring_error(id, &e)),
        }
    }
}

fn map_keyring_error(id: &CredentialId, err: &keyring::Error) -> AuthError {
    match err {
        keyring::Error::NoEntry => AuthError::CredentialNotFound(id.to_string()),
        keyring::Error::PlatformFailure(e) | keyring::Error::NoStorageAccess(e) => {
            AuthError::VaultUnavailable(e.to_string())
        }
        other => AuthError::VaultError(other.to_string()),
    }
}

/// Thread-safe in-memory credential store for deterministic automated tests.
#[derive(Debug, Default, Clone)]
pub struct InMemoryCredentialStore {
    inner: Arc<RwLock<HashMap<CredentialId, SecretString>>>,
    unavailable: Arc<std::sync::atomic::AtomicBool>,
}

impl InMemoryCredentialStore {
    /// Creates an empty available in-memory store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Simulates a locked or unavailable OS credential vault for failure tests.
    pub fn set_unavailable(&self, unavailable: bool) {
        self.unavailable
            .store(unavailable, std::sync::atomic::Ordering::SeqCst);
    }

    fn check_avail(&self) -> Result<(), AuthError> {
        if self.unavailable.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(AuthError::VaultUnavailable(
                "simulated unavailable credential vault".to_owned(),
            ));
        }
        Ok(())
    }
}

impl CredentialStore for InMemoryCredentialStore {
    fn is_available(&self) -> Result<(), AuthError> {
        self.check_avail()
    }

    fn save(&self, id: &CredentialId, secret: &SecretString) -> Result<(), AuthError> {
        self.check_avail()?;
        let mut map = self
            .inner
            .write()
            .map_err(|_| AuthError::VaultError("in-memory store lock poisoned".to_owned()))?;
        map.insert(id.clone(), secret.clone());
        Ok(())
    }

    fn load(&self, id: &CredentialId) -> Result<SecretString, AuthError> {
        self.check_avail()?;
        let map = self
            .inner
            .read()
            .map_err(|_| AuthError::VaultError("in-memory store lock poisoned".to_owned()))?;
        map.get(id)
            .cloned()
            .ok_or_else(|| AuthError::CredentialNotFound(id.to_string()))
    }

    fn delete(&self, id: &CredentialId) -> Result<(), AuthError> {
        self.check_avail()?;
        let mut map = self
            .inner
            .write()
            .map_err(|_| AuthError::VaultError("in-memory store lock poisoned".to_owned()))?;
        map.remove(id);
        Ok(())
    }
}
