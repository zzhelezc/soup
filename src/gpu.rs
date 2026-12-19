//! Metal device, compiled kernels and shared buffers.

use std::ptr::NonNull;

use anyhow::{Context, Result, anyhow, bail};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBuffer, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder, MTLCommandQueue,
    MTLComputeCommandEncoder, MTLComputePipelineState, MTLCreateSystemDefaultDevice, MTLDevice, MTLLibrary,
    MTLResourceOptions, MTLSize,
};

const SHADERS: &str = include_str!("shaders.metal");

pub type Buffer = Retained<ProtocolObject<dyn MTLBuffer>>;
pub type CommandBuffer = Retained<ProtocolObject<dyn MTLCommandBuffer>>;
type Pipeline = Retained<ProtocolObject<dyn MTLComputePipelineState>>;

pub struct Gpu {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pub expose: Pipeline,
    pub scatter: Pipeline,
    pub downsample: Pipeline,
    pub expected_density: Pipeline,
    pub develop: Pipeline,
    pub blur_rows: Pipeline,
    pub blur_columns: Pipeline,
    pub scan: Pipeline,
    pub optical_print: Pipeline,
    pub negative: Pipeline,
}

impl Gpu {
    /// Opens the default GPU and compiles the kernels from source.
    pub fn open() -> Result<Gpu> {
        let device = MTLCreateSystemDefaultDevice().context("this Mac has no Metal GPU")?;
        let library = device
            .newLibraryWithSource_options_error(&NSString::from_str(SHADERS), None)
            .map_err(|error| anyhow!("Metal could not compile shaders.metal: {error}"))?;
        let queue = device
            .newCommandQueue()
            .context("Metal could not create a command queue")?;

        let pipeline = |name: &str| -> Result<Pipeline> {
            let function = library
                .newFunctionWithName(&NSString::from_str(name))
                .with_context(|| format!("shaders.metal has no kernel called {name}"))?;
            device
                .newComputePipelineStateWithFunction_error(&function)
                .map_err(|error| anyhow!("Metal could not build the {name} pipeline: {error}"))
        };

        Ok(Gpu {
            expose: pipeline("expose")?,
            scatter: pipeline("scatter")?,
            downsample: pipeline("downsample")?,
            expected_density: pipeline("expected_density")?,
            develop: pipeline("develop")?,
            blur_rows: pipeline("blur_rows")?,
            blur_columns: pipeline("blur_columns")?,
            scan: pipeline("scan")?,
            optical_print: pipeline("optical_print")?,
            negative: pipeline("negative")?,
            device,
            queue,
        })
    }

    /// A buffer of `count` floats in memory the CPU, GPU and Neural Engine
    /// all see.
    pub fn floats(&self, count: usize) -> Result<Buffer> {
        self.bytes(count * size_of::<f32>())
    }

    pub fn bytes(&self, length: usize) -> Result<Buffer> {
        // Metal refuses zero-length buffers; a frame with no glow still
        // binds one.
        let length = length.max(size_of::<f32>());
        self.device
            .newBufferWithLength_options(length, MTLResourceOptions::StorageModeShared)
            .with_context(|| format!("Metal could not allocate a {length}-byte buffer"))
    }

    pub fn command_buffer(&self) -> Result<CommandBuffer> {
        self.queue
            .commandBuffer()
            .context("Metal could not create a command buffer")
    }

    /// Encodes one kernel over a grid of `grid` threads. `params` is copied
    /// into the command buffer and bound after the buffers.
    pub fn dispatch<P>(
        &self,
        commands: &CommandBuffer,
        pipeline: &Pipeline,
        buffers: &[&Buffer],
        params: &P,
        grid: [usize; 3],
    ) -> Result<()> {
        let encoder = commands
            .computeCommandEncoder()
            .context("Metal could not create a compute encoder")?;
        encoder.setComputePipelineState(pipeline);
        for (index, buffer) in buffers.iter().enumerate() {
            // SAFETY: each buffer is a live MTLBuffer and the kernels bind
            // them at these indices.
            unsafe { encoder.setBuffer_offset_atIndex(Some(buffer), 0, index) };
        }
        let params_pointer = NonNull::from(params).cast();
        // SAFETY: Metal copies `size_of::<P>()` bytes from `params` before
        // this call returns. Every params type is #[repr(C)] and laid out
        // like the struct of the same name in shaders.metal.
        unsafe { encoder.setBytes_length_atIndex(params_pointer, size_of::<P>(), buffers.len()) };

        let width = pipeline.threadExecutionWidth();
        let height = (pipeline.maxTotalThreadsPerThreadgroup() / width).max(1);
        let threadgroup = if grid[1] == 1 {
            MTLSize {
                width: width * height,
                height: 1,
                depth: 1,
            }
        } else {
            MTLSize {
                width,
                height,
                depth: 1,
            }
        };
        let grid = MTLSize {
            width: grid[0],
            height: grid[1],
            depth: grid[2],
        };
        encoder.dispatchThreads_threadsPerThreadgroup(grid, threadgroup);
        encoder.endEncoding();
        Ok(())
    }
}

/// Commits `commands`, waits for it and reports a GPU failure as an error.
pub fn finish(commands: &CommandBuffer, what: &str) -> Result<()> {
    commands.commit();
    finish_committed(commands, what)
}

/// Waits for a command buffer that has already been committed and reports
/// a GPU failure as an error.
pub fn finish_committed(commands: &CommandBuffer, what: &str) -> Result<()> {
    commands.waitUntilCompleted();
    if commands.status() == MTLCommandBufferStatus::Error {
        match commands.error() {
            Some(error) => bail!("the GPU failed while {what}: {error}"),
            None => bail!("the GPU failed while {what}"),
        }
    }
    Ok(())
}

/// The contents of a float buffer.
///
/// # Safety
///
/// No GPU or Neural Engine work that writes `buffer` may be running, and the
/// caller must not hold another slice of the same buffer.
// The memory belongs to the GPU buffer, not to the `Retained` handle we
// borrow, so a mutable slice from a shared reference is what we need; the
// contract above is what keeps it sound.
#[allow(clippy::mut_from_ref)]
pub unsafe fn floats_mut(buffer: &Buffer) -> &mut [f32] {
    let length = buffer.length() / size_of::<f32>();
    let pointer = buffer.contents().cast::<f32>();
    // SAFETY: shared-storage buffers stay mapped for their lifetime, and the
    // caller promises nothing else is touching them.
    unsafe { std::slice::from_raw_parts_mut(pointer.as_ptr(), length) }
}

/// Read-only view of a float buffer.
///
/// # Safety
///
/// No GPU or Neural Engine work that writes `buffer` may be running.
pub unsafe fn floats(buffer: &Buffer) -> &[f32] {
    let length = buffer.length() / size_of::<f32>();
    let pointer = buffer.contents().cast::<f32>();
    // SAFETY: as for `floats_mut`.
    unsafe { std::slice::from_raw_parts(pointer.as_ptr(), length) }
}
