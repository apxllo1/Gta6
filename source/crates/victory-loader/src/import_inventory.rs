//! Typed, non-executing inventory of guest import binding candidates.
//!
//! This layer matches imports against caller-supplied guest export inventories
//! and explicit HLE export declarations. It never writes an IAT, creates a
//! thunk, loads a module, or guesses that an unknown DLL is an HLE service.

use victory_pe::{ExportInfo, ImageInfo, ImportSymbol};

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

        let mut exports = module
            .exports
            .iter()
            .filter(|export| export_matches(export, symbol));
        if let Some(export) = exports.next() {
            // Forwarded or duplicate exports require another explicit policy.
            if exports.next().is_some() {
                return GuestImportProvider::Unresolved;
            }
            if let Some(export_rva) = export.rva {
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
        (
            ImportSymbol::Name { name: left, .. },
            ImportSymbol::Name { name: right, .. },
        ) => left == right,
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
}
