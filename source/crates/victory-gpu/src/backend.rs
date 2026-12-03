//! Backend-neutral resource operations shared by native GPU implementations.
//!
//! The interface deliberately starts with buffers and RGBA8 textures. It does
//! not pretend that the existing D3D12.X command-list implementation is already
//! portable: command recording, synchronization primitives, descriptors,
//! pipelines, and presentation remain backend-specific until their semantics
//! can be mapped and tested explicitly.

use anyhow::Result;

/// The minimal resource API needed by the first renderer bring-up tests.
///
/// Implementations may block until submitted work completes. The current
/// Metal implementation does so for copies and texture transfers, making
/// returned readback bytes safe for immediate CPU access. A future
/// asynchronous API should add explicit submission and fence types rather
/// than silently changing this contract.
pub trait GpuBackend {
    /// A buffer owned by this backend.
    type Buffer;
    /// A two-dimensional RGBA8 texture owned by this backend.
    type Texture;

    /// Allocate a non-empty GPU buffer.
    fn create_buffer(&self, length: usize) -> Result<Self::Buffer>;

    /// Write bytes into a buffer at the given byte offset.
    fn write_buffer(
        &self,
        buffer: &mut Self::Buffer,
        offset: usize,
        bytes: &[u8],
    ) -> Result<()>;

    /// Read a byte range from a buffer after prior submitted writes complete.
    fn read_buffer(
        &self,
        buffer: &Self::Buffer,
        offset: usize,
        length: usize,
    ) -> Result<Vec<u8>>;

    /// Copy a byte range between buffers and wait until the copy completes.
    fn copy_buffer(
        &self,
        source: &Self::Buffer,
        source_offset: usize,
        destination: &Self::Buffer,
        destination_offset: usize,
        length: usize,
    ) -> Result<()>;

    /// Allocate an RGBA8 texture suitable for rendering and shader reads.
    fn create_rgba8_texture(&self, width: usize, height: usize) -> Result<Self::Texture>;

    /// Upload tightly packed RGBA8 pixels to a texture.
    fn upload_rgba8_texture(&self, texture: &Self::Texture, pixels: &[u8]) -> Result<()>;

    /// Read a texture as tightly packed RGBA8 pixels.
    fn read_rgba8_texture(&self, texture: &Self::Texture) -> Result<Vec<u8>>;

    /// Submit a no-op and wait for the backend to report completion.
    fn wait_idle(&self) -> Result<()>;
}
