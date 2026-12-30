//! Thread-safe registry and namespace router for connected storage providers.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use drivequilt_core::{
    DriveQuiltError, DriveQuiltResult, ProviderDescriptor, ProviderId, ProviderPath, VirtualPath,
};

use crate::provider::StorageProvider;

/// Thread-safe registry mapping stable [`ProviderId`]s to active [`StorageProvider`] instances.
///
/// The internal lock is held strictly for short in-memory map lookups/mutations —
/// **never** across `.await` points or filesystem/network I/O.
#[derive(Default)]
pub struct StorageRegistry {
    providers: RwLock<BTreeMap<ProviderId, Arc<dyn StorageProvider>>>,
}

impl StorageRegistry {
    /// Creates an empty storage registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a provider instance under its descriptor's [`ProviderId`].
    ///
    /// Rejects duplicate identifiers with [`DriveQuiltError::DuplicateProvider`].
    pub fn register(&self, provider: Arc<dyn StorageProvider>) -> DriveQuiltResult<()> {
        let id = provider.descriptor().id;
        let mut map = self
            .providers
            .write()
            .map_err(|_| DriveQuiltError::Internal("storage registry lock poisoned".to_owned()))?;
        if map.contains_key(&id) {
            return Err(DriveQuiltError::DuplicateProvider {
                provider: id.to_string(),
            });
        }
        map.insert(id, provider);
        Ok(())
    }

    /// Unregisters and returns the provider associated with `id`.
    pub fn unregister(&self, id: &ProviderId) -> DriveQuiltResult<Arc<dyn StorageProvider>> {
        let mut map = self
            .providers
            .write()
            .map_err(|_| DriveQuiltError::Internal("storage registry lock poisoned".to_owned()))?;
        map.remove(id)
            .ok_or_else(|| DriveQuiltError::UnknownProvider {
                provider: id.to_string(),
            })
    }

    /// Looks up a registered provider by identifier.
    pub fn get(&self, id: &ProviderId) -> DriveQuiltResult<Arc<dyn StorageProvider>> {
        let map = self
            .providers
            .read()
            .map_err(|_| DriveQuiltError::Internal("storage registry lock poisoned".to_owned()))?;
        map.get(id)
            .cloned()
            .ok_or_else(|| DriveQuiltError::UnknownProvider {
                provider: id.to_string(),
            })
    }

    /// Resolves a non-root [`VirtualPath`] into `(provider, relative_path)`.
    pub fn resolve(
        &self,
        virtual_path: &VirtualPath,
    ) -> DriveQuiltResult<(Arc<dyn StorageProvider>, ProviderPath)> {
        let (id, rel_path) =
            virtual_path
                .resolve()?
                .ok_or_else(|| DriveQuiltError::InvalidVirtualPath {
                    path: virtual_path.to_string(),
                    reason: "cannot resolve namespace root '/' to a single provider".to_owned(),
                })?;
        let provider = self.get(&id)?;
        Ok((provider, rel_path))
    }

    /// Returns descriptors for all registered providers sorted by [`ProviderId`].
    pub fn descriptors(&self) -> DriveQuiltResult<Vec<ProviderDescriptor>> {
        let map = self
            .providers
            .read()
            .map_err(|_| DriveQuiltError::Internal("storage registry lock poisoned".to_owned()))?;
        Ok(map.values().map(|p| p.descriptor()).collect())
    }

    /// Returns the number of registered providers.
    pub fn len(&self) -> DriveQuiltResult<usize> {
        let map = self
            .providers
            .read()
            .map_err(|_| DriveQuiltError::Internal("storage registry lock poisoned".to_owned()))?;
        Ok(map.len())
    }

    /// Returns `true` if no providers are registered.
    pub fn is_empty(&self) -> DriveQuiltResult<bool> {
        Ok(self.len()? == 0)
    }
}
