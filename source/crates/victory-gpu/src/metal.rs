//! Native macOS Metal device and command-queue bring-up.
//!
//! This is deliberately a small first milestone: it proves that the process can
//! acquire the system Metal device and submit work to its command queue. It is
//! not yet a renderer and does not execute D3D12.X command lists.

use anyhow::{Context, Result, anyhow};
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {}

use objc2_metal::{
    MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandQueue, MTLCreateSystemDefaultDevice,
    MTLDevice,
};

/// A retained native Metal device and its direct command queue.
pub struct MetalBackend {
    // Keep the device alive for at least as long as its queue.
    _device: objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn MTLDevice>>,
    queue: objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn MTLCommandQueue>>,
}

impl MetalBackend {
    /// Acquire the system's default Metal device and create a command queue.
    pub fn new() -> Result<Self> {
        // SAFETY: Metal's factory returns a retained Objective-C object or nil.
        let device = unsafe { MTLCreateSystemDefaultDevice() }
            .context("Metal is unavailable: no default Metal device was found")?;
        let queue = device
            .newCommandQueue()
            .context("Metal could not create a command queue")?;

        Ok(Self {
            _device: device,
            queue,
        })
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
}
