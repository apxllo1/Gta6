//! Native macOS Metal device, queue, and shared-buffer bring-up.
//!
//! This is an incremental backend milestone. It proves that the process can
//! acquire the system Metal device, allocate CPU-visible GPU memory, and submit
//! work to its command queue. It is not yet a renderer and does not execute
//! D3D12.X command lists.

use std::ptr;

use anyhow::{Context, Result, anyhow, bail};
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {}

use objc2_metal::{
    MTLBlitCommandEncoder, MTLBuffer, MTLCommandBuffer, MTLCommandBufferStatus,
    MTLCommandEncoder, MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice,
    MTLPixelFormat, MTLResourceOptions, MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
};

/// A retained CPU-visible Metal buffer.
///
/// The shared storage mode is supported on Apple silicon and allows the CPU
/// and GPU to access the same allocation. Synchronization is still the caller's
/// responsibility when the GPU is using the buffer.
pub struct MetalBuffer {
    raw: objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn MTLBuffer>>,
    length: usize,
}

impl MetalBuffer {
    /// Buffer size in bytes.
    pub fn len(&self) -> usize {
        self.length
    }

    /// Whether this buffer has no bytes.
    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    fn checked_range(&self, offset: usize, length: usize) -> Result<()> {
        let end = offset
            .checked_add(length)
            .ok_or_else(|| anyhow!("Metal buffer range overflow"))?;
        if end > self.length {
            bail!(
                "Metal buffer range {offset}..{end} exceeds its {}-byte allocation",
                self.length
            );
        }
        Ok(())
    }

    /// Copy bytes into CPU-visible shared storage.
    pub fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<()> {
        self.checked_range(offset, bytes.len())?;
        if bytes.is_empty() {
            return Ok(());
        }

        let destination = self.raw.contents().as_ptr().cast::<u8>();
        // SAFETY: checked_range proves the destination range is within this
        // live Metal buffer, and the source is valid for bytes.len() bytes.
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), destination.add(offset), bytes.len());
        }
        Ok(())
    }

    /// Copy bytes out of CPU-visible shared storage.
    pub fn read(&self, offset: usize, length: usize) -> Result<Vec<u8>> {
        self.checked_range(offset, length)?;
        let mut bytes = vec![0; length];
        if length == 0 {
            return Ok(bytes);
        }

        let source = self.raw.contents().as_ptr().cast::<u8>();
        // SAFETY: checked_range proves the source range is within this live
        // Metal buffer, and the destination Vec has length bytes.
        unsafe {
            ptr::copy_nonoverlapping(source.add(offset), bytes.as_mut_ptr(), length);
        }
        Ok(bytes)
    }
}

/// A retained private-storage 2D Metal texture.
pub struct MetalTexture {
    raw: objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn MTLTexture>>,
    width: usize,
    height: usize,
}

impl MetalTexture {
    /// Texture width in pixels.
    pub fn width(&self) -> usize {
        self.width
    }

    /// Texture height in pixels.
    pub fn height(&self) -> usize {
        self.height
    }
}

/// A retained native Metal device and its direct command queue.
pub struct MetalBackend {
    // Keep the device alive for at least as long as its queue and resources.
    device: objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn MTLDevice>>,
    queue: objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn MTLCommandQueue>>,
}

impl MetalBackend {
    /// Acquire the system's default Metal device and create a command queue.
    pub fn new() -> Result<Self> {
        let device = MTLCreateSystemDefaultDevice()
            .context("Metal is unavailable: no default Metal device was found")?;
        let queue = device
            .newCommandQueue()
            .context("Metal could not create a command queue")?;

        Ok(Self { device, queue })
    }

    /// Allocate CPU-visible shared storage for a GPU buffer.
    pub fn create_shared_buffer(&self, length: usize) -> Result<MetalBuffer> {
        if length == 0 {
            bail!("Metal buffer length must be greater than zero");
        }
        let raw = self
            .device
            .newBufferWithLength_options(length, MTLResourceOptions::StorageModeShared)
            .context("Metal could not allocate a shared buffer")?;
        Ok(MetalBuffer { raw, length })
    }

    /// Allocate an RGBA8 2D texture for render-target and shader-read use.
    ///
    /// The texture uses Metal's default private storage, which is appropriate
    /// for GPU render targets. CPU readback should go through a staging buffer
    /// and a blit operation rather than directly mapping this texture.
    pub fn create_rgba8_render_target(&self, width: usize, height: usize) -> Result<MetalTexture> {
        if width == 0 || height == 0 {
            bail!("Metal texture dimensions must be greater than zero");
        }
        // Keep dimensions within the baseline 2D texture limit supported by
        // Apple GPU families targeted by this bring-up backend.
        if width > 16_384 || height > 16_384 {
            bail!("Metal texture dimensions exceed the supported 16384-pixel limit");
        }

        // SAFETY: dimensions are nonzero and within the supported 2D limit.
        let descriptor = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                MTLPixelFormat::RGBA8Unorm,
                width,
                height,
                false,
            )
        };
        descriptor.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
        let raw = self
            .device
            .newTextureWithDescriptor(&descriptor)
            .context("Metal could not allocate an RGBA8 render target")?;

        Ok(MetalTexture {
            raw,
            width,
            height,
        })
    }

    /// Copy a checked byte range using a native Metal blit command.
    ///
    /// Both buffers are retained by the caller for the duration of this
    /// synchronous submission. Waiting for completion makes the destination
    /// safe to read from the CPU after this method returns.
    pub fn copy_buffer_range(
        &self,
        source: &MetalBuffer,
        source_offset: usize,
        destination: &MetalBuffer,
        destination_offset: usize,
        length: usize,
    ) -> Result<()> {
        source.checked_range(source_offset, length)?;
        destination.checked_range(destination_offset, length)?;
        if length == 0 {
            return Ok(());
        }

        let command_buffer = self
            .queue
            .commandBuffer()
            .context("Metal could not allocate a command buffer")?;
        let encoder = command_buffer
            .blitCommandEncoder()
            .context("Metal could not create a blit command encoder")?;

        // SAFETY: both ranges were checked against their live allocations;
        // the source and destination buffers stay borrowed until completion.
        unsafe {
            encoder.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                &source.raw,
                source_offset,
                &destination.raw,
                destination_offset,
                length,
            );
        }
        encoder.endEncoding();
        command_buffer.commit();
        command_buffer.waitUntilCompleted();

        let status = command_buffer.status();
        if status != MTLCommandBufferStatus::Completed {
            let detail = command_buffer
                .error()
                .map(|error| format!("{error:?}"))
                .unwrap_or_else(|| "Metal supplied no NSError detail".to_owned());
            return Err(anyhow!(
                "Metal buffer copy finished with status {:?}: {detail}",
                status
            ));
        }
        Ok(())
    }

    /// Submit an empty command buffer and wait for its completion.
    ///
    /// This is a hardware smoke test, not a rendering test. It deliberately
    /// checks the completion status so a failed GPU submission is not reported
    /// as success.
    pub fn submit_empty(&self) -> Result<()> {
        let command_buffer = self
            .queue
            .commandBuffer()
            .context("Metal could not allocate a command buffer")?;
        command_buffer.commit();
        command_buffer.waitUntilCompleted();

        let status = command_buffer.status();
        if status != MTLCommandBufferStatus::Completed {
            let detail = command_buffer
                .error()
                .map(|error| format!("{error:?}"))
                .unwrap_or_else(|| "Metal supplied no NSError detail".to_owned());
            return Err(anyhow!(
                "Metal command buffer finished with status {:?}: {detail}",
                status
            ));
        }
        Ok(())
    }
}

/// Construct a backend, submit one command buffer, and wait for completion.
pub fn smoke_test() -> Result<()> {
    MetalBackend::new()?.submit_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_device_accepts_a_completed_command_buffer() {
        smoke_test().expect("a macOS Metal device should accept an empty command buffer");
    }

    #[test]
    fn shared_buffer_round_trips_cpu_visible_bytes() {
        let backend = MetalBackend::new().expect("a Metal device should be available");
        let mut buffer = backend
            .create_shared_buffer(32)
            .expect("Metal should allocate a small shared buffer");
        let expected = [0x47, 0x54, 0x41, 0x36, 0x2d, 0x6d, 0x65, 0x74, 0x61, 0x6c];

        buffer
            .write(7, &expected)
            .expect("the in-range shared-buffer write should succeed");
        let actual = buffer
            .read(7, expected.len())
            .expect("the in-range shared-buffer read should succeed");

        assert_eq!(actual, expected);
        assert!(buffer.read(30, 3).is_err());
        assert!(buffer.write(31, &[1, 2]).is_err());
    }

    #[test]
    fn allocates_rgba8_render_target_texture() {
        let backend = MetalBackend::new().expect("a Metal device should be available");
        let texture = backend
            .create_rgba8_render_target(64, 32)
            .expect("Metal should allocate a small RGBA8 render target");

        assert_eq!(texture.width(), 64);
        assert_eq!(texture.height(), 32);
        assert!(texture.raw.width() == 64);
        assert!(texture.raw.height() == 32);
        assert!(backend.create_rgba8_render_target(0, 32).is_err());
    }

    #[test]
    fn blit_encoder_copies_a_checked_shared_buffer_range() {
        let backend = MetalBackend::new().expect("a Metal device should be available");
        let mut source = backend
            .create_shared_buffer(64)
            .expect("Metal should allocate a source buffer");
        let destination = backend
            .create_shared_buffer(64)
            .expect("Metal should allocate a destination buffer");
        let expected = b"Metal blit command reached the GPU";

        source
            .write(5, expected)
            .expect("the source payload should fit");

        backend
            .copy_buffer_range(&source, 5, &destination, 11, expected.len())
            .expect("Metal should execute the buffer-to-buffer blit");

        assert_eq!(
            destination.read(11, expected.len()).unwrap(),
            expected
        );
        assert!(backend.copy_buffer_range(&source, 63, &destination, 0, 2).is_err());
    }
}
