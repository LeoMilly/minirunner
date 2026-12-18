//! Credential storage. GitHub PATs and GitHub App private keys never go in `config.toml`.
//! macOS uses Keychain. Linux unit tests and non-macOS builds use an in-memory store.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use thiserror::Error;

pub const ACCOUNT_PAT: &str = "github_pat";
pub const ACCOUNT_APP_KEY: &str = "github_app_private_key";
pub const KEYCHAIN_SERVICE: &str = "com.minirunner.app";

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("secret value is empty")]
    Empty,
    #[error("secret store: {0}")]
    Backend(String),
}

pub trait SecretStore: Send + Sync {
    fn get(&self, account: &str) -> Result<Option<String>, SecretError>;
    fn set(&self, account: &str, value: &str) -> Result<(), SecretError>;
    fn delete(&self, account: &str) -> Result<(), SecretError>;
}

#[derive(Clone)]
pub struct MemorySecretStore {
    inner: Arc<Mutex<HashMap<String, String>>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

impl Default for MemorySecretStore {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for MemorySecretStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let count = self.inner.lock().map(|guard| guard.len()).unwrap_or(0);
        formatter
            .debug_struct("MemorySecretStore")
            .field("entries", &count)
            .finish()
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, account: &str) -> Result<Option<String>, SecretError> {
        let guard = self
            .inner
            .lock()
            .map_err(|_| SecretError::Backend("secret store lock poisoned".into()))?;
        Ok(guard.get(account).cloned())
    }

    fn set(&self, account: &str, value: &str) -> Result<(), SecretError> {
        if value.trim().is_empty() {
            return Err(SecretError::Empty);
        }
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| SecretError::Backend("secret store lock poisoned".into()))?;
        guard.insert(account.to_string(), value.to_string());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), SecretError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| SecretError::Backend("secret store lock poisoned".into()))?;
        guard.remove(account);
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub struct KeychainSecretStore {
    service: String,
}

#[cfg(target_os = "macos")]
impl KeychainSecretStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }
}

#[cfg(target_os = "macos")]
impl SecretStore for KeychainSecretStore {
    fn get(&self, account: &str) -> Result<Option<String>, SecretError> {
        let entry = keyring::Entry::new(&self.service, account)
            .map_err(|err| SecretError::Backend(err.to_string()))?;
        match entry.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(SecretError::Backend(err.to_string())),
        }
    }

    fn set(&self, account: &str, value: &str) -> Result<(), SecretError> {
        if value.trim().is_empty() {
            return Err(SecretError::Empty);
        }
        let entry = keyring::Entry::new(&self.service, account)
            .map_err(|err| SecretError::Backend(err.to_string()))?;
        entry
            .set_password(value)
            .map_err(|err| SecretError::Backend(err.to_string()))
    }

    fn delete(&self, account: &str) -> Result<(), SecretError> {
        let entry = keyring::Entry::new(&self.service, account)
            .map_err(|err| SecretError::Backend(err.to_string()))?;
        match entry.delete_credential() {
            Ok(()) => Ok(()),
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(SecretError::Backend(err.to_string())),
        }
    }
}

pub fn system_secret_store() -> Box<dyn SecretStore> {
    #[cfg(target_os = "macos")]
    {
        Box::new(KeychainSecretStore::new(KEYCHAIN_SERVICE))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Box::new(MemorySecretStore::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trip_never_echoes_into_debug() {
        let store = MemorySecretStore::new();
        assert_eq!(store.get(ACCOUNT_PAT).unwrap(), None);
        store.set(ACCOUNT_PAT, "ghp_test_secret").unwrap();
        store
            .set(
                ACCOUNT_APP_KEY,
                "-----BEGIN PRIVATE KEY-----\nabc\n-----END PRIVATE KEY-----\n",
            )
            .unwrap();
        assert_eq!(
            store.get(ACCOUNT_PAT).unwrap().as_deref(),
            Some("ghp_test_secret")
        );
        store.delete(ACCOUNT_PAT).unwrap();
        assert_eq!(store.get(ACCOUNT_PAT).unwrap(), None);
        let rendered = format!("{store:?}");
        assert!(!rendered.contains("ghp_test_secret"));
        assert!(store.set(ACCOUNT_PAT, "  ").is_err());
    }
}
