//! Command pools, command buffers, and scoped RAII command recording ([`CommandRecorder`]).

use std::ffi::c_void;
use std::fmt;
use std::ptr;
use std::sync::Arc;

use crate::buffer::Buffer;
use crate::descriptor::DescriptorSet;
use crate::device::{Device, DeviceInner};
use crate::error::{Result, VulkanError};
use crate::flags::{
    AccessFlags, CommandBufferUsageFlags, CommandPoolCreateFlags, ImageAspectFlags,
    PipelineStageFlags, ShaderStageFlags,
};
use crate::image::Image;
use crate::pipeline::{ComputePipeline, GraphicsPipeline, PipelineLayout};
use crate::render_pass::{Framebuffer, RenderPass};
use crate::sys;
use crate::types::{
    ClearValue, Extent3D, ImageLayout, IndexType, Offset3D, PipelineBindPoint, Rect2D, Viewport,
};

pub(crate) struct CommandPoolInner {
    pub(crate) device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkCommandPool,
    pub(crate) queue_family_index: u32,
}

// SAFETY: `VkCommandPool` is destroyed once when the pool and all its command buffers drop.
unsafe impl Send for CommandPoolInner {}

impl Drop for CommandPoolInner {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: All `CommandBuffer`s allocated from this pool hold `Arc<CommandPoolInner>`
            // and free themselves before this `Drop` executes.
            unsafe {
                (self.device.fns.destroy_command_pool)(
                    self.device.handle,
                    self.handle,
                    ptr::null(),
                )
            };
        }
    }
}

/// RAII-managed Vulkan command pool (`VkCommandPool`).
pub struct CommandPool {
    inner: Arc<CommandPoolInner>,
}

impl fmt::Debug for CommandPool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandPool")
            .field("handle", &self.inner.handle)
            .field("queue_family_index", &self.inner.queue_family_index)
            .finish()
    }
}

impl CommandPool {
    /// Creates a new [`CommandPool`] targeting `queue_family_index`.
    pub fn new(
        device: &Device,
        queue_family_index: u32,
        flags: CommandPoolCreateFlags,
    ) -> Result<Self> {
        let create_info = sys::VkCommandPoolCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO,
            pNext: ptr::null(),
            flags: flags.bits(),
            queueFamilyIndex: queue_family_index,
        };
        let mut handle: sys::VkCommandPool = sys::VK_NULL_HANDLE;
        // SAFETY: `create_info` and `device.inner.handle` are valid.
        let res = unsafe {
            (device.inner.fns.create_command_pool)(
                device.inner.handle,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreateCommandPool", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateCommandPool",
            });
        }
        Ok(Self {
            inner: Arc::new(CommandPoolInner {
                device: Arc::clone(&device.inner),
                handle,
                queue_family_index,
            }),
        })
    }

    /// Allocates a single primary [`CommandBuffer`] from this pool.
    pub fn allocate_primary(&mut self) -> Result<CommandBuffer> {
        let mut list = self.allocate_primaries(1)?;
        list.pop().ok_or(VulkanError::NullHandle {
            context: "vkAllocateCommandBuffers",
        })
    }

    /// Allocates `count` primary [`CommandBuffer`]s from this pool.
    pub fn allocate_primaries(&mut self, count: u32) -> Result<Vec<CommandBuffer>> {
        if count == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "CommandPool::allocate_primaries::count",
                reason: "command buffer count must be greater than zero",
            });
        }
        let alloc_info = sys::VkCommandBufferAllocateInfo {
            sType: sys::VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
            pNext: ptr::null(),
            commandPool: self.inner.handle,
            level: 0, // VK_COMMAND_BUFFER_LEVEL_PRIMARY
            commandBufferCount: count,
        };
        let mut handles = vec![ptr::null_mut(); count as usize];
        // SAFETY: `&mut self` enforces external synchronization on `VkCommandPool`.
        let res = unsafe {
            (self.inner.device.fns.allocate_command_buffers)(
                self.inner.device.handle,
                &alloc_info,
                handles.as_mut_ptr(),
            )
        };
        VulkanError::check_vk("vkAllocateCommandBuffers", res)?;

        let mut out = Vec::with_capacity(handles.len());
        for handle in handles {
            if handle.is_null() {
                return Err(VulkanError::NullHandle {
                    context: "vkAllocateCommandBuffers",
                });
            }
            out.push(CommandBuffer {
                pool: Arc::clone(&self.inner),
                handle,
            });
        }
        Ok(out)
    }

    /// Resets the entire command pool and all command buffers allocated from it.
    pub fn reset(&mut self) -> Result<()> {
        // SAFETY: `&mut self` enforces Vulkan external synchronization on `VkCommandPool`.
        let res = unsafe {
            (self.inner.device.fns.reset_command_pool)(
                self.inner.device.handle,
                self.inner.handle,
                0,
            )
        };
        VulkanError::check_vk("vkResetCommandPool", res)?;
        Ok(())
    }

    /// Returns the queue family index associated with this pool.
    #[inline]
    pub fn queue_family_index(&self) -> u32 {
        self.inner.queue_family_index
    }

    /// Returns the raw `VkCommandPool` handle.
    #[inline]
    pub fn raw_handle(&self) -> u64 {
        self.inner.handle
    }
}

/// Safe, RAII-managed primary Vulkan command buffer (`VkCommandBuffer`).
pub struct CommandBuffer {
    pool: Arc<CommandPoolInner>,
    pub(crate) handle: sys::VkCommandBuffer,
}

// SAFETY: `CommandBuffer` is externally synchronized via `&mut self` during recording/reset.
unsafe impl Send for CommandBuffer {}

impl fmt::Debug for CommandBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandBuffer")
            .field("handle", &self.handle)
            .finish()
    }
}

impl Drop for CommandBuffer {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: `self.pool` is kept alive by `Arc<CommandPoolInner>`.
            unsafe {
                (self.pool.device.fns.free_command_buffers)(
                    self.pool.device.handle,
                    self.pool.handle,
                    1,
                    &self.handle,
                );
            }
        }
    }
}

impl CommandBuffer {
    /// Resets this individual command buffer (requires `CommandPoolCreateFlags::RESET_COMMAND_BUFFER`).
    pub fn reset(&mut self) -> Result<()> {
        // SAFETY: `&mut self` ensures exclusive access to the command buffer.
        let res = unsafe { (self.pool.device.fns.reset_command_buffer)(self.handle, 0) };
        VulkanError::check_vk("vkResetCommandBuffer", res)?;
        Ok(())
    }

    /// Begins recording commands and returns a scoped RAII [`CommandRecorder`].
    pub fn begin(&mut self, flags: CommandBufferUsageFlags) -> Result<CommandRecorder<'_>> {
        let begin_info = sys::VkCommandBufferBeginInfo {
            sType: sys::VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
            pNext: ptr::null(),
            flags: flags.bits(),
            pInheritanceInfo: ptr::null(),
        };
        // SAFETY: `&mut self` guarantees exclusive access while `CommandRecorder` is alive.
        let res = unsafe { (self.pool.device.fns.begin_command_buffer)(self.handle, &begin_info) };
        VulkanError::check_vk("vkBeginCommandBuffer", res)?;
        Ok(CommandRecorder {
            cmd: self,
            in_render_pass: false,
            finished: false,
        })
    }

    /// Returns the raw `VkCommandBuffer` handle.
    #[inline]
    pub fn raw_handle(&self) -> *mut c_void {
        self.handle
    }
}

/// Descriptor for copying tightly packed texels from a [`Buffer`] into an [`Image`].
#[derive(Debug, Clone, Copy)]
pub struct BufferCopyToImageDesc {
    /// Target image layout (must be `TransferDstOptimal` or `General`).
    pub dst_layout: ImageLayout,
    /// Byte offset inside the source buffer.
    pub buffer_offset: u64,
    /// Affected image aspect mask.
    pub aspect_mask: ImageAspectFlags,
    /// Target mipmap level.
    pub mip_level: u32,
    /// Texel extent to copy.
    pub extent: Extent3D,
}

/// Buffer memory synchronization barrier descriptor.
#[derive(Debug, Clone, Copy)]
pub struct BufferBarrierDesc {
    /// Source memory access mask.
    pub src_access: AccessFlags,
    /// Destination memory access mask.
    pub dst_access: AccessFlags,
    /// Byte offset into the buffer.
    pub offset: u64,
    /// Byte length of the synchronized range.
    pub size: u64,
}

/// Image layout / access transition barrier descriptor.
#[derive(Debug, Clone, Copy)]
pub struct ImageBarrierDesc {
    /// Source memory access mask.
    pub src_access: AccessFlags,
    /// Destination memory access mask.
    pub dst_access: AccessFlags,
    /// Previous image layout.
    pub old_layout: ImageLayout,
    /// Target image layout.
    pub new_layout: ImageLayout,
    /// Affected image aspect mask.
    pub aspect_mask: ImageAspectFlags,
    /// First mipmap level.
    pub base_mip_level: u32,
    /// Number of mipmap levels.
    pub level_count: u32,
    /// First array layer.
    pub base_array_layer: u32,
    /// Number of array layers.
    pub layer_count: u32,
}

impl ImageBarrierDesc {
    /// Creates a barrier covering a single-mip, single-layer color image transition.
    pub const fn color_transition(
        old_layout: ImageLayout,
        new_layout: ImageLayout,
        src_access: AccessFlags,
        dst_access: AccessFlags,
    ) -> Self {
        Self {
            src_access,
            dst_access,
            old_layout,
            new_layout,
            aspect_mask: ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        }
    }
}

/// Scoped RAII command recorder for a [`CommandBuffer`].
///
/// Enforces render-pass nesting invariants, bounds-checks buffer copies and push constants,
/// and guarantees `vkEndCommandBuffer` is always called on [`CommandRecorder::finish`] or `Drop`.
pub struct CommandRecorder<'a> {
    cmd: &'a mut CommandBuffer,
    in_render_pass: bool,
    finished: bool,
}

impl fmt::Debug for CommandRecorder<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandRecorder")
            .field("in_render_pass", &self.in_render_pass)
            .field("finished", &self.finished)
            .finish()
    }
}

impl Drop for CommandRecorder<'_> {
    fn drop(&mut self) {
        if !self.finished {
            if self.in_render_pass {
                // SAFETY: Close any open render pass cleanly before ending the command buffer.
                unsafe { (self.cmd.pool.device.fns.cmd_end_render_pass)(self.cmd.handle) };
                self.in_render_pass = false;
            }
            // SAFETY: Ensure `vkEndCommandBuffer` is always called even on early return.
            let _ = unsafe { (self.cmd.pool.device.fns.end_command_buffer)(self.cmd.handle) };
            self.finished = true;
        }
    }
}

impl CommandRecorder<'_> {
    /// Begins a render pass instance.
    pub fn begin_render_pass(
        &mut self,
        render_pass: &RenderPass,
        framebuffer: &Framebuffer,
        render_area: Rect2D,
        clear_values: &[ClearValue],
    ) -> Result<()> {
        if self.in_render_pass {
            return Err(VulkanError::InvalidState {
                reason: "cannot begin a render pass while already inside one",
            });
        }
        let raw_clears: Vec<sys::VkClearValue> = clear_values
            .iter()
            .map(|cv| match *cv {
                ClearValue::ColorFloat(c) => sys::VkClearValue {
                    color: sys::VkClearColorValue { float32: c },
                },
                ClearValue::ColorInt(c) => sys::VkClearValue {
                    color: sys::VkClearColorValue { int32: c },
                },
                ClearValue::ColorUint(c) => sys::VkClearValue {
                    color: sys::VkClearColorValue { uint32: c },
                },
                ClearValue::DepthStencil { depth, stencil } => sys::VkClearValue {
                    depthStencil: sys::VkClearDepthStencilValue { depth, stencil },
                },
            })
            .collect();

        let clear_count = u32::try_from(raw_clears.len()).map_err(|_| {
            VulkanError::IntegerOverflow {
                context: "begin_render_pass::clear_values",
            }
        })?;

        let begin_info = sys::VkRenderPassBeginInfo {
            sType: sys::VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO,
            pNext: ptr::null(),
            renderPass: render_pass.handle,
            framebuffer: framebuffer.handle,
            renderArea: render_area,
            clearValueCount: clear_count,
            pClearValues: if raw_clears.is_empty() {
                ptr::null()
            } else {
                raw_clears.as_ptr()
            },
        };

        // SAFETY: Handles and `raw_clears` remain valid for the duration of `vkCmdBeginRenderPass`.
        unsafe {
            (self.cmd.pool.device.fns.cmd_begin_render_pass)(
                self.cmd.handle,
                &begin_info,
                0, // VK_SUBPASS_CONTENTS_INLINE
            );
        }
        self.in_render_pass = true;
        Ok(())
    }

    /// Ends the currently active render pass instance.
    pub fn end_render_pass(&mut self) -> Result<()> {
        if !self.in_render_pass {
            return Err(VulkanError::InvalidState {
                reason: "cannot end render pass when no render pass is active",
            });
        }
        // SAFETY: A render pass is currently active on this command buffer.
        unsafe { (self.cmd.pool.device.fns.cmd_end_render_pass)(self.cmd.handle) };
        self.in_render_pass = false;
        Ok(())
    }

    /// Binds a [`GraphicsPipeline`] to the graphics bind point.
    pub fn bind_graphics_pipeline(&mut self, pipeline: &GraphicsPipeline) {
        // SAFETY: `self.cmd.handle` is recording and `pipeline.handle` is a valid graphics pipeline.
        unsafe {
            (self.cmd.pool.device.fns.cmd_bind_pipeline)(
                self.cmd.handle,
                PipelineBindPoint::Graphics as i32,
                pipeline.handle,
            );
        }
    }

    /// Binds a [`ComputePipeline`] to the compute bind point.
    pub fn bind_compute_pipeline(&mut self, pipeline: &ComputePipeline) {
        // SAFETY: `self.cmd.handle` is recording and `pipeline.handle` is a valid compute pipeline.
        unsafe {
            (self.cmd.pool.device.fns.cmd_bind_pipeline)(
                self.cmd.handle,
                PipelineBindPoint::Compute as i32,
                pipeline.handle,
            );
        }
    }

    /// Sets the dynamic viewport at index 0.
    pub fn set_viewport(&mut self, viewport: Viewport) {
        // SAFETY: `self.cmd.handle` is recording and `viewport` is a valid `VkViewport`.
        unsafe {
            (self.cmd.pool.device.fns.cmd_set_viewport)(self.cmd.handle, 0, 1, &viewport);
        }
    }

    /// Sets the dynamic scissor rectangle at index 0.
    pub fn set_scissor(&mut self, scissor: Rect2D) {
        // SAFETY: `self.cmd.handle` is recording and `scissor` is a valid `VkRect2D`.
        unsafe {
            (self.cmd.pool.device.fns.cmd_set_scissor)(self.cmd.handle, 0, 1, &scissor);
        }
    }

    /// Binds one or more descriptor sets starting at `first_set`.
    pub fn bind_descriptor_sets(
        &mut self,
        bind_point: PipelineBindPoint,
        layout: &PipelineLayout,
        first_set: u32,
        sets: &[&DescriptorSet],
        dynamic_offsets: &[u32],
    ) -> Result<()> {
        if sets.is_empty() {
            return Ok(());
        }
        let raw_sets: Vec<sys::VkDescriptorSet> = sets.iter().map(|s| s.handle).collect();
        let set_count = u32::try_from(raw_sets.len()).map_err(|_| VulkanError::IntegerOverflow {
            context: "bind_descriptor_sets::sets",
        })?;
        let dyn_count =
            u32::try_from(dynamic_offsets.len()).map_err(|_| VulkanError::IntegerOverflow {
                context: "bind_descriptor_sets::dynamic_offsets",
            })?;
        // SAFETY: `raw_sets` and `dynamic_offsets` live through the call.
        unsafe {
            (self.cmd.pool.device.fns.cmd_bind_descriptor_sets)(
                self.cmd.handle,
                bind_point as i32,
                layout.handle,
                first_set,
                set_count,
                raw_sets.as_ptr(),
                dyn_count,
                if dynamic_offsets.is_empty() {
                    ptr::null()
                } else {
                    dynamic_offsets.as_ptr()
                },
            );
        }
        Ok(())
    }

    /// Binds a single vertex buffer at `binding` with a bounds-checked byte `offset`.
    pub fn bind_vertex_buffer(
        &mut self,
        binding: u32,
        buffer: &Buffer,
        offset: u64,
    ) -> Result<()> {
        if offset >= buffer.size() {
            return Err(VulkanError::OutOfBounds {
                context: "bind_vertex_buffer",
                offset,
                length: 1,
                capacity: buffer.size(),
            });
        }
        // SAFETY: `buffer.handle` is valid and `offset < buffer.size()`.
        unsafe {
            (self.cmd.pool.device.fns.cmd_bind_vertex_buffers)(
                self.cmd.handle,
                binding,
                1,
                &buffer.handle,
                &offset,
            );
        }
        Ok(())
    }

    /// Binds an index buffer with a bounds-checked byte `offset`.
    pub fn bind_index_buffer(
        &mut self,
        buffer: &Buffer,
        offset: u64,
        index_type: IndexType,
    ) -> Result<()> {
        if offset >= buffer.size() {
            return Err(VulkanError::OutOfBounds {
                context: "bind_index_buffer",
                offset,
                length: 1,
                capacity: buffer.size(),
            });
        }
        // SAFETY: `buffer.handle` is valid and `offset < buffer.size()`.
        unsafe {
            (self.cmd.pool.device.fns.cmd_bind_index_buffer)(
                self.cmd.handle,
                buffer.handle,
                offset,
                index_type as i32,
            );
        }
        Ok(())
    }

    /// Uploads push constant bytes with strict 4-byte alignment, overflow, and device limit checks.
    pub fn push_constants(
        &mut self,
        layout: &PipelineLayout,
        stages: ShaderStageFlags,
        offset: u32,
        data: &[u8],
    ) -> Result<()> {
        if data.is_empty() {
            return Err(VulkanError::InvalidParameter {
                parameter: "push_constants::data",
                reason: "push constant payload must not be empty",
            });
        }
        if offset % 4 != 0 {
            return Err(VulkanError::InvalidAlignment {
                context: "push_constants::offset",
                value: u64::from(offset),
                required: 4,
            });
        }
        if data.len() % 4 != 0 {
            return Err(VulkanError::InvalidAlignment {
                context: "push_constants::size",
                value: data.len() as u64,
                required: 4,
            });
        }
        let size = u32::try_from(data.len()).map_err(|_| VulkanError::IntegerOverflow {
            context: "push_constants::size",
        })?;
        let end = offset
            .checked_add(size)
            .ok_or(VulkanError::IntegerOverflow {
                context: "push_constants range",
            })?;
        let max_size = self.cmd.pool.device.max_push_constants_size;
        if end > max_size {
            return Err(VulkanError::OutOfBounds {
                context: "push_constants (maxPushConstantsSize)",
                offset: u64::from(offset),
                length: u64::from(size),
                capacity: u64::from(max_size),
            });
        }
        // SAFETY: Offset and size are 4-byte aligned and within `maxPushConstantsSize`.
        unsafe {
            (self.cmd.pool.device.fns.cmd_push_constants)(
                self.cmd.handle,
                layout.handle,
                stages.bits(),
                offset,
                size,
                data.as_ptr().cast::<c_void>(),
            );
        }
        Ok(())
    }

    /// Records a non-indexed draw call (must be called inside an active render pass).
    pub fn draw(
        &mut self,
        vertex_count: u32,
        instance_count: u32,
        first_vertex: u32,
        first_instance: u32,
    ) -> Result<()> {
        if !self.in_render_pass {
            return Err(VulkanError::InvalidState {
                reason: "draw must be recorded inside an active render pass",
            });
        }
        // SAFETY: Inside an active render pass on a recording command buffer.
        unsafe {
            (self.cmd.pool.device.fns.cmd_draw)(
                self.cmd.handle,
                vertex_count,
                instance_count,
                first_vertex,
                first_instance,
            );
        }
        Ok(())
    }

    /// Records an indexed draw call (must be called inside an active render pass).
    pub fn draw_indexed(
        &mut self,
        index_count: u32,
        instance_count: u32,
        first_index: u32,
        vertex_offset: i32,
        first_instance: u32,
    ) -> Result<()> {
        if !self.in_render_pass {
            return Err(VulkanError::InvalidState {
                reason: "draw_indexed must be recorded inside an active render pass",
            });
        }
        // SAFETY: Inside an active render pass on a recording command buffer.
        unsafe {
            (self.cmd.pool.device.fns.cmd_draw_indexed)(
                self.cmd.handle,
                index_count,
                instance_count,
                first_index,
                vertex_offset,
                first_instance,
            );
        }
        Ok(())
    }

    /// Dispatches compute workgroups (must be called outside a render pass).
    pub fn dispatch(&mut self, group_x: u32, group_y: u32, group_z: u32) -> Result<()> {
        if self.in_render_pass {
            return Err(VulkanError::InvalidState {
                reason: "dispatch cannot be recorded inside a render pass",
            });
        }
        // SAFETY: Outside a render pass on a recording command buffer.
        unsafe {
            (self.cmd.pool.device.fns.cmd_dispatch)(self.cmd.handle, group_x, group_y, group_z);
        }
        Ok(())
    }

    /// Copies `size` bytes from `src` at `src_offset` to `dst` at `dst_offset`
    /// with strict bounds and integer overflow validation.
    pub fn copy_buffer(
        &mut self,
        src: &Buffer,
        dst: &Buffer,
        src_offset: u64,
        dst_offset: u64,
        size: u64,
    ) -> Result<()> {
        if self.in_render_pass {
            return Err(VulkanError::InvalidState {
                reason: "copy_buffer cannot be recorded inside a render pass",
            });
        }
        if size == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "copy_buffer::size",
                reason: "copy size must be greater than zero",
            });
        }
        let src_end = src_offset
            .checked_add(size)
            .ok_or(VulkanError::IntegerOverflow {
                context: "copy_buffer::src range",
            })?;
        if src_end > src.size() {
            return Err(VulkanError::OutOfBounds {
                context: "copy_buffer::src",
                offset: src_offset,
                length: size,
                capacity: src.size(),
            });
        }
        let dst_end = dst_offset
            .checked_add(size)
            .ok_or(VulkanError::IntegerOverflow {
                context: "copy_buffer::dst range",
            })?;
        if dst_end > dst.size() {
            return Err(VulkanError::OutOfBounds {
                context: "copy_buffer::dst",
                offset: dst_offset,
                length: size,
                capacity: dst.size(),
            });
        }

        let region = sys::VkBufferCopy {
            srcOffset: src_offset,
            dstOffset: dst_offset,
            size,
        };
        // SAFETY: Both buffers and region ranges are bounds-checked above.
        unsafe {
            (self.cmd.pool.device.fns.cmd_copy_buffer)(
                self.cmd.handle,
                src.handle,
                dst.handle,
                1,
                &region,
            );
        }
        Ok(())
    }

    /// Copies tightly packed texel data from a staging [`Buffer`] into a 2D/3D [`Image`].
    pub fn copy_buffer_to_image(
        &mut self,
        src: &Buffer,
        dst: &Image,
        desc: BufferCopyToImageDesc,
    ) -> Result<()> {
        if self.in_render_pass {
            return Err(VulkanError::InvalidState {
                reason: "copy_buffer_to_image cannot be recorded inside a render pass",
            });
        }
        if desc.buffer_offset >= src.size() {
            return Err(VulkanError::OutOfBounds {
                context: "copy_buffer_to_image::buffer_offset",
                offset: desc.buffer_offset,
                length: 1,
                capacity: src.size(),
            });
        }
        let region = sys::VkBufferImageCopy {
            bufferOffset: desc.buffer_offset,
            bufferRowLength: 0,
            bufferImageHeight: 0,
            imageSubresource: sys::VkImageSubresourceLayers {
                aspectMask: desc.aspect_mask.bits(),
                mipLevel: desc.mip_level,
                baseArrayLayer: 0,
                layerCount: 1,
            },
            imageOffset: Offset3D::default(),
            imageExtent: desc.extent,
        };
        // SAFETY: Buffers, image handles, and region struct are valid.
        unsafe {
            (self.cmd.pool.device.fns.cmd_copy_buffer_to_image)(
                self.cmd.handle,
                src.handle,
                dst.handle,
                desc.dst_layout as i32,
                1,
                &region,
            );
        }
        Ok(())
    }

    /// Records a buffer memory barrier between `src_stage` and `dst_stage` with bounds checks.
    pub fn buffer_barrier(
        &mut self,
        src_stage: PipelineStageFlags,
        dst_stage: PipelineStageFlags,
        buffer: &Buffer,
        desc: BufferBarrierDesc,
    ) -> Result<()> {
        if self.in_render_pass {
            return Err(VulkanError::InvalidState {
                reason: "buffer_barrier cannot be recorded inside a render pass",
            });
        }
        if desc.size == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "BufferBarrierDesc::size",
                reason: "barrier size must be greater than zero",
            });
        }
        let end = desc
            .offset
            .checked_add(desc.size)
            .ok_or(VulkanError::IntegerOverflow {
                context: "buffer_barrier range",
            })?;
        if end > buffer.size() {
            return Err(VulkanError::OutOfBounds {
                context: "buffer_barrier",
                offset: desc.offset,
                length: desc.size,
                capacity: buffer.size(),
            });
        }

        let barrier = sys::VkBufferMemoryBarrier {
            sType: sys::VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER,
            pNext: ptr::null(),
            srcAccessMask: desc.src_access.bits(),
            dstAccessMask: desc.dst_access.bits(),
            srcQueueFamilyIndex: sys::VK_QUEUE_FAMILY_IGNORED,
            dstQueueFamilyIndex: sys::VK_QUEUE_FAMILY_IGNORED,
            buffer: buffer.handle,
            offset: desc.offset,
            size: desc.size,
        };
        // SAFETY: `barrier` is bounds-checked and lives through `vkCmdPipelineBarrier`.
        unsafe {
            (self.cmd.pool.device.fns.cmd_pipeline_barrier)(
                self.cmd.handle,
                src_stage.bits(),
                dst_stage.bits(),
                0,
                0,
                ptr::null(),
                1,
                &barrier,
                0,
                ptr::null(),
            );
        }
        Ok(())
    }

    /// Records an image layout/memory barrier between `src_stage` and `dst_stage`.
    pub fn image_barrier(
        &mut self,
        src_stage: PipelineStageFlags,
        dst_stage: PipelineStageFlags,
        image: &Image,
        desc: ImageBarrierDesc,
    ) -> Result<()> {
        if self.in_render_pass {
            return Err(VulkanError::InvalidState {
                reason: "image_barrier cannot be recorded inside a render pass",
            });
        }
        let barrier = sys::VkImageMemoryBarrier {
            sType: sys::VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
            pNext: ptr::null(),
            srcAccessMask: desc.src_access.bits(),
            dstAccessMask: desc.dst_access.bits(),
            oldLayout: desc.old_layout as i32,
            newLayout: desc.new_layout as i32,
            srcQueueFamilyIndex: sys::VK_QUEUE_FAMILY_IGNORED,
            dstQueueFamilyIndex: sys::VK_QUEUE_FAMILY_IGNORED,
            image: image.handle,
            subresourceRange: sys::VkImageSubresourceRange {
                aspectMask: desc.aspect_mask.bits(),
                baseMipLevel: desc.base_mip_level,
                levelCount: desc.level_count,
                baseArrayLayer: desc.base_array_layer,
                layerCount: desc.layer_count,
            },
        };
        // SAFETY: `barrier` is valid and lives through `vkCmdPipelineBarrier`.
        unsafe {
            (self.cmd.pool.device.fns.cmd_pipeline_barrier)(
                self.cmd.handle,
                src_stage.bits(),
                dst_stage.bits(),
                0,
                0,
                ptr::null(),
                0,
                ptr::null(),
                1,
                &barrier,
            );
        }
        Ok(())
    }

    /// Finishes command recording by calling `vkEndCommandBuffer`.
    ///
    /// Returns [`VulkanError::InvalidState`] if a render pass was not closed first.
    pub fn finish(mut self) -> Result<()> {
        if self.in_render_pass {
            return Err(VulkanError::InvalidState {
                reason: "cannot finish CommandRecorder while a render pass is still active",
            });
        }
        self.finished = true;
        // SAFETY: Command buffer is in recording state and outside any render pass.
        let res = unsafe { (self.cmd.pool.device.fns.end_command_buffer)(self.cmd.handle) };
        VulkanError::check_vk("vkEndCommandBuffer", res)?;
        Ok(())
    }
}
