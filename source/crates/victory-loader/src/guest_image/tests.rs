use super::*;

const PREFERRED: u64 = 0x1_4000_0000;
const OPTIONS: usize = 0x58;
const SECTION: usize = OPTIONS + 240;
const TABLE: usize = 0x220;
const DIRECTORY: usize = OPTIONS + 112 + 5 * 8;

fn put16(d: &mut [u8], at: usize, value: u16) {
    d[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn put32(d: &mut [u8], at: usize, value: u32) {
    d[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// Self-contained PE fixture: .text at RVA 0x1000 and .bss at 0x2000.
fn fixture() -> Vec<u8> {
    let mut d = vec![0u8; 0x400];
    d[..2].copy_from_slice(b"MZ");
    put32(&mut d, 0x3c, 0x40);
    d[0x40..0x44].copy_from_slice(b"PE\0\0");
    put16(&mut d, 0x44, 0x8664);
    put16(&mut d, 0x46, 2);
    put16(&mut d, 0x54, 240);
    put16(&mut d, 0x56, 0x22);
    put16(&mut d, OPTIONS, 0x20b);
    put32(&mut d, OPTIONS + 16, 0x1000);
    d[OPTIONS + 24..OPTIONS + 32].copy_from_slice(&PREFERRED.to_le_bytes());
    put32(&mut d, OPTIONS + 32, 0x1000);
    put32(&mut d, OPTIONS + 36, 0x200);
    put32(&mut d, OPTIONS + 56, 0x3000);
    put32(&mut d, OPTIONS + 60, 0x200);
    put32(&mut d, OPTIONS + 108, 16);
    put32(&mut d, DIRECTORY, 0x1020);
    put32(&mut d, DIRECTORY + 4, 12);
    d[SECTION..SECTION + 5].copy_from_slice(b".text");
    put32(&mut d, SECTION + 8, 0x80);
    put32(&mut d, SECTION + 12, 0x1000);
    put32(&mut d, SECTION + 16, 0x200);
    put32(&mut d, SECTION + 20, 0x200);
    put32(&mut d, SECTION + 36, 0x6000_0020);
    d[SECTION + 40..SECTION + 44].copy_from_slice(b".bss");
    put32(&mut d, SECTION + 48, 0x100);
    put32(&mut d, SECTION + 52, 0x2000);
    put32(&mut d, SECTION + 76, 0xC000_0080);
    d[0x200] = 0xc3; // ret (not executed).
    d[0x208..0x210].copy_from_slice(&(PREFERRED + 0x1000).to_le_bytes());
    d[0x280] = 0xff; // Raw alignment padding: not part of mapped .text.
    put32(&mut d, TABLE, 0x1000);
    put32(&mut d, TABLE + 4, 12);
    put16(&mut d, TABLE + 8, 0xa008);
    d
}

#[test]
fn maps_headers_sections_and_zero_fill_at_preferred_base() {
    let original = fixture();
    let image = GuestImage::map(&original, None).unwrap();
    assert_eq!(image.base, PREFERRED);
    assert_eq!(image.entry_address(), Some(PREFERRED + 0x1000));
    assert_eq!(image.relocation_count, 0);
    assert_eq!(image.bytes().len(), 0x3000);
    assert_eq!(&image.bytes()[..0x200], &original[..0x200]);
    assert_eq!(&image.bytes()[0x1000..0x1080], &original[0x200..0x280]);
    assert!(image.bytes()[0x1080..].iter().all(|&b| b == 0));
}

#[test]
fn relocates_guest_pointers_in_both_directions() {
    let original = fixture();
    for base in [PREFERRED - 0x10000, PREFERRED + 0x10000] {
        let image = GuestImage::map(&original, Some(base)).unwrap();
        assert_eq!(image.entry_address(), Some(base + 0x1000));
        assert_eq!(image.relocation_count, 1);
        assert_eq!(layout::read_u64(image.bytes(), 0x1008), Some(base + 0x1000));
        assert_eq!(layout::read_u64(&original, 0x208), Some(PREFERRED + 0x1000));
    }
}

#[test]
fn refuses_rebase_without_relocations() {
    let mut original = fixture();
    put32(&mut original, DIRECTORY, 0);
    put32(&mut original, DIRECTORY + 4, 0);
    assert!(GuestImage::map(&original, None).is_ok());
    assert!(GuestImage::map(&original, Some(PREFERRED + 0x10000)).unwrap_err().to_string().contains("no usable base relocations"));
}

#[test]
fn refuses_invalid_image_sizes_and_overlapping_sections() {
    let mut original = fixture();
    put32(&mut original, SECTION + 52, 0x1040);
    assert!(GuestImage::map(&original, None).unwrap_err().to_string().contains("overlapping sections"));
    put32(&mut original, OPTIONS + 56, u32::MAX);
    assert!(GuestImage::map(&original, None).unwrap_err().to_string().contains("oversized guest image"));
}

#[test]
fn refuses_malformed_relocation_records() {
    let base = Some(PREFERRED + 0x10000);
    let mut original = fixture();
    put16(&mut original, TABLE + 8, 0x3008);
    assert!(GuestImage::map(&original, base).unwrap_err().to_string().contains("unsupported base relocation type"));
    put32(&mut original, TABLE + 4, 14);
    assert!(GuestImage::map(&original, base).unwrap_err().to_string().contains("invalid relocation block size"));
    put32(&mut original, DIRECTORY, 0x107c);
    assert!(GuestImage::map(&original, base).unwrap_err().to_string().contains("not fully file-backed"));
}

#[test]
fn refuses_out_of_bounds_pointer_and_base_overflow() {
    let mut original = fixture();
    put32(&mut original, TABLE, 0x3000);
    assert!(GuestImage::map(&original, Some(PREFERRED + 0x10000)).unwrap_err().to_string().contains("target is outside the image"));
    assert!(GuestImage::map(&original, Some(PREFERRED + 1)).unwrap_err().to_string().contains("aligned"));
    put32(&mut original, OPTIONS + 56, 0x20000);
    assert!(GuestImage::map(&original, Some(u64::MAX - 0xffff)).unwrap_err().to_string().contains("range overflows"));
}
fn put64(d: &mut [u8], at: usize, value: u64) {
    d[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

struct TestResolver;

impl ImportResolver for TestResolver {
    fn resolve(&self, _dll: &str, symbol: &victory_pe::ImportSymbol) -> Resolution {
        match symbol.to_string().as_str() {
            "hle" | "first" | "second" | "separate" => Resolution::Found {
                address: 0x1111,
                provenance: Provenance::Hle,
            },
            "host" => Resolution::Found { address: 0x2222, provenance: Provenance::Host },
            "title" => Resolution::Found { address: 0x3333, provenance: Provenance::Title },
            _ => Resolution::Missing,
        }
    }
}

fn named_import(name: &str, iat_slot_rva: u32) -> victory_pe::ImportEntry {
    victory_pe::ImportEntry {
        symbol: victory_pe::ImportSymbol::Name { hint: 0, name: name.into() },
        iat_slot_rva,
    }
}

#[test]
fn binds_resolved_regular_and_delay_imports_and_reports_missing() {
    let original = fixture();
    let mut image = GuestImage::map(&original, None).unwrap();
    image.info.imports = vec![victory_pe::ImportModule {
        dll: "runtime.dll".into(),
        entries: vec![named_import("hle", 0x1010), named_import("missing", 0x1018)],
    }];
    image.info.delay_imports = vec![victory_pe::ImportModule {
        dll: "title.dll".into(),
        entries: vec![named_import("host", 0x1020), named_import("title", 0x1028)],
    }];
    put64(&mut image.bytes, 0x1018, 0xfeed_face);

    let report = image.bind_imports(&TestResolver).unwrap();
    assert_eq!((report.hle, report.host, report.title), (1, 1, 1));
    assert_eq!(report.missing, [GuestMissingImport { dll: "runtime.dll".into(), symbol: "missing".into() }]);
    assert_eq!(layout::read_u64(image.bytes(), 0x1010), Some(0x1111));
    assert_eq!(layout::read_u64(image.bytes(), 0x1018), Some(0xfeed_face));
    assert_eq!(layout::read_u64(image.bytes(), 0x1020), Some(0x2222));
    assert_eq!(layout::read_u64(image.bytes(), 0x1028), Some(0x3333));
}

#[test]
fn refuses_duplicate_iat_slots_without_partially_binding() {
    let original = fixture();
    let mut image = GuestImage::map(&original, None).unwrap();
    image.info.imports = vec![victory_pe::ImportModule {
        dll: "runtime.dll".into(),
        entries: vec![named_import("hle", 0x1010), named_import("host", 0x1010)],
    }];
    put64(&mut image.bytes, 0x1010, 0xfeed_face);

    let error = image.bind_imports(&TestResolver).unwrap_err();
    assert!(error.to_string().contains("duplicate IAT slot"));
    assert_eq!(layout::read_u64(image.bytes(), 0x1010), Some(0xfeed_face));
}

#[test]
fn refuses_misaligned_or_out_of_range_iat_slots() {
    let original = fixture();
    let mut image = GuestImage::map(&original, None).unwrap();
    image.info.imports = vec![victory_pe::ImportModule {
        dll: "runtime.dll".into(),
        entries: vec![named_import("host", 0x1011)],
    }];
    assert!(image.bind_imports(&TestResolver).unwrap_err().to_string().contains("not 8-byte aligned"));

    image.info.imports[0].entries[0].iat_slot_rva = 0x3000;
    assert!(image.bind_imports(&TestResolver).unwrap_err().to_string().contains("outside the mapped image"));
}

#[test]
fn reads_and_writes_only_inside_the_guest_image_range() {
    let original = fixture();
    let mut image = GuestImage::map(&original, None).unwrap();
    assert_eq!(image.read_guest(PREFERRED + 0x1000, 1).unwrap(), &[0xc3]);

    image.write_guest(PREFERRED + 0x1000, &[0x90, 0x90]).unwrap();
    assert_eq!(image.read_guest(PREFERRED + 0x1000, 2).unwrap(), &[0x90, 0x90]);

    // A zero-length range exactly at the end is valid; non-empty access is not.
    assert!(image.read_guest(PREFERRED + 0x3000, 0).unwrap().is_empty());
    assert!(image.read_guest(PREFERRED + 0x3000, 1).is_err());
    assert!(image.write_guest(PREFERRED + 0x2fff, &[1, 2]).is_err());
}

#[test]
fn rejects_guest_addresses_outside_the_mapped_image() {
    let mut image = GuestImage::map(&fixture(), None).unwrap();
    assert!(image.read_guest(PREFERRED - 1, 1).unwrap_err().to_string().contains("below"));
    assert!(image.read_guest(u64::MAX, 1).is_err());
    assert!(image.write_guest(u64::MAX, &[1]).is_err());
}


#[test]
fn maps_image_sections_into_shared_address_space_with_pe_permissions() {
    let image = GuestImage::map(&fixture(), None).unwrap();
    let mut space = GuestAddressSpace::new();
    image.map_into(&mut space).unwrap();

    assert_eq!(space.region_count(), 3);
    assert_eq!(space.read(PREFERRED, 2).unwrap(), b"MZ");
    assert_eq!(space.read(PREFERRED + 0x1000, 1).unwrap(), &[0xc3]);
    assert!(space.write(PREFERRED + 0x1000, &[0x90]).is_err());
    assert_eq!(space.permissions_at(PREFERRED + 0x1000), Some(GuestMemoryPermissions::READ_EXECUTE));
    assert_eq!(space.permissions_at(PREFERRED + 0x2000), Some(GuestMemoryPermissions::READ_WRITE));
    space.write(PREFERRED + 0x2000, &[0x5a]).unwrap();
    assert_eq!(space.read(PREFERRED + 0x2000, 1).unwrap(), &[0x5a]);
    // .bss has no file-backed bytes, so the untouched neighbor remains zero-filled.
    assert_eq!(space.read(PREFERRED + 0x2001, 1).unwrap(), &[0x00]);
    assert!(space.read(PREFERRED + 0x1800, 1).is_err(), "image gaps stay unmapped");
}

#[test]
fn owned_image_mapping_unloads_without_touching_stack_or_neighbor_modules() {
    let image = GuestImage::map(&fixture(), None).unwrap();
    let mut space = GuestAddressSpace::new();
    space.map_zeroed(0x7000_0000, 0x1000, GuestMemoryPermissions::READ_WRITE).unwrap();
    let image_mapping = image.map_into_owned(&mut space).unwrap();

    assert_eq!(space.region_count(), 4);
    assert_eq!(space.unmap_mapping(image_mapping).unwrap(), 3);
    assert_eq!(space.region_count(), 1);
    assert_eq!(space.read(0x7000_0000, 1).unwrap(), &[0]);
    assert!(space.read(PREFERRED, 1).is_err());
}

#[test]
fn image_mapping_into_address_space_is_atomic_on_conflict_or_wx_section() {
    let image = GuestImage::map(&fixture(), None).unwrap();
    let mut occupied = GuestAddressSpace::new();
    occupied.map_zeroed(PREFERRED + 0x1000, 0x100, GuestMemoryPermissions::READ_WRITE).unwrap();
    assert!(image.map_into(&mut occupied).is_err());
    assert_eq!(occupied.region_count(), 1, "failed mapping must not leave partial image regions");

    let mut wx_fixture = fixture();
    put32(&mut wx_fixture, SECTION + 36, 0xe000_0020);
    let wx_image = GuestImage::map(&wx_fixture, None).unwrap();
    let mut empty = GuestAddressSpace::new();
    assert!(wx_image.map_into(&mut empty).is_err());
    assert_eq!(empty.region_count(), 0, "writable-executable section is rejected atomically");
}


#[test]
fn syncs_post_mapping_import_binding_into_shared_address_space() {
    let mut image = GuestImage::map(&fixture(), None).unwrap();
    image.info.imports = vec![victory_pe::ImportModule {
        dll: "runtime.dll".into(),
        entries: vec![named_import("hle", 0x1010)],
    }];

    let mut space = GuestAddressSpace::new();
    image.map_into(&mut space).unwrap();
    assert_eq!(space.read(PREFERRED + 0x1010, 8).unwrap(), &[0; 8]);
    // Simulate a guest/runtime write that synchronization must preserve.
    space.write(PREFERRED + 0x2000, &[0x5a]).unwrap();
    // A loader-side data write is also tracked and published.
    image.write_guest(PREFERRED + 0x2001, &[0x66]).unwrap();

    let report = image.bind_imports(&TestResolver).unwrap();
    assert_eq!(report.hle, 1);
    // Binding patches the image's private source buffer; sync_into publishes
    // that loader-side change even though .text is guest read/execute only.
    image.sync_into(&mut space).unwrap();
    assert_eq!(
        u64::from_le_bytes(space.read(PREFERRED + 0x1010, 8).unwrap().try_into().unwrap()),
        0x1111
    );
    assert_eq!(space.permissions_at(PREFERRED + 0x1010), Some(GuestMemoryPermissions::READ_EXECUTE));
    assert_eq!(space.read(PREFERRED + 0x2000, 1).unwrap(), &[0x5a]);
}

#[test]
fn coalesces_adjacent_import_binding_slots() {
    let mut image = GuestImage::map(&fixture(), None).unwrap();
    image.info.imports = vec![victory_pe::ImportModule {
        dll: "runtime.dll".into(),
        entries: vec![
            named_import("first", 0x1010),
            named_import("second", 0x1018),
            named_import("separate", 0x1030),
        ],
    }];

    let report = image.bind_imports(&TestResolver).unwrap();
    assert_eq!(report.hle, 3);
    assert_eq!(
        image.dirty_ranges,
        vec![0x1010..0x1020, 0x1030..0x1038],
        "adjacent IAT slots coalesce but separated slots remain distinct"
    );
}

#[test]
fn coalesces_overlapping_and_adjacent_loader_dirty_ranges() {
    let mut image = GuestImage::map(&fixture(), None).unwrap();

    image.write_guest(PREFERRED + 0x1010, &[1, 2, 3, 4]).unwrap();
    image.write_guest(PREFERRED + 0x1012, &[5, 6]).unwrap();
    image.write_guest(PREFERRED + 0x1014, &[7, 8, 9, 10]).unwrap();
    image.write_guest(PREFERRED + 0x1000, &[9]).unwrap();
    image.write_guest(PREFERRED + 0x1020, &[10]).unwrap();

    assert_eq!(
        image.dirty_ranges,
        vec![0x1000..0x1001, 0x1010..0x1018, 0x1020..0x1021],
        "overlapping and adjacent writes merge while separated spans remain distinct"
    );
}

#[test]
fn failed_image_sync_is_atomic_when_a_region_does_not_match() {
    let mut image = GuestImage::map(&fixture(), None).unwrap();
    let mut space = GuestAddressSpace::new();
    space.map_bytes(
        PREFERRED,
        image.bytes[..image.headers_size].to_vec(),
        GuestMemoryPermissions::READ_ONLY,
    ).unwrap();
    // Deliberately map a truncated .text region. Header patching is staged
    // first, but the later range failure must discard the whole update.
    space.map_zeroed(
        PREFERRED + 0x1000,
        0x40,
        GuestMemoryPermissions::READ_EXECUTE,
    ).unwrap();

    image.write_guest(PREFERRED, b"Z").unwrap();
    image.write_guest(PREFERRED + 0x107f, &[0x90]).unwrap();
    assert!(image.sync_into(&mut space).is_err());
    assert_eq!(space.read(PREFERRED, 2).unwrap(), b"MZ");
    assert_eq!(space.read(PREFERRED + 0x1000, 1).unwrap(), &[0; 1]);
    assert_eq!(space.region_count(), 2);
}

#[test]
fn image_and_stack_can_share_one_guest_address_space() {
    let image = GuestImage::map(&fixture(), None).unwrap();
    let mut stack = crate::guest_abi::GuestStack::new(0x7000_0000, 0x1000).unwrap();

    image.map_into(stack.address_space_mut()).unwrap();
    assert_eq!(stack.address_space().region_count(), 4);
    assert_eq!(stack.address_space().read(PREFERRED + 0x1000, 1).unwrap(), &[0xc3]);

    let frame = crate::guest_abi::marshal_windows_x64(&[]).unwrap();
    let layout = stack.push_call(&frame, image.entry_address().unwrap()).unwrap();
    assert_eq!(
        u64::from_le_bytes(stack.read_guest(layout.return_address_slot, 8).unwrap().try_into().unwrap()),
        PREFERRED + 0x1000
    );
    assert_eq!(stack.address_space().read(PREFERRED + 0x1000, 1).unwrap(), &[0xc3]);
}

#[test]
fn module_registry_tracks_image_identity_and_unloads_only_its_owned_regions() {
    use crate::guest_memory::{GuestAddressSpace, GuestMemoryPermissions};
    use crate::module_registry::GuestModuleRegistry;

    let mut image = GuestImage::map(&fixture(), None).unwrap();
    image.info.imports = vec![
        victory_pe::ImportModule { dll: "Kernel32.dll".into(), entries: vec![] },
        victory_pe::ImportModule { dll: "KERNEL32.DLL".into(), entries: vec![] },
    ];
    image.info.delay_imports = vec![
        victory_pe::ImportModule { dll: "User32.dll".into(), entries: vec![] },
    ];
    let mut space = GuestAddressSpace::new();
    space.map_zeroed(0x7000_0000, 0x1000, GuestMemoryPermissions::READ_WRITE).unwrap();
    let mut registry = GuestModuleRegistry::default();

    let id = registry.register_image(&mut space, "  Example.DLL  ", &image).unwrap();
    assert_eq!(registry.len(), 1);
    assert_eq!(registry.get(id).unwrap().base, PREFERRED);
    assert_eq!(registry.get(id).unwrap().size, 0x3000);
    assert_eq!(registry.get(id).unwrap().entry_point, Some(PREFERRED + 0x1000));
    let dependencies = &registry.get(id).unwrap().dependencies;
    assert_eq!(dependencies.len(), 2);
    assert_eq!(dependencies[0].name, "Kernel32.dll");
    assert!(!dependencies[0].delay_load);
    assert_eq!(dependencies[1].name, "User32.dll");
    assert!(dependencies[1].delay_load);
    assert_eq!(registry.find_by_name("example.dll").unwrap().id, id);
    assert_eq!(registry.find_by_base(PREFERRED).unwrap().id, id);

    let unresolved_plan = registry.dependency_plan();
    assert_eq!(unresolved_plan.blocked_by_missing, [id]);
    assert_eq!(unresolved_plan.unresolved[0].name, "Kernel32.dll");

    let hle_plan = registry.dependency_plan_with_hle_modules(&["KERNEL32.DLL"]);
    assert!(hle_plan.blocked_by_missing.is_empty());
    assert!(hle_plan.unresolved.is_empty());
    assert_eq!(hle_plan.externally_provided[0].importer, id);
    assert_eq!(hle_plan.externally_provided[0].name, "Kernel32.dll");
    assert!(registry.register_image(&mut space, "EXAMPLE.dll", &image).is_err());
    assert_eq!(registry.len(), 1);
    assert_eq!(space.region_count(), 4);

    // A registry cannot unload its mapping from an unrelated address-space snapshot.
    let mut unrelated_space = GuestAddressSpace::new();
    assert!(registry.unload(&mut unrelated_space, id).is_err());
    assert_eq!(registry.len(), 1);

    let unloaded = registry.unload(&mut space, id).unwrap();
    assert_eq!(unloaded.name, "Example.DLL");
    assert!(registry.is_empty());
    assert_eq!(space.region_count(), 1);
    assert_eq!(space.read(0x7000_0000, 1).unwrap(), &[0]);
    assert!(space.read(PREFERRED, 1).is_err());
    assert!(registry.unload(&mut space, id).is_err());
}

#[test]
fn module_registry_does_not_register_an_image_when_mapping_fails() {
    use crate::guest_memory::{GuestAddressSpace, GuestMemoryPermissions};
    use crate::module_registry::GuestModuleRegistry;

    let image = GuestImage::map(&fixture(), None).unwrap();
    let mut space = GuestAddressSpace::new();
    space.map_zeroed(PREFERRED, 0x1000, GuestMemoryPermissions::READ_WRITE).unwrap();
    let mut registry = GuestModuleRegistry::new();

    assert!(registry.register_image(&mut space, "conflict.dll", &image).is_err());
    assert!(registry.is_empty());
    assert_eq!(space.region_count(), 1);
    assert_eq!(space.read(PREFERRED, 1).unwrap(), &[0]);
}

#[test]
fn module_registry_export_inventory_drives_import_classification_and_tracks_unload() {
    use crate::guest_memory::{GuestAddressSpace, GuestMemoryPermissions};
    use crate::module_registry::GuestModuleRegistry;
    use crate::import_inventory::{
        GuestCallTargetCandidate, GuestImportProvider, GuestHleExport, GuestHleModule,
    };
    use victory_pe::{ExportInfo, ImportEntry, ImportModule, ImportSymbol};

    let mut provider_image = GuestImage::map(&fixture(), None).unwrap();
    provider_image.info.exports = vec![ExportInfo {
        name: Some("CreateDevice".into()),
        ordinal: 7,
        rva: Some(0x1000),
        forward: None,
    }];

    let mut importing_image = GuestImage::map(&fixture(), None).unwrap();
    importing_image.info.imports = vec![
        ImportModule {
            dll: "PROVIDER.DLL".into(),
            entries: vec![ImportEntry {
                symbol: ImportSymbol::Name {
                    hint: 0,
                    name: "CreateDevice".into(),
                },
                iat_slot_rva: 0x2010,
            }],
        },
        ImportModule {
            dll: "console-api.dll".into(),
            entries: vec![ImportEntry {
                symbol: ImportSymbol::Name {
                    hint: 12,
                    name: "GetClock".into(),
                },
                iat_slot_rva: 0x2018,
            }],
        },
    ];

    let hle = [GuestHleModule {
        name: "CONSOLE-API.DLL".into(),
        exports: vec![GuestHleExport {
            symbol: ImportSymbol::Name {
                hint: 0,
                name: "GetClock".into(),
            },
        }],
    }];

    let mut space = GuestAddressSpace::new();
    let mut registry = GuestModuleRegistry::new();
    let provider_id = registry
        .register_image(&mut space, "provider.dll", &provider_image)
        .unwrap();

    let snapshot = registry.export_inventory();
    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot[0].id, provider_id);
    assert_eq!(snapshot[0].exports.len(), 1);
    assert_eq!(snapshot[0].exports[0].name.as_deref(), Some("CreateDevice"));
    assert_eq!(snapshot[0].exports[0].ordinal, 7);
    assert_eq!(snapshot[0].exports[0].rva, Some(0x1000));

    let plan = registry.plan_imports_for_image(
        crate::module_registry::GuestModuleId::from_raw(900),
        &importing_image.info,
        &hle,
    );
    assert_eq!(plan.title_export_count(), 1);
    assert_eq!(plan.hle_export_count(), 1);
    assert_eq!(plan.unresolved_count(), 0);
    assert_eq!(
        plan.bindings[0].provider,
        GuestImportProvider::TitleExport {
            module_id: provider_id,
            export_rva: 0x1000,
        }
    );
    assert_eq!(
        plan.bindings[1].provider,
        GuestImportProvider::HleExport {
            module_name: "CONSOLE-API.DLL".into(),
        }
    );

    let targets = registry.plan_call_targets(&space, &plan);
    assert_eq!(targets.unresolved_count(), 0);
    let GuestCallTargetCandidate::TitleExport { module_id, address } =
        &targets.bindings[0].target
    else {
        panic!("expected a checked guest export target");
    };
    assert_eq!(*module_id, provider_id);
    assert_eq!(address.get(), registry.get(provider_id).unwrap().base + 0x1000);
    assert!(matches!(
        &targets.bindings[1].target,
        GuestCallTargetCandidate::HleExport { module_name, symbol: _ }
            if module_name == "CONSOLE-API.DLL"
    ));

    let mut out_of_range = plan.clone();
    out_of_range.bindings[0].provider = GuestImportProvider::TitleExport {
        module_id: provider_id,
        export_rva: u32::MAX,
    };
    let invalid_targets = registry.plan_call_targets(&space, &out_of_range);
    assert_eq!(invalid_targets.unresolved_count(), 1);
    assert!(matches!(
        &invalid_targets.bindings[0].target,
        GuestCallTargetCandidate::Unresolved
    ));

    let mut foreign_space = GuestAddressSpace::new();
    foreign_space
        .map_zeroed(
            registry.get(provider_id).unwrap().base + 0x1000,
            0x80,
            GuestMemoryPermissions::READ_EXECUTE,
        )
        .unwrap();
    let foreign_mapping_targets = registry.plan_call_targets(&foreign_space, &plan);
    assert_eq!(foreign_mapping_targets.unresolved_count(), 1);
    assert!(matches!(
        &foreign_mapping_targets.bindings[0].target,
        GuestCallTargetCandidate::Unresolved
    ));

    let mut non_executable = plan.clone();
    non_executable.bindings[0].provider = GuestImportProvider::TitleExport {
        module_id: provider_id,
        export_rva: 0x2000,
    };
    let non_executable_targets = registry.plan_call_targets(&space, &non_executable);
    assert_eq!(non_executable_targets.unresolved_count(), 1);
    assert!(matches!(
        &non_executable_targets.bindings[0].target,
        GuestCallTargetCandidate::Unresolved
    ));

    registry.unload(&mut space, provider_id).unwrap();
    let stale_targets = registry.plan_call_targets(&space, &plan);
    assert_eq!(stale_targets.unresolved_count(), 1);
    assert!(registry.export_inventory().is_empty());
    let after_unload = registry.plan_imports_for_image(
        crate::module_registry::GuestModuleId::from_raw(900),
        &importing_image.info,
        &hle,
    );
    assert_eq!(after_unload.title_export_count(), 0);
    assert_eq!(after_unload.hle_export_count(), 1);
    assert_eq!(after_unload.unresolved_count(), 1);
    assert!(matches!(
        &after_unload.bindings[0].provider,
        GuestImportProvider::Unresolved
    ));
}
