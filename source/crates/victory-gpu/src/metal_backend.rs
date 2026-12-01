//! Adapter from the common resource contract to native Metal.

use anyhow::Result;

use crate::backend::GpuBackend;
use crate::metal::{MetalBackend, MetalBuffer, MetalTexture};

impl GpuBackend for MetalBackend {
    type Buffer = MetalBuffer;
    type Texture = MetalTexture;

    fn create_buffer(&self, length: usize) -> Result<Self::Buffer> {
        self.create_shared_buffer(length)
    }

    fn write_buffer(
        &self,
        buffer: &mut Self::Buffer,
        offset: usize,
        bytes: &[u8],
    ) -> Result<()> {
        buffer.write(offset, bytes)
    }

    fn read_buffer(
        &self,
        buffer: &Self::Buffer,
        offset: usize,
        length: usize,
    ) -> Result<Vec<u8>> {
        buffer.read(offset, length)
    }

    fn copy_buffer(
        &self,
        source: &Self::Buffer,
        source_offset: usize,
        destination: &Self::Buffer,
        destination_offset: usize,
        length: usize,
    ) -> Result<()> {
        self.copy_buffer_range(source, source_offset, destination, destination_offset, length)
    }

    fn create_rgba8_texture(&self, width: usize, height: usize) -> Result<Self::Texture> {
        self.create_rgba8_render_target(width, height)
    }

    fn upload_rgba8_texture(&self, texture: &Self::Texture, pixels: &[u8]) -> Result<()> {
        MetalBackend::upload_rgba8_texture(self, texture, pixels)
    }

    fn read_rgba8_texture(&self, texture: &Self::Texture) -> Result<Vec<u8>> {
        MetalBackend::read_rgba8_texture(self, texture)
    }

    fn wait_idle(&self) -> Result<()> {
        self.submit_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exercise_resource_contract<B: GpuBackend>(backend: &B) {
        let payload = b"backend-neutral resource contract";
        let mut source = backend.create_buffer(64).expect("source buffer");
        let destination = backend.create_buffer(64).expect("destination buffer");

        backend
            .write_buffer(&mut source, 3, payload)
            .expect("buffer upload");
        backend
            .copy_buffer(&source, 3, &destination, 9, payload.len())
            .expect("buffer copy");
        assert_eq!(
            backend
                .read_buffer(&destination, 9, payload.len())
                .expect("buffer readback"),
            payload
        );

        // Width 17 forces a row pitch larger than the tightly packed pixels.
        let texture = backend
            .create_rgba8_texture(17, 9)
            .expect("RGBA8 texture");
        let pixels: Vec<u8> = (0usize..17 * 9 * 4)
            .map(|index| (index.wrapping_mul(29) & 0xff) as u8)
            .collect();
        backend
            .upload_rgba8_texture(&texture, &pixels)
            .expect("texture upload");
        assert_eq!(
            backend.read_rgba8_texture(&texture).expect("texture readback"),
            pixels
        );
        backend.wait_idle().expect("backend idle");
    }

    #[test]
    fn metal_implements_the_backend_neutral_resource_contract() {
        let backend = MetalBackend::new().expect("a Metal device should be available");
        exercise_resource_contract(&backend);
    }
}
