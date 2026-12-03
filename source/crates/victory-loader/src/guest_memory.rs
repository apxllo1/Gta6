//! Bounded, permission-checked guest address-space data model.
//!
//! Regions own ordinary host byte buffers. The execute bit is metadata only:
//! this module never creates executable host memory or runs guest code.

use anyhow::{Context, Result, ensure};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_GUEST_MAPPING_ID: AtomicU64 = AtomicU64::new(1);

/// Access rights recorded for one guest-memory region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuestMemoryPermissions {
    pub read: bool,
    pub write: bool,
    /// Metadata for a future execution backend; never grants host execution.
    pub execute: bool,
}

impl GuestMemoryPermissions {
    pub const READ_ONLY: Self = Self { read: true, write: false, execute: false };
    pub const READ_WRITE: Self = Self { read: true, write: true, execute: false };
    pub const READ_EXECUTE: Self = Self { read: true, write: false, execute: true };

    fn validate(self) -> Result<()> {
        ensure!(self.read || self.write || self.execute, "guest region must grant at least one permission");
        ensure!(!(self.write && self.execute), "writable-executable guest regions are not supported");
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct GuestMemoryRegion {
    base: u64,
    end: u64,
    permissions: GuestMemoryPermissions,
    owner: Option<u64>,
    bytes: Vec<u8>,
}

/// Opaque identity for one atomic group of guest-memory regions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GuestMappingHandle(u64);

/// A sorted set of non-overlapping guest virtual-memory regions.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GuestAddressSpace {
    regions: Vec<GuestMemoryRegion>,
}

impl GuestAddressSpace {
    pub fn new() -> Self { Self::default() }

    /// Map a zero-filled region at an exact guest address.
    pub fn map_zeroed(&mut self, base: u64, size: usize, permissions: GuestMemoryPermissions) -> Result<()> {
        ensure!(size > 0, "guest region size must be nonzero");
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size).context("allocating guest region")?;
        bytes.resize(size, 0);
        self.map_bytes(base, bytes, permissions)
    }

    /// Map owned bytes at an exact guest address without assigning a group owner.
    pub fn map_bytes(&mut self, base: u64, bytes: Vec<u8>, permissions: GuestMemoryPermissions) -> Result<()> {
        self.map_bytes_with_owner(base, bytes, permissions, None)
    }

    /// Atomically map a set of ordinary regions without assigning an owner.
    pub(crate) fn map_regions(
        &mut self,
        regions: Vec<(u64, Vec<u8>, GuestMemoryPermissions)>,
    ) -> Result<()> {
        ensure!(!regions.is_empty(), "guest mapping must contain at least one region");
        let mut staged = self.clone();
        for (base, bytes, permissions) in regions {
            staged.map_bytes(base, bytes, permissions)?;
        }
        *self = staged;
        Ok(())
    }

    /// Atomically map a set of regions and return a handle that owns exactly those regions.
    ///
    /// The handle can later unmap its regions without affecting neighboring
    /// mappings, even when other allocations occupy addresses between them.
    pub fn map_owned_regions(
        &mut self,
        regions: Vec<(u64, Vec<u8>, GuestMemoryPermissions)>,
    ) -> Result<GuestMappingHandle> {
        ensure!(!regions.is_empty(), "owned guest mapping must contain at least one region");
        let id = NEXT_GUEST_MAPPING_ID.fetch_update(
            Ordering::Relaxed,
            Ordering::Relaxed,
            |current| current.checked_add(1),
        ).map_err(|_| anyhow::anyhow!("guest mapping handle space exhausted"))?;
        let mut staged = self.clone();
        for (base, bytes, permissions) in regions {
            staged.map_bytes_with_owner(base, bytes, permissions, Some(id))?;
        }
        *self = staged;
        Ok(GuestMappingHandle(id))
    }

    /// Unmap only the regions belonging to a previously returned mapping handle.
    ///
    /// Handles are never reused. A stale handle therefore cannot remove a
    /// later mapping that happens to reuse the same guest virtual address.
    pub fn unmap_mapping(&mut self, handle: GuestMappingHandle) -> Result<usize> {
        let count = self.regions.iter().filter(|region| region.owner == Some(handle.0)).count();
        ensure!(count > 0, "guest mapping handle is stale or unmapped");
        self.regions.retain(|region| region.owner != Some(handle.0));
        Ok(count)
    }

    fn map_bytes_with_owner(
        &mut self,
        base: u64,
        bytes: Vec<u8>,
        permissions: GuestMemoryPermissions,
        owner: Option<u64>,
    ) -> Result<()> {
        ensure!(!bytes.is_empty(), "guest region size must be nonzero");
        permissions.validate()?;
        let size = u64::try_from(bytes.len()).context("guest region size exceeds address width")?;
        let end = base.checked_add(size).context("guest region address range overflows")?;

        let insertion = self.regions.partition_point(|region| region.base < base);
        if insertion > 0 {
            ensure!(self.regions[insertion - 1].end <= base, "guest region overlaps a mapped region");
        }
        if insertion < self.regions.len() {
            ensure!(end <= self.regions[insertion].base, "guest region overlaps a mapped region");
        }
        self.regions.insert(insertion, GuestMemoryRegion { base, end, permissions, owner, bytes });
        Ok(())
    }

    /// Read a fully-contained range from a readable region.
    pub fn read(&self, address: u64, length: usize) -> Result<&[u8]> {
        let region = self.find_region(address, length)?;
        ensure!(region.permissions.read, "guest memory region is not readable");
        let range = Self::region_range(region, address, length)?;
        Ok(&region.bytes[range])
    }

    /// Write a fully-contained range in a writable region.
    pub fn write(&mut self, address: u64, data: &[u8]) -> Result<()> {
        let region_index = self.find_region_index(address, data.len())?;
        let region = &mut self.regions[region_index];
        ensure!(region.permissions.write, "guest memory region is not writable");
        let offset = usize::try_from(address - region.base).context("guest memory offset exceeds host width")?;
        let end = offset.checked_add(data.len()).context("guest memory range overflows")?;
        region.bytes[offset..end].copy_from_slice(data);
        Ok(())
    }

    /// Apply a loader-side patch to bytes inside one mapped region.
    ///
    /// This intentionally bypasses guest write permission, but cannot cross a
    /// region boundary or touch unmapped memory. It is crate-private so normal
    /// guest writes continue to use the permission-checked write method.
    pub(crate) fn replace_mapped_bytes(&mut self, address: u64, bytes: &[u8]) -> Result<()> {
        let index = self.find_region_index(address, bytes.len())?;
        let region = &mut self.regions[index];
        let offset = usize::try_from(address - region.base).context("guest memory offset exceeds host width")?;
        let end = offset.checked_add(bytes.len()).context("guest memory range overflows")?;
        region.bytes[offset..end].copy_from_slice(bytes);
        Ok(())
    }

    /// Unmap every complete region contained in a guest address range.
    ///
    /// The operation is atomic: if the range cuts through any mapped region,
    /// nothing is removed. Gaps are allowed for unowned regions. Owned module
    /// mappings are rejected and must be released through their mapping handle
    /// so a range operation cannot split a module into partially mapped state.
    pub fn unmap_range(&mut self, base: u64, size: usize) -> Result<usize> {
        ensure!(size > 0, "guest unmap range must be nonzero");
        let size = u64::try_from(size).context("guest unmap size exceeds address width")?;
        let end = base.checked_add(size).context("guest unmap range overflows")?;
        let first = self.regions.partition_point(|region| region.end <= base);
        let last = self.regions.partition_point(|region| region.base < end);
        ensure!(first < last, "guest unmap range contains no mapped regions");
        ensure!(
            self.regions[first].base >= base && self.regions[last - 1].end <= end,
            "guest unmap range partially overlaps a mapped region"
        );
        ensure!(
            self.regions[first..last].iter().all(|region| region.owner.is_none()),
            "guest unmap range intersects an owned mapping; use its mapping handle"
        );
        let count = last - first;
        self.regions.drain(first..last);
        Ok(count)
    }

    pub fn region_count(&self) -> usize { self.regions.len() }

    /// Check execute metadata for an address owned by one exact module mapping.
    ///
    /// This is guest permission metadata only; it does not create executable
    /// host memory or authorize the host to call the mapped bytes.
    pub(crate) fn is_executable_in_mapping(
        &self,
        handle: GuestMappingHandle,
        address: u64,
    ) -> bool {
        self.regions.iter().any(|region| {
            region.owner == Some(handle.0)
                && address >= region.base
                && address < region.end
                && region.permissions.execute
        })
    }

    pub fn permissions_at(&self, address: u64) -> Option<GuestMemoryPermissions> {
        self.regions.iter().find(|region| address >= region.base && address < region.end).map(|region| region.permissions)
    }

    fn find_region(&self, address: u64, length: usize) -> Result<&GuestMemoryRegion> {
        let index = self.find_region_index(address, length)?;
        Ok(&self.regions[index])
    }

    fn find_region_index(&self, address: u64, length: usize) -> Result<usize> {
        let length = u64::try_from(length).context("guest access length exceeds address width")?;
        let end = address.checked_add(length).context("guest access range overflows")?;
        let index = self.regions.partition_point(|region| region.base <= address);
        ensure!(index > 0, "guest address is not mapped");
        let candidate = index - 1;
        let region = &self.regions[candidate];
        ensure!(address >= region.base && end <= region.end, "guest access is outside a mapped region");
        Ok(candidate)
    }

    fn region_range(region: &GuestMemoryRegion, address: u64, length: usize) -> Result<std::ops::Range<usize>> {
        let start = usize::try_from(address - region.base).context("guest memory offset exceeds host width")?;
        let end = start.checked_add(length).context("guest memory range overflows")?;
        Ok(start..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_regions_and_checks_read_write_permissions() {
        let mut space = GuestAddressSpace::new();
        space.map_bytes(0x1000, vec![1, 2, 3, 4], GuestMemoryPermissions::READ_WRITE).unwrap();
        space.write(0x1001, &[8, 9]).unwrap();
        assert_eq!(space.read(0x1000, 4).unwrap(), &[1, 8, 9, 4]);
        assert_eq!(space.permissions_at(0x1002), Some(GuestMemoryPermissions::READ_WRITE));

        space.map_bytes(0x2000, vec![5, 6], GuestMemoryPermissions::READ_ONLY).unwrap();
        assert_eq!(space.read(0x2000, 2).unwrap(), &[5, 6]);
        assert!(space.write(0x2000, &[0]).unwrap_err().to_string().contains("not writable"));

        space.map_zeroed(0x3000, 16, GuestMemoryPermissions::READ_EXECUTE).unwrap();
        assert!(space.write(0x3000, &[1]).is_err());
        assert_eq!(space.region_count(), 3);
    }

    #[test]
    fn rejects_overlapping_regions_but_allows_adjacent_regions() {
        let mut space = GuestAddressSpace::new();
        space.map_zeroed(0x1000, 0x100, GuestMemoryPermissions::READ_WRITE).unwrap();
        space.map_zeroed(0x1100, 0x100, GuestMemoryPermissions::READ_WRITE).unwrap();
        assert!(space.map_zeroed(0x1080, 0x100, GuestMemoryPermissions::READ_WRITE).is_err());
        assert!(space.map_zeroed(0x0fff, 2, GuestMemoryPermissions::READ_WRITE).is_err());
        assert_eq!(space.region_count(), 2);
    }

    #[test]
    fn rejects_unmapped_cross_region_overflow_and_invalid_permissions() {
        let mut space = GuestAddressSpace::new();
        space.map_bytes(0x1000, vec![1; 8], GuestMemoryPermissions::READ_WRITE).unwrap();
        space.map_bytes(0x2000, vec![2; 8], GuestMemoryPermissions::READ_WRITE).unwrap();
        assert!(space.read(0x0fff, 1).is_err());
        assert!(space.read(0x1007, 2).is_err());
        assert!(space.read(0x1000, usize::MAX).is_err());
        assert!(space.write(u64::MAX, &[1]).is_err());
        assert!(space.map_zeroed(u64::MAX - 3, 8, GuestMemoryPermissions::READ_WRITE).is_err());
        assert!(space.map_zeroed(0x3000, 0, GuestMemoryPermissions::READ_WRITE).is_err());
        assert!(space.map_zeroed(0x3000, 8, GuestMemoryPermissions { read: false, write: false, execute: false }).is_err());
        assert!(space.map_zeroed(0x3000, 8, GuestMemoryPermissions { read: true, write: true, execute: true }).is_err());
    }

    #[test]
    fn unmaps_complete_regions_atomically_and_preserves_neighbors() {
        let mut space = GuestAddressSpace::new();
        space.map_bytes(0x1000, vec![1; 8], GuestMemoryPermissions::READ_ONLY).unwrap();
        space.map_bytes(0x2000, vec![2; 8], GuestMemoryPermissions::READ_WRITE).unwrap();
        space.map_bytes(0x3000, vec![3; 8], GuestMemoryPermissions::READ_EXECUTE).unwrap();
        space.map_bytes(0x5000, vec![5; 8], GuestMemoryPermissions::READ_ONLY).unwrap();

        // A partial overlap must fail without removing either intersected region.
        assert!(space.unmap_range(0x2004, 0x2000).is_err());
        assert_eq!(space.region_count(), 4);
        assert_eq!(space.read(0x2000, 1).unwrap(), &[2]);
        assert_eq!(space.read(0x3000, 1).unwrap(), &[3]);

        // Gaps inside the range are fine; every complete region is removed.
        assert_eq!(space.unmap_range(0x2000, 8).unwrap(), 1);
        assert_eq!(space.region_count(), 3);
        assert!(space.read(0x2000, 1).is_err());
        assert_eq!(space.read(0x3000, 1).unwrap(), &[3]);
        assert_eq!(space.unmap_range(0x2800, 0x1800).unwrap(), 1);
        assert_eq!(space.region_count(), 2);
        assert_eq!(space.read(0x1000, 1).unwrap(), &[1]);
        assert_eq!(space.read(0x5000, 1).unwrap(), &[5]);
    }

    #[test]
    fn rejects_empty_overflowing_and_unmapped_unmap_ranges() {
        let mut space = GuestAddressSpace::new();
        assert!(space.unmap_range(0x1000, 0).is_err());
        assert!(space.unmap_range(u64::MAX - 3, 8).is_err());
        assert!(space.unmap_range(0x1000, 0x100).is_err());
        space.map_zeroed(0x1000, 8, GuestMemoryPermissions::READ_WRITE).unwrap();
        assert!(space.unmap_range(0x1008, 8).is_err());
        assert_eq!(space.region_count(), 1);
    }

    #[test]
    fn owned_mapping_unmaps_only_its_regions_and_rejects_stale_handles() {
        let mut space = GuestAddressSpace::new();
        let owner = space.map_owned_regions(vec![
            (0x1000, vec![1; 4], GuestMemoryPermissions::READ_ONLY),
            (0x3000, vec![3; 4], GuestMemoryPermissions::READ_EXECUTE),
        ]).unwrap();
        space.map_bytes(0x2000, vec![2; 4], GuestMemoryPermissions::READ_WRITE).unwrap();

        assert_eq!(space.unmap_mapping(owner).unwrap(), 2);
        assert_eq!(space.region_count(), 1);
        assert_eq!(space.read(0x2000, 4).unwrap(), &[2; 4]);
        assert!(space.unmap_mapping(owner).is_err());

        // Reusing the old virtual address must not make the old handle valid again.
        let replacement = space.map_owned_regions(vec![
            (0x1000, vec![9; 4], GuestMemoryPermissions::READ_ONLY),
        ]).unwrap();
        assert!(space.unmap_mapping(owner).is_err());
        assert_eq!(space.read(0x1000, 4).unwrap(), &[9; 4]);
        assert_eq!(space.unmap_mapping(replacement).unwrap(), 1);
        assert_eq!(space.region_count(), 1);
    }

    #[test]
    fn newly_created_handles_do_not_collide_across_cloned_address_spaces() {
        let mut original = GuestAddressSpace::new();
        let original_first = original.map_owned_regions(vec![
            (0x1000, vec![1; 4], GuestMemoryPermissions::READ_ONLY),
        ]).unwrap();
        let mut cloned = original.clone();

        let cloned_only = cloned.map_owned_regions(vec![
            (0x3000, vec![3; 4], GuestMemoryPermissions::READ_ONLY),
        ]).unwrap();
        let original_only = original.map_owned_regions(vec![
            (0x5000, vec![5; 4], GuestMemoryPermissions::READ_ONLY),
        ]).unwrap();

        assert!(original.unmap_mapping(cloned_only).is_err());
        assert!(cloned.unmap_mapping(original_only).is_err());
        assert_eq!(original.read(0x5000, 1).unwrap(), &[5]);
        assert_eq!(cloned.read(0x3000, 1).unwrap(), &[3]);
        assert_eq!(original.unmap_mapping(original_first).unwrap(), 1);
        assert_eq!(cloned.unmap_mapping(original_first).unwrap(), 1);
    }

    #[test]
    fn range_unmap_cannot_partially_remove_an_owned_mapping() {
        let mut space = GuestAddressSpace::new();
        let owner = space.map_owned_regions(vec![
            (0x1000, vec![1; 4], GuestMemoryPermissions::READ_ONLY),
            (0x3000, vec![3; 4], GuestMemoryPermissions::READ_ONLY),
        ]).unwrap();

        assert!(space.unmap_range(0x1000, 4).is_err());
        assert_eq!(space.region_count(), 2);
        assert_eq!(space.read(0x1000, 1).unwrap(), &[1]);
        assert_eq!(space.read(0x3000, 1).unwrap(), &[3]);
        assert_eq!(space.unmap_mapping(owner).unwrap(), 2);
        assert_eq!(space.region_count(), 0);
    }

    #[test]
    fn owned_mapping_is_atomic_when_one_region_conflicts() {
        let mut space = GuestAddressSpace::new();
        space.map_bytes(0x3000, vec![3; 4], GuestMemoryPermissions::READ_ONLY).unwrap();

        let result = space.map_owned_regions(vec![
            (0x1000, vec![1; 4], GuestMemoryPermissions::READ_ONLY),
            (0x3000, vec![8; 4], GuestMemoryPermissions::READ_WRITE),
        ]);
        assert!(result.is_err());
        assert_eq!(space.region_count(), 1);
        assert_eq!(space.read(0x3000, 4).unwrap(), &[3; 4]);
        assert!(space.read(0x1000, 1).is_err());
    }

    #[test]
    fn keeps_regions_sorted_when_mapped_out_of_order() {
        let mut space = GuestAddressSpace::new();
        space.map_bytes(0x3000, vec![3], GuestMemoryPermissions::READ_ONLY).unwrap();
        space.map_bytes(0x1000, vec![1], GuestMemoryPermissions::READ_ONLY).unwrap();
        space.map_bytes(0x2000, vec![2], GuestMemoryPermissions::READ_ONLY).unwrap();
        assert_eq!(space.read(0x1000, 1).unwrap(), &[1]);
        assert_eq!(space.read(0x2000, 1).unwrap(), &[2]);
        assert_eq!(space.read(0x3000, 1).unwrap(), &[3]);
    }
}
