//! Process-local registry for guest PE modules and their owned mappings.
//!
//! This registry tracks metadata and mapping lifetime only. It does not resolve
//! imports, execute TLS callbacks, invoke entry points, or create executable
//! host pages.

use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

use crate::guest_image::GuestImage;
use crate::guest_memory::{GuestAddressSpace, GuestMappingHandle};

/// Stable identity assigned to one module registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GuestModuleId(u64);

/// One direct PE import dependency recorded from the image's import tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestModuleDependency {
    pub name: String,
    /// Delay-load dependencies remain distinguishable from regular imports.
    pub delay_load: bool,
}

/// Metadata retained while a module's guest image is mapped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestModuleInfo {
    pub id: GuestModuleId,
    pub name: String,
    pub base: u64,
    pub size: u64,
    /// Guest virtual address only; the registry never invokes this entry point.
    pub entry_point: Option<u64>,
    /// Direct import-table dependencies; this does not imply they are loaded.
    pub dependencies: Vec<GuestModuleDependency>,
}

#[derive(Debug)]
struct RegisteredModule {
    info: GuestModuleInfo,
    mapping: GuestMappingHandle,
}

/// Owns the registration and unload lifecycle for modules in one guest process.
#[derive(Debug)]
pub struct GuestModuleRegistry {
    modules: BTreeMap<GuestModuleId, RegisteredModule>,
    next_id: u64,
}

impl Default for GuestModuleRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl GuestModuleRegistry {
    pub fn new() -> Self {
        Self {
            modules: BTreeMap::new(),
            next_id: 1,
        }
    }

    /// Map and register an image as one transaction.
    ///
    /// Names are unique case-insensitively, matching ordinary PE module lookup.
    /// If mapping fails, the registry and address space remain unchanged.
    pub fn register_image(
        &mut self,
        address_space: &mut GuestAddressSpace,
        name: impl Into<String>,
        image: &GuestImage,
    ) -> Result<GuestModuleId> {
        let name = name.into();
        ensure!(
            !name.trim().is_empty(),
            "guest module name must not be empty"
        );
        let name = name.trim().to_owned();
        ensure!(
            !self
                .modules
                .values()
                .any(|module| module.info.name.eq_ignore_ascii_case(&name)),
            "guest module '{}' is already registered",
            name
        );
        let id = GuestModuleId(self.next_id);
        let next_id = self
            .next_id
            .checked_add(1)
            .context("guest module ID space exhausted")?;
        let size =
            u64::try_from(image.bytes().len()).context("guest image size exceeds address width")?;
        let mapping = image.map_into_owned(address_space)?;

        let mut dependencies = Vec::new();
        for (modules, delay_load) in [
            (image.info.imports.as_slice(), false),
            (image.info.delay_imports.as_slice(), true),
        ] {
            for dependency in modules {
                if !dependencies.iter().any(|existing: &GuestModuleDependency| {
                    existing.delay_load == delay_load
                        && existing.name.eq_ignore_ascii_case(&dependency.dll)
                }) {
                    dependencies.push(GuestModuleDependency {
                        name: dependency.dll.clone(),
                        delay_load,
                    });
                }
            }
        }
        dependencies.sort_by(|left, right| {
            left.name
                .to_ascii_lowercase()
                .cmp(&right.name.to_ascii_lowercase())
                .then(left.delay_load.cmp(&right.delay_load))
        });

        let info = GuestModuleInfo {
            id,
            name,
            base: image.base,
            size,
            entry_point: image.entry_address(),
            dependencies,
        };
        self.modules.insert(id, RegisteredModule { info, mapping });
        self.next_id = next_id;
        Ok(id)
    }

    /// Unmap a complete module image and remove its registry entry.
    ///
    /// If the address-space handle is stale or belongs to a different snapshot,
    /// the entry is retained so callers can diagnose the inconsistent state.
    pub fn unload(
        &mut self,
        address_space: &mut GuestAddressSpace,
        id: GuestModuleId,
    ) -> Result<GuestModuleInfo> {
        let module = self
            .modules
            .get(&id)
            .context("guest module is not registered")?;
        address_space.unmap_mapping(module.mapping)?;
        let removed = self
            .modules
            .remove(&id)
            .context("guest module disappeared during unload")?;
        Ok(removed.info)
    }

    pub fn get(&self, id: GuestModuleId) -> Option<&GuestModuleInfo> {
        self.modules.get(&id).map(|module| &module.info)
    }

    pub fn find_by_name(&self, name: &str) -> Option<&GuestModuleInfo> {
        self.modules
            .values()
            .find(|module| module.info.name.eq_ignore_ascii_case(name))
            .map(|module| &module.info)
    }

    pub fn find_by_base(&self, base: u64) -> Option<&GuestModuleInfo> {
        self.modules
            .values()
            .find(|module| module.info.base == base)
            .map(|module| &module.info)
    }

    pub fn iter(&self) -> impl Iterator<Item = &GuestModuleInfo> {
        self.modules.values().map(|module| &module.info)
    }

    pub fn len(&self) -> usize {
        self.modules.len()
    }

    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }
}
