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
            "hle" => Resolution::Found { address: 0x1111, provenance: Provenance::Hle },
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
