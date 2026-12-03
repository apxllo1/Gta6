//! Process-local registry for guest PE modules and their owned mappings.
//!
//! This registry tracks metadata and mapping lifetime only. It does not resolve
//! imports, execute TLS callbacks, invoke entry points, or create executable
//! host pages.

use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

use crate::guest_image::GuestImage;
use crate::guest_memory::{GuestAddressSpace, GuestMappingHandle};
use crate::import_inventory::{
    GuestCallTargetBinding, GuestCallTargetCandidate, GuestCallTargetPlan, GuestExportModule,
    GuestImportBindingPlan, GuestImportProvider, GuestVirtualAddress,
};
use victory_pe::ExportInfo;

/// Stable identity assigned to one module registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GuestModuleId(u64);

impl GuestModuleId {
    pub(crate) const fn from_raw(value: u64) -> Self {
        Self(value)
    }
}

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

/// Result of planning eager (non-delay) dependencies among registered modules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestDependencyPlan {
    /// Modules ordered so every registered eager dependency precedes its importer.
    pub load_order: Vec<GuestModuleId>,
    /// Eager imports explicitly declared as supplied by the HLE layer.
    pub externally_provided: Vec<GuestExternalDependency>,
    /// Eager imports that are neither registered nor explicitly provided.
    pub unresolved: Vec<GuestUnresolvedDependency>,
    /// Modules blocked by absent eager dependencies, including downstream importers.
    pub blocked_by_missing: Vec<GuestModuleId>,
    /// Remaining modules blocked by one or more dependency cycles.
    pub blocked_by_cycle: Vec<GuestModuleId>,
}

/// A dependency explicitly declared as supplied by an external HLE module.
///
/// This is a planning declaration only; it does not implement or invoke the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestExternalDependency {
    pub importer: GuestModuleId,
    pub name: String,
}

/// A required module name that has not been registered or externally declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestUnresolvedDependency {
    pub importer: GuestModuleId,
    pub name: String,
}

#[derive(Debug)]
struct RegisteredModule {
    info: GuestModuleInfo,
    exports: Vec<ExportInfo>,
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
        self.modules.insert(
            id,
            RegisteredModule {
                info,
                exports: image.info.exports.clone(),
                mapping,
            },
        );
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

    /// Snapshot the parsed exports of every registered guest module.
    ///
    /// Export RVAs remain guest-relative metadata; this does not expose host
    /// pointers or imply that the exports are callable.
    pub fn export_inventory(&self) -> Vec<GuestExportModule> {
        self.modules
            .values()
            .map(|module| GuestExportModule {
                id: module.info.id,
                name: module.info.name.clone(),
                exports: module.exports.clone(),
            })
            .collect()
    }

    /// Classify an image's imports against this registry and explicit HLE exports.
    ///
    /// This is an inventory operation only: it does not modify IAT slots, create
    /// guest-callable thunks, or invoke host or guest code.
    pub fn plan_imports_for_image(
        &self,
        importer: GuestModuleId,
        image: &victory_pe::ImageInfo,
        hle_modules: &[crate::import_inventory::GuestHleModule],
    ) -> crate::import_inventory::GuestImportBindingPlan {
        crate::import_inventory::plan_import_bindings(
            importer,
            image,
            &self.export_inventory(),
            hle_modules,
        )
    }

    /// Convert import provider metadata into checked guest-address candidates.
    ///
    /// Export RVAs must fall inside the provider image and its owned executable
    /// mapping. Execute permissions are guest metadata only, not host page rights.
    /// This does not write IAT slots, create thunks, or invoke guest/HLE code.
    pub fn plan_call_targets(
        &self,
        address_space: &GuestAddressSpace,
        imports: &GuestImportBindingPlan,
    ) -> GuestCallTargetPlan {
        let bindings = imports
            .bindings
            .iter()
            .map(|binding| {
                let target = match &binding.provider {
                    GuestImportProvider::TitleExport {
                        module_id,
                        export_rva,
                    } => self
                        .modules
                        .get(module_id)
                        .and_then(|module| {
                            let image_end = module.info.base.checked_add(module.info.size)?;
                            let address = module.info.base.checked_add(u64::from(*export_rva))?;
                            (address < image_end
                                && address_space.is_executable_in_mapping(module.mapping, address))
                            .then_some(GuestCallTargetCandidate::TitleExport {
                                module_id: *module_id,
                                address: GuestVirtualAddress::from_raw(address),
                            })
                        })
                        .unwrap_or(GuestCallTargetCandidate::Unresolved),
                    GuestImportProvider::HleExport { module_name } => {
                        GuestCallTargetCandidate::HleExport {
                            module_name: module_name.clone(),
                            symbol: binding.symbol.clone(),
                        }
                    }
                    GuestImportProvider::Unresolved => GuestCallTargetCandidate::Unresolved,
                };
                GuestCallTargetBinding {
                    importer: binding.importer,
                    dll: binding.dll.clone(),
                    symbol: binding.symbol.clone(),
                    iat_slot_rva: binding.iat_slot_rva,
                    delay_load: binding.delay_load,
                    target,
                }
            })
            .collect();
        GuestCallTargetPlan { bindings }
    }

    /// Plan deterministic eager dependency order for the currently registered modules.
    ///
    /// Delay-load imports are intentionally excluded from eager ordering. Missing
    /// eager dependencies are reported, not silently treated as host or HLE modules.
    /// Modules blocked by cycles are returned separately and are not loadable yet.
    pub fn dependency_plan(&self) -> GuestDependencyPlan {
        self.dependency_plan_with_hle_modules(&[])
    }

    /// Plan dependencies while treating explicitly named modules as HLE-provided.
    ///
    /// Names are matched case-insensitively. This declaration only satisfies the
    /// dependency graph; it does not create a guest module or resolve its imports.
    pub fn dependency_plan_with_hle_modules(&self, module_names: &[&str]) -> GuestDependencyPlan {
        let modules: Vec<_> = self.iter().cloned().collect();
        plan_module_dependencies(&modules, module_names)
    }

    pub fn len(&self) -> usize {
        self.modules.len()
    }

    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }
}

/// Build a stable topological plan using only the supplied registered module inventory.
fn plan_module_dependencies(
    modules: &[GuestModuleInfo],
    hle_modules: &[&str],
) -> GuestDependencyPlan {
    use std::collections::{BTreeSet, HashMap};

    let by_name: HashMap<String, GuestModuleId> = modules
        .iter()
        .map(|module| (module.name.to_ascii_lowercase(), module.id))
        .collect();
    let mut indegree: BTreeMap<GuestModuleId, usize> =
        modules.iter().map(|module| (module.id, 0)).collect();
    let mut dependents: BTreeMap<GuestModuleId, BTreeSet<GuestModuleId>> = BTreeMap::new();
    let hle_names: BTreeSet<String> = hle_modules
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    let mut externally_provided = Vec::new();
    let mut unresolved = Vec::new();
    let mut missing_blocked = BTreeSet::new();

    for module in modules {
        for dependency in module
            .dependencies
            .iter()
            .filter(|dependency| !dependency.delay_load)
        {
            match by_name.get(&dependency.name.to_ascii_lowercase()) {
                Some(&dependency_id) => {
                    if dependents
                        .entry(dependency_id)
                        .or_default()
                        .insert(module.id)
                    {
                        *indegree.entry(module.id).or_default() += 1;
                    }
                }
                None if hle_names.contains(&dependency.name.to_ascii_lowercase()) => {
                    externally_provided.push(GuestExternalDependency {
                        importer: module.id,
                        name: dependency.name.clone(),
                    });
                }
                None => {
                    missing_blocked.insert(module.id);
                    unresolved.push(GuestUnresolvedDependency {
                        importer: module.id,
                        name: dependency.name.clone(),
                    });
                }
            }
        }
    }

    externally_provided.sort_by(|left, right| {
        left.importer.cmp(&right.importer).then(
            left.name
                .to_ascii_lowercase()
                .cmp(&right.name.to_ascii_lowercase()),
        )
    });
    unresolved.sort_by(|left, right| {
        left.importer.cmp(&right.importer).then(
            left.name
                .to_ascii_lowercase()
                .cmp(&right.name.to_ascii_lowercase()),
        )
    });

    // Exclude modules with missing dependencies and all eager importers that
    // transitively depend on those modules.
    let mut blocked_by_missing = missing_blocked.clone();
    let mut pending: Vec<_> = missing_blocked.iter().copied().collect();
    while let Some(blocked) = pending.pop() {
        if let Some(importers) = dependents.get(&blocked) {
            for importer in importers {
                if blocked_by_missing.insert(*importer) {
                    pending.push(*importer);
                }
            }
        }
    }

    let mut ready: BTreeSet<_> = indegree
        .iter()
        .filter_map(|(&id, &degree)| {
            (degree == 0 && !blocked_by_missing.contains(&id)).then_some(id)
        })
        .collect();
    let mut load_order = Vec::with_capacity(modules.len());

    while let Some(id) = ready.pop_first() {
        load_order.push(id);
        if let Some(importers) = dependents.get(&id) {
            for importer in importers {
                if let Some(degree) = indegree.get_mut(importer) {
                    *degree -= 1;
                    if *degree == 0 && !blocked_by_missing.contains(importer) {
                        ready.insert(*importer);
                    }
                }
            }
        }
    }

    let scheduled: BTreeSet<_> = load_order.iter().copied().collect();
    let blocked_by_cycle = indegree
        .keys()
        .filter(|id| !scheduled.contains(id) && !blocked_by_missing.contains(id))
        .copied()
        .collect();

    GuestDependencyPlan {
        load_order,
        externally_provided,
        unresolved,
        blocked_by_missing: blocked_by_missing.into_iter().collect(),
        blocked_by_cycle,
    }
}

#[cfg(test)]
mod dependency_plan_tests {
    use super::*;

    fn module(id: u64, name: &str, dependencies: &[(&str, bool)]) -> GuestModuleInfo {
        GuestModuleInfo {
            id: GuestModuleId(id),
            name: name.into(),
            base: id * 0x1000,
            size: 0x1000,
            entry_point: None,
            dependencies: dependencies
                .iter()
                .map(|(name, delay_load)| GuestModuleDependency {
                    name: (*name).into(),
                    delay_load: *delay_load,
                })
                .collect(),
        }
    }

    #[test]
    fn orders_registered_eager_dependencies_and_ignores_delay_loads() {
        let modules = [
            module(
                1,
                "game.exe",
                &[("graphics.dll", false), ("optional.dll", true)],
            ),
            module(2, "graphics.dll", &[("runtime.dll", false)]),
            module(3, "runtime.dll", &[]),
        ];
        let plan = plan_module_dependencies(&modules, &[]);
        assert_eq!(
            plan.load_order,
            [GuestModuleId(3), GuestModuleId(2), GuestModuleId(1)]
        );
        assert!(plan.unresolved.is_empty());
        assert!(plan.blocked_by_missing.is_empty());
        assert!(plan.blocked_by_cycle.is_empty());
    }

    #[test]
    fn duplicate_dependency_records_do_not_create_false_cycles() {
        let modules = [
            module(
                1,
                "game.exe",
                &[("runtime.dll", false), ("RUNTIME.DLL", false)],
            ),
            module(2, "runtime.dll", &[]),
        ];
        let plan = plan_module_dependencies(&modules, &[]);
        assert_eq!(plan.load_order, [GuestModuleId(2), GuestModuleId(1)]);
        assert!(plan.blocked_by_cycle.is_empty());
        assert!(plan.unresolved.is_empty());
    }

    #[test]
    fn reports_missing_eager_dependencies_without_blocking_known_modules() {
        let modules = [
            module(1, "game.exe", &[("missing.dll", false), ("late.dll", true)]),
            module(2, "independent.dll", &[]),
            module(3, "plugin.dll", &[("game.exe", false)]),
            module(4, "addon.dll", &[("plugin.dll", false)]),
        ];
        let plan = plan_module_dependencies(&modules, &[]);
        assert_eq!(plan.load_order, [GuestModuleId(2)]);
        assert_eq!(
            plan.blocked_by_missing,
            [GuestModuleId(1), GuestModuleId(3), GuestModuleId(4)]
        );
        assert_eq!(
            plan.unresolved,
            [GuestUnresolvedDependency {
                importer: GuestModuleId(1),
                name: "missing.dll".into()
            }]
        );
        assert!(plan.blocked_by_cycle.is_empty());
    }

    #[test]
    fn only_explicit_hle_declarations_satisfy_external_dependencies() {
        let modules = [
            module(1, "game.exe", &[("kernel-service.dll", false)]),
            module(2, "independent.dll", &[]),
        ];
        let plan = plan_module_dependencies(&modules, &["KERNEL-SERVICE.DLL"]);
        assert_eq!(plan.load_order, [GuestModuleId(1), GuestModuleId(2)]);
        assert_eq!(
            plan.externally_provided,
            [GuestExternalDependency {
                importer: GuestModuleId(1),
                name: "kernel-service.dll".into(),
            }]
        );
        assert!(plan.unresolved.is_empty());
        assert!(plan.blocked_by_missing.is_empty());
        assert!(plan.blocked_by_cycle.is_empty());
    }

    #[test]
    fn isolates_modules_blocked_by_eager_dependency_cycles() {
        let modules = [
            module(1, "first.dll", &[("second.dll", false)]),
            module(2, "second.dll", &[("first.dll", false)]),
            module(3, "independent.dll", &[]),
            module(4, "dependent.dll", &[("second.dll", false)]),
        ];
        let plan = plan_module_dependencies(&modules, &[]);
        assert_eq!(plan.load_order, [GuestModuleId(3)]);
        assert!(plan.blocked_by_missing.is_empty());
        assert_eq!(
            plan.blocked_by_cycle,
            [GuestModuleId(1), GuestModuleId(2), GuestModuleId(4)]
        );
    }
}
