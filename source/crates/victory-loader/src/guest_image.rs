//! Maps an original PE32+ image into guest address space without asking the
//! host OS to load it. The resulting bytes are data, never executable host memory.

use anyhow::{Context, Result, bail, ensure};
use std::collections::HashSet;

use victory_pe::{ImageInfo, layout};

use crate::{ImportResolver, Provenance, Resolution};
use crate::guest_memory::{GuestAddressSpace, GuestMappingHandle, GuestMemoryPermissions};

// Avoid committing arbitrarily large allocations based on an image header.
const MAX_IMAGE_BYTES: usize = 1 << 30;

/// Summary of the host bridge addresses written into a mapped guest image.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GuestBindReport {
    pub hle: usize,
    pub host: usize,
    pub title: usize,
    pub missing: Vec<GuestMissingImport>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestMissingImport {
    pub dll: String,
    pub symbol: String,
}

#[derive(Debug)]
pub struct GuestImage {
    pub info: ImageInfo,
    /// Guest virtual address, not the host address of the backing buffer.
    pub base: u64,
    bytes: Vec<u8>,
    pub relocation_count: usize,
    headers_size: usize,
    /// Byte ranges changed by loader-side patching since the image was mapped.
    dirty_ranges: Vec<std::ops::Range<usize>>,
}

impl GuestImage {
    /// Use the preferred address unless an alternate guest base is requested.
    /// Import binding is a separate explicit step; TLS and entry points are not run.
    pub fn map(original: &[u8], base: Option<u64>) -> Result<Self> {
        let info = ImageInfo::parse(original)?;
        let size = info.size_of_image as usize;
        ensure!(
            (1..=MAX_IMAGE_BYTES).contains(&size),
            "invalid or oversized guest image ({size} bytes)"
        );
        let base = base.unwrap_or(info.image_base);
        ensure!(base.is_multiple_of(0x10000), "guest base must be aligned to 64 KiB");
        ensure!(base.checked_add(size as u64).is_some(), "guest address range overflows");
        ensure!(info.entry_rva < info.size_of_image, "entry point is outside the image");

        let opt = layout::optional_header_offset(original).context("missing optional header")?;
        let headers = layout::read_u32(original, opt + layout::OPT_SIZE_OF_HEADERS)
            .context("missing size of headers")? as usize;
        ensure!(
            headers >= opt + layout::OPT_SIZE_OF_HEADERS + 4
                && headers <= size
                && headers <= original.len(),
            "invalid image header range"
        );

        // Validate before allocating. Keep separate spans for mapped data and
        // file-backed data, so relocation records cannot come from zero-fill.
        let mut spans = Vec::with_capacity(info.sections.len());
        for section in &info.sections {
            let length = match section.virtual_size {
                0 => section.file_size,
                virtual_size => virtual_size,
            } as usize;
            if length == 0 {
                continue;
            }
            let start = section.rva as usize;
            let end = start.checked_add(length).context("section RVA range overflows")?;
            ensure!(
                start >= headers && end <= size,
                "section '{}' is outside the image body",
                section.name
            );
            let backed = length.min(section.file_size as usize);
            spans.push((start..end, section.file_offset as usize, backed));
        }
        spans.sort_unstable_by_key(|(range, _, _)| range.start);
        ensure!(
            spans.windows(2).all(|pair| pair[0].0.end <= pair[1].0.start),
            "guest image has overlapping sections"
        );

        let relocations = if base != info.image_base {
            ensure!(info.has_relocations, "image has no usable base relocations");
            let at = layout::data_directory_offset(original, layout::dir::BASERELOC)
                .context("missing relocation directory")?;
            let start = layout::read_u32(original, at).context("missing relocation RVA")? as usize;
            let length = layout::read_u32(original, at + 4).context("missing relocation size")? as usize;
            let end = start.checked_add(length).context("relocation range overflows")?;
            let from = if end <= headers {
                Some(start)
            } else {
                spans.iter().find_map(|(range, file, backed)| {
                    (start >= range.start && end <= range.start + *backed)
                        .then(|| *file + (start - range.start))
                })
            }
            .context("relocation directory is not fully file-backed")?;
            Some(&original[from..from + length])
        } else {
            None
        };

        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size).context("allocating guest image")?;
        bytes.resize(size, 0);
        bytes[..headers].copy_from_slice(&original[..headers]);
        for (range, file, backed) in &spans {
            if *backed != 0 {
                bytes[range.start..range.start + *backed]
                    .copy_from_slice(&original[*file..*file + *backed]);
            }
        }
        let relocation_count = match relocations {
            Some(records) => {
                apply_relocations(records, &mut bytes, base.wrapping_sub(info.image_base))?
            }
            None => 0,
        };
        Ok(Self {
            info,
            base,
            bytes,
            relocation_count,
            headers_size: headers,
            dirty_ranges: Vec::new(),
        })
    }

    /// Resolve regular and delay-load imports into host bridge addresses.
    ///
    /// This only patches the image's data buffer; it never executes guest code
    /// or makes the buffer executable. Missing imports are reported and left
    /// untouched, so callers must not start the image while any remain.
    /// All slots are validated before any write, avoiding partial binding on
    /// malformed or duplicate IAT entries.
    pub fn bind_imports(&mut self, resolver: &dyn ImportResolver) -> Result<GuestBindReport> {
        let mut report = GuestBindReport::default();
        let mut patches = Vec::new();
        let mut seen = HashSet::new();

        for module in self.info.imports.iter().chain(&self.info.delay_imports) {
            for entry in &module.entries {
                match resolver.resolve(&module.dll, &entry.symbol) {
                    Resolution::Found { address, provenance } => {
                        ensure!(address != 0, "resolver returned a null address for {}!{}", module.dll, entry.symbol);
                        let slot = entry.iat_slot_rva as usize;
                        let end = slot.checked_add(8).context("IAT slot range overflows")?;
                        ensure!(end <= self.bytes.len(), "IAT slot {slot:#x} is outside the mapped image");
                        ensure!(slot.is_multiple_of(8), "IAT slot {slot:#x} is not 8-byte aligned");
                        ensure!(seen.insert(slot), "duplicate IAT slot {slot:#x}");
                        patches.push((slot, address as u64));
                        match provenance {
                            Provenance::Hle => report.hle += 1,
                            Provenance::Host => report.host += 1,
                            Provenance::Title => report.title += 1,
                        }
                    }
                    Resolution::Missing => report.missing.push(GuestMissingImport {
                        dll: module.dll.clone(),
                        symbol: entry.symbol.to_string(),
                    }),
                }
            }
        }

        for (slot, address) in patches {
            self.bytes[slot..slot + 8].copy_from_slice(&address.to_le_bytes());
            self.record_dirty_range(slot..slot + 8);
        }
        Ok(report)
    }

    /// Copy this mapped image into a shared guest address space using PE section protections.
    ///
    /// Headers are mapped read-only. Each section is mapped independently using
    /// IMAGE_SCN_MEM_READ/WRITE/EXECUTE metadata. Gaps remain unmapped, and
    /// writable-executable sections are rejected by GuestAddressSpace.
    /// This copies bytes; it does not share the image's backing allocation.
    ///
    /// Use map_into_owned when the caller needs to unload this image without
    /// affecting unrelated regions in the same address space.
    pub fn map_into(&self, address_space: &mut GuestAddressSpace) -> Result<()> {
        address_space.map_regions(self.mapping_regions()?)
    }

    /// Map the image as one owned group and return its unload handle.
    ///
    /// The headers and all PE sections are committed atomically. The returned
    /// handle removes only these image regions; stacks and other modules remain
    /// mapped even if their addresses lie between this image's sections.
    pub fn map_into_owned(&self, address_space: &mut GuestAddressSpace) -> Result<GuestMappingHandle> {
        address_space.map_owned_regions(self.mapping_regions()?)
    }

    fn mapping_regions(&self) -> Result<Vec<(u64, Vec<u8>, GuestMemoryPermissions)>> {
        const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
        const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
        const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;

        let mut regions = Vec::with_capacity(self.info.sections.len() + 1);
        regions.push((
            self.base,
            self.bytes[..self.headers_size].to_vec(),
            GuestMemoryPermissions::READ_ONLY,
        ));

        for section in &self.info.sections {
            let length = match section.virtual_size {
                0 => section.file_size,
                size => size,
            } as usize;
            if length == 0 {
                continue;
            }
            let start = section.rva as usize;
            let end = start.checked_add(length).context("section guest range overflows")?;
            ensure!(end <= self.bytes.len(), "section '{}' exceeds mapped image bytes", section.name);
            let flags = section.characteristics;
            let permissions = GuestMemoryPermissions {
                read: flags & IMAGE_SCN_MEM_READ != 0,
                write: flags & IMAGE_SCN_MEM_WRITE != 0,
                execute: flags & IMAGE_SCN_MEM_EXECUTE != 0,
            };
            regions.push((
                self.base.checked_add(section.rva as u64).context("section guest base overflows")?,
                self.bytes[start..end].to_vec(),
                permissions,
            ));
        }
        Ok(regions)
    }

    /// Publish loader-modified image bytes into a previously mapped address space.
    ///
    /// Import binding and write_guest record dirty byte ranges. Only those
    /// ranges are copied, so synchronization does not overwrite unrelated
    /// guest-memory changes. Every dirty range must still fit in one mapped
    /// region. Updates are staged on a clone, so any missing/unmapped range
    /// leaves the destination unchanged. This is a host-side loader operation
    /// and can patch guest read-only regions without granting guest write access.
    pub fn sync_into(&self, address_space: &mut GuestAddressSpace) -> Result<()> {
        let mut staged = address_space.clone();
        for range in &self.dirty_ranges {
            let address = self.base.checked_add(range.start as u64)
                .context("dirty guest image address overflows")?;
            staged.replace_mapped_bytes(address, &self.bytes[range.clone()])
                .with_context(|| format!("synchronizing guest image bytes at RVA {:#x}", range.start))?;
        }
        *address_space = staged;
        Ok(())
    }

    /// Read bytes using a guest virtual address within this mapped image.
    ///
    /// This is a checked translation into the backing Vec, not a general guest
    /// address-space implementation. It does not grant execute permissions or
    /// translate pointers embedded in the data.
    pub fn read_guest(&self, address: u64, length: usize) -> Result<&[u8]> {
        let range = self.guest_range(address, length)?;
        Ok(&self.bytes[range])
    }

    /// Write bytes using a guest virtual address within this mapped image.
    ///
    /// The current mapper has no per-section protection model; this method
    /// checks only that the complete write is inside the mapped image.
    pub fn write_guest(&mut self, address: u64, data: &[u8]) -> Result<()> {
        let range = self.guest_range(address, data.len())?;
        self.bytes[range.clone()].copy_from_slice(data);
        if !range.is_empty() {
            self.record_dirty_range(range);
        }
        Ok(())
    }

    /// Keep dirty spans sorted, disjoint, and non-adjacent.
    ///
    /// Merging adjacent spans is safe because sync_into publishes the exact
    /// backing bytes for the complete merged interval.
    fn record_dirty_range(&mut self, mut range: std::ops::Range<usize>) {
        let first = self.dirty_ranges.partition_point(|existing| existing.end < range.start);
        let mut last = first;
        while last < self.dirty_ranges.len()
            && self.dirty_ranges[last].start <= range.end
        {
            range.start = range.start.min(self.dirty_ranges[last].start);
            range.end = range.end.max(self.dirty_ranges[last].end);
            last += 1;
        }
        self.dirty_ranges.splice(first..last, [range]);
    }

    fn guest_range(&self, address: u64, length: usize) -> Result<std::ops::Range<usize>> {
        let offset = address
            .checked_sub(self.base)
            .context("guest address is below the mapped image base")?;
        let start = usize::try_from(offset).context("guest address offset does not fit host usize")?;
        let end = start
            .checked_add(length)
            .context("guest memory range overflows")?;
        ensure!(end <= self.bytes.len(), "guest memory range is outside the mapped image");
        Ok(start..end)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn entry_address(&self) -> Option<u64> {
        (self.info.entry_rva != 0).then(|| self.base + u64::from(self.info.entry_rva))
    }
}

fn apply_relocations(mut records: &[u8], bytes: &mut [u8], delta: u64) -> Result<usize> {
    let mut count = 0;
    while !records.is_empty() {
        let page = layout::read_u32(records, 0).context("truncated relocation header")?;
        let size = layout::read_u32(records, 4).context("truncated relocation header")? as usize;
        ensure!(page.is_multiple_of(4096), "unaligned relocation page");
        ensure!(size >= 8 && size.is_multiple_of(2) && size <= records.len(), "invalid relocation block size");
        for slot in records[8..size].chunks_exact(2) {
            let word = u16::from_le_bytes([slot[0], slot[1]]);
            match word >> 12 {
                0 => (), // IMAGE_REL_BASED_ABSOLUTE (padding).
                10 => { // IMAGE_REL_BASED_DIR64.
                    let target = page.checked_add(u32::from(word & 0xfff)).context("relocation target RVA overflows")? as usize;
                    let before = layout::read_u64(bytes, target).context("relocation target is outside the image")?;
                    bytes[target..target + 8].copy_from_slice(&before.wrapping_add(delta).to_le_bytes());
                    count += 1;
                }
                kind => bail!("unsupported base relocation type {kind}"),
            }
        }
        records = &records[size..];
    }
    Ok(count)
}

#[cfg(test)]
mod tests;