//! Typed, non-executing inventory of guest import binding candidates.
//!
//! This layer matches imports against caller-supplied guest export inventories
//! and explicit HLE export declarations. It never writes an IAT, creates a
//! thunk, loads a module, or guesses that an unknown DLL is an HLE service.

use victory_pe::{ExportInfo, ImageInfo, ImportEntry, ImportModule, ImportSymbol};

use crate::GuestModuleId;

/// Export inventory for one already-registered guest module.
#[derive(Debug, Clone)]
pub struct GuestExportModule {
    pub id: GuestModuleId,
    pub name: String,
    pub exports: Vec<ExportInfo>,
}

/// One explicitly implemented HLE export. The declaration is metadata only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestHleExport {
    pub symbol: ImportSymbol,
}

/// Export names explicitly implemented by one HLE module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestHleModule {
    pub name: String,
    pub exports: Vec<GuestHleExport>,
}

/// The provider candidate for one import. A title export carries an RVA, not
/// a host pointer; a later loader stage must validate and form its guest VA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuestImportProvider {
    TitleExport {
        module_id: GuestModuleId,
        export_rva: u32,
    },
    HleExport {
        module_name: String,
    },
    Unresolved,
}

/// A guest virtual address. This is never a host pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GuestVirtualAddress(u64);

impl GuestVirtualAddress {
    pub(crate) const fn from_raw(value: u64) -> Self {
        Self(value)
    }

    /// Return the guest virtual address value.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// A checked destination candidate for a guest import.
///
/// Title exports carry guest virtual addresses; HLE exports retain their
/// declared service identity. Neither variant is directly callable by the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuestCallTargetCandidate {
    TitleExport {
        module_id: GuestModuleId,
        address: GuestVirtualAddress,
    },
    HleExport {
        module_name: String,
        symbol: ImportSymbol,
    },
    Unresolved,
}

/// One import and its checked, non-executable target candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestCallTargetBinding {
    pub importer: GuestModuleId,
    pub dll: String,
    pub symbol: ImportSymbol,
    pub iat_slot_rva: u32,
    pub delay_load: bool,
    pub target: GuestCallTargetCandidate,
}

/// Target-candidate inventory; this is not a callable dispatch table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestCallTargetPlan {
    pub bindings: Vec<GuestCallTargetBinding>,
}

impl GuestCallTargetPlan {
    pub fn unresolved_count(&self) -> usize {
        self.bindings
            .iter()
            .filter(|binding| matches!(&binding.target, GuestCallTargetCandidate::Unresolved))
            .count()
    }
}

/// One import slot and its classified provider candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestImportBinding {
    pub importer: GuestModuleId,
    pub dll: String,
    pub symbol: ImportSymbol,
    pub iat_slot_rva: u32,
    pub delay_load: bool,
    pub provider: GuestImportProvider,
}

/// Inventory report. Counts are derived from the records, not independently
/// mutable counters, so the report cannot drift out of sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestImportBindingPlan {
    pub bindings: Vec<GuestImportBinding>,
}

impl GuestImportBindingPlan {
    pub fn title_export_count(&self) -> usize {
        self.bindings
            .iter()
            .filter(|item| matches!(&item.provider, GuestImportProvider::TitleExport { .. }))
            .count()
    }

    pub fn hle_export_count(&self) -> usize {
        self.bindings
            .iter()
            .filter(|item| matches!(&item.provider, GuestImportProvider::HleExport { .. }))
            .count()
    }

    pub fn unresolved_count(&self) -> usize {
        self.bindings
            .iter()
            .filter(|item| matches!(&item.provider, GuestImportProvider::Unresolved))
            .count()
    }

    pub fn delay_load_count(&self) -> usize {
        self.bindings.iter().filter(|item| item.delay_load).count()
    }

    pub fn is_fully_resolved(&self) -> bool {
        self.unresolved_count() == 0
    }
}

/// Classify regular and delay-load imports without mutating the image.
pub fn plan_import_bindings(
    importer: GuestModuleId,
    image: &ImageInfo,
    guest_modules: &[GuestExportModule],
    hle_modules: &[GuestHleModule],
) -> GuestImportBindingPlan {
    let mut bindings = Vec::new();
    for (modules, delay_load) in [(&image.imports, false), (&image.delay_imports, true)] {
        for module in modules {
            for entry in &module.entries {
                bindings.push(GuestImportBinding {
                    importer,
                    dll: module.dll.clone(),
                    symbol: entry.symbol.clone(),
                    iat_slot_rva: entry.iat_slot_rva,
                    delay_load,
                    provider: classify_provider(
                        &module.dll,
                        &entry.symbol,
                        guest_modules,
                        hle_modules,
                    ),
                });
            }
        }
    }
    GuestImportBindingPlan { bindings }
}

fn classify_provider(
    dll: &str,
    symbol: &ImportSymbol,
    guest_modules: &[GuestExportModule],
    hle_modules: &[GuestHleModule],
) -> GuestImportProvider {
    let mut guest_matches = guest_modules
        .iter()
        .filter(|module| module.name.eq_ignore_ascii_case(dll));
    if let Some(module) = guest_matches.next() {
        // Ambiguous module names are not safe to resolve implicitly.
        if guest_matches.next().is_some() {
            return GuestImportProvider::Unresolved;
        }

        let exports: Vec<_> = module
            .exports
            .iter()
            .filter(|export| export_matches(export, symbol))
            .collect();
        if !exports.is_empty() {
            let export_rva = match symbol {
                ImportSymbol::Name { .. } if exports.len() == 1 => exports[0].rva,
                ImportSymbol::Ordinal(_) => {
                    // Multiple names may legally alias one ordinal. Accept
                    // that ordinal only when every matching record describes
                    // the same non-forwarded RVA.
                    let first_rva = exports[0].rva;
                    let same_target = exports
                        .iter()
                        .all(|export| export.rva == first_rva && export.forward.is_none());
                    if same_target {
                        first_rva
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(export_rva) = export_rva {
                return GuestImportProvider::TitleExport {
                    module_id: module.id,
                    export_rva,
                };
            }
            return GuestImportProvider::Unresolved;
        }

        // A registered guest DLL owns this name. Do not fall through to an
        // HLE implementation with the same name if its export is absent.
        return GuestImportProvider::Unresolved;
    }

    let mut hle_matches = hle_modules
        .iter()
        .filter(|module| module.name.eq_ignore_ascii_case(dll));
    if let Some(module) = hle_matches.next() {
        if hle_matches.next().is_some()
            || module
                .exports
                .iter()
                .filter(|export| symbols_match(&export.symbol, symbol))
                .count()
                != 1
        {
            return GuestImportProvider::Unresolved;
        }
        return GuestImportProvider::HleExport {
            module_name: module.name.clone(),
        };
    }

    GuestImportProvider::Unresolved
}

fn export_matches(export: &ExportInfo, symbol: &ImportSymbol) -> bool {
    match symbol {
        ImportSymbol::Name { name, .. } => export.name.as_deref() == Some(name.as_str()),
        ImportSymbol::Ordinal(ordinal) => export.ordinal == *ordinal,
    }
}

fn symbols_match(left: &ImportSymbol, right: &ImportSymbol) -> bool {
    match (left, right) {
        (ImportSymbol::Name { name: left, .. }, ImportSymbol::Name { name: right, .. }) => {
            left == right
        }
        (ImportSymbol::Ordinal(left), ImportSymbol::Ordinal(right)) => left == right,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guest_module(id: u64, name: &str, exports: Vec<ExportInfo>) -> GuestExportModule {
        GuestExportModule {
            id: GuestModuleId::from_raw(id),
            name: name.into(),
            exports,
        }
    }

    fn named_export(name: &str, ordinal: u16, rva: u32) -> ExportInfo {
        ExportInfo {
            name: Some(name.into()),
            ordinal,
            rva: Some(rva),
            forward: None,
        }
    }

    #[test]
    fn matches_guest_exports_by_name_without_using_hint() {
        let modules = [guest_module(
            7,
            "graphics.dll",
            vec![named_export("CreateDevice", 1, 0x1234)],
        )];
        let provider = classify_provider(
            "GRAPHICS.DLL",
            &ImportSymbol::Name {
                hint: 99,
                name: "CreateDevice".into(),
            },
            &modules,
            &[],
        );
        assert_eq!(
            provider,
            GuestImportProvider::TitleExport {
                module_id: GuestModuleId::from_raw(7),
                export_rva: 0x1234,
            }
        );
    }

    #[test]
    fn matches_guest_exports_by_ordinal() {
        let modules = [guest_module(
            2,
            "ordinal.dll",
            vec![named_export("Named", 42, 0x2000)],
        )];
        assert_eq!(
            classify_provider("ordinal.dll", &ImportSymbol::Ordinal(42), &modules, &[]),
            GuestImportProvider::TitleExport {
                module_id: GuestModuleId::from_raw(2),
                export_rva: 0x2000,
            }
        );
    }

    #[test]
    fn ordinal_import_accepts_multiple_names_for_the_same_export_target() {
        let module = guest_module(
            4,
            "aliases.dll",
            vec![
                named_export("FirstAlias", 12, 0x2400),
                named_export("SecondAlias", 12, 0x2400),
            ],
        );
        assert_eq!(
            classify_provider("aliases.dll", &ImportSymbol::Ordinal(12), &[module], &[]),
            GuestImportProvider::TitleExport {
                module_id: GuestModuleId::from_raw(4),
                export_rva: 0x2400,
            }
        );
    }

    #[test]
    fn only_explicit_hle_exports_are_classified_as_hle() {
        let hle = [GuestHleModule {
            name: "console-api.dll".into(),
            exports: vec![GuestHleExport {
                symbol: ImportSymbol::Name {
                    hint: 0,
                    name: "GetClock".into(),
                },
            }],
        }];
        assert_eq!(
            classify_provider(
                "CONSOLE-API.DLL",
                &ImportSymbol::Name {
                    hint: 7,
                    name: "GetClock".into(),
                },
                &[],
                &hle,
            ),
            GuestImportProvider::HleExport {
                module_name: "console-api.dll".into(),
            }
        );
        assert_eq!(
            classify_provider(
                "console-api.dll",
                &ImportSymbol::Name {
                    hint: 0,
                    name: "Unknown".into(),
                },
                &[],
                &hle,
            ),
            GuestImportProvider::Unresolved
        );
    }

    #[test]
    fn forwarded_missing_and_ambiguous_exports_remain_unresolved() {
        let forwarded = guest_module(
            1,
            "forward.dll",
            vec![ExportInfo {
                name: Some("Forwarded".into()),
                ordinal: 1,
                rva: None,
                forward: Some("other.Target".into()),
            }],
        );
        assert_eq!(
            classify_provider(
                "forward.dll",
                &ImportSymbol::Name {
                    hint: 0,
                    name: "Forwarded".into(),
                },
                &[forwarded],
                &[],
            ),
            GuestImportProvider::Unresolved
        );

        let duplicate = [
            guest_module(2, "same.dll", vec![named_export("Call", 1, 0x1000)]),
            guest_module(3, "SAME.DLL", vec![named_export("Call", 1, 0x2000)]),
        ];
        assert_eq!(
            classify_provider(
                "same.dll",
                &ImportSymbol::Name {
                    hint: 0,
                    name: "Call".into(),
                },
                &duplicate,
                &[],
            ),
            GuestImportProvider::Unresolved
        );
    }

    fn synthetic_image(imports: Vec<ImportModule>, delay_imports: Vec<ImportModule>) -> ImageInfo {
        ImageInfo {
            machine: victory_pe::MACHINE_AMD64,
            characteristics: 0,
            timestamp: 0,
            subsystem: 0,
            dll_characteristics: 0,
            image_base: 0,
            size_of_image: 0,
            entry_rva: 0,
            stack_reserve: 0,
            stack_commit: 0,
            sections: Vec::new(),
            imports,
            delay_imports,
            exports: Vec::new(),
            tls: None,
            has_relocations: false,
            has_exception_table: false,
            has_load_config: false,
            codeview: None,
        }
    }

    fn import_module(dll: &str, symbol: ImportSymbol, slot: u32) -> ImportModule {
        ImportModule {
            dll: dll.into(),
            entries: vec![ImportEntry {
                symbol,
                iat_slot_rva: slot,
            }],
        }
    }

    #[test]
    fn inventory_preserves_delay_loads_and_classifies_each_iat_request() {
        let image = synthetic_image(
            vec![
                import_module(
                    "graphics.dll",
                    ImportSymbol::Name {
                        hint: 0,
                        name: "CreateDevice".into(),
                    },
                    0x3000,
                ),
                import_module(
                    "console-api.dll",
                    ImportSymbol::Name {
                        hint: 5,
                        name: "GetClock".into(),
                    },
                    0x3008,
                ),
                import_module("unknown.dll", ImportSymbol::Ordinal(9), 0x3010),
            ],
            vec![import_module(
                "graphics.dll",
                ImportSymbol::Name {
                    hint: 0,
                    name: "CreateDevice".into(),
                },
                0x3020,
            )],
        );
        let guest_modules = [guest_module(
            7,
            "GRAPHICS.DLL",
            vec![named_export("CreateDevice", 1, 0x1234)],
        )];
        let hle_modules = [GuestHleModule {
            name: "console-api.dll".into(),
            exports: vec![GuestHleExport {
                symbol: ImportSymbol::Name {
                    hint: 0,
                    name: "GetClock".into(),
                },
            }],
        }];

        let plan = plan_import_bindings(
            GuestModuleId::from_raw(99),
            &image,
            &guest_modules,
            &hle_modules,
        );
        assert_eq!(plan.bindings.len(), 4);
        assert_eq!(plan.title_export_count(), 2);
        assert_eq!(plan.hle_export_count(), 1);
        assert_eq!(plan.unresolved_count(), 1);
        assert_eq!(plan.delay_load_count(), 1);
        assert!(!plan.is_fully_resolved());
        assert!(plan.bindings[3].delay_load);
        assert_eq!(plan.bindings[3].iat_slot_rva, 0x3020);
    }

    #[test]
    fn registered_guest_module_does_not_fall_through_to_same_named_hle() {
        let guest_modules = [guest_module(1, "shared.dll", vec![])];
        let hle_modules = [GuestHleModule {
            name: "SHARED.DLL".into(),
            exports: vec![GuestHleExport {
                symbol: ImportSymbol::Name {
                    hint: 0,
                    name: "Fallback".into(),
                },
            }],
        }];
        assert_eq!(
            classify_provider(
                "shared.dll",
                &ImportSymbol::Name {
                    hint: 0,
                    name: "Fallback".into(),
                },
                &guest_modules,
                &hle_modules,
            ),
            GuestImportProvider::Unresolved
        );
    }
}
