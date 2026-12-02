//! # siftvulkan
//!
//! A memory-safe, ergonomic, zero-dependency, security-hardened Vulkan 1.0–1.3 frontend for Rust.
//!
//! `siftvulkan` brings the safety philosophy of `siftx12` to Vulkan:
//!
//! - **Zero Third-Party Dependencies:** Directly loads `vulkan-1.dll` / `libvulkan.so.1` /
//!   `libvulkan.1.dylib` via native OS dynamic linking and resolves dispatch tables through
//!   `vkGetInstanceProcAddr` and `vkGetDeviceProcAddr`.
//! - **FFI Encapsulation & Explicit Safety Invariants:** Every `unsafe` FFI call is confined
//!   behind validated Rust types with explicit `// SAFETY:` documentation and
//!   `#![forbid(unsafe_op_in_unsafe_fn)]`.
//! - **Zero Panicking Unwraps:** All fallible operations return [`Result<T>`] (`VulkanError`),
//!   with clippy denies on `unwrap_used`, `expect_used`, `panic`, `todo`, and `unimplemented`.
//! - **RAII Resource Lifecycle & Teardown Ordering:** Every Vulkan handle (`Instance`, `Device`,
//!   `DeviceMemory`, `Buffer`, `Image`, `ImageView`, `Sampler`, `CommandPool`, `CommandBuffer`,
//!   `Fence`, `Semaphore`, `ShaderModule`, `RenderPass`, `Framebuffer`, `DescriptorPool`,
//!   `PipelineLayout`, `GraphicsPipeline`, `ComputePipeline`, `Surface`, `Swapchain`,
//!   `DebugMessenger`) is deterministically destroyed in reverse dependency order on `Drop`.
//! - **Security & Bounds Hardening:** Checked integer arithmetic on all byte ranges, strict
//!   alignment checks on push constants and mapped memory flushes, double-map prevention on
//!   [`DeviceMemory`], SPIR-V magic/header validation in [`SpirvCode`], and panic-safe C FFI
//!   trampolines for debug callbacks.
//!
//! ## Quick Start
//!
//! ```no_run
//! use siftvulkan::{Buffer, BufferDesc, Device, DeviceDesc, Entry, Instance, InstanceDesc, QueueFlags};
//!
//! fn main() -> siftvulkan::Result<()> {
//!     let entry = Entry::load()?;
//!     let instance = Instance::new(&entry, &InstanceDesc::new("hello-siftvulkan"))?;
//!     let physical = instance.select_best_physical_device()?;
//!     let qf = physical
//!         .find_queue_family(QueueFlags::GRAPHICS)
//!         .ok_or(siftvulkan::VulkanError::NoSuitablePhysicalDevice)?;
//!     let device = Device::new(&physical, &DeviceDesc::single_queue(qf))?;
//!
//!     let staging = Buffer::new(&device, &BufferDesc::staging(256))?;
//!     staging.write_bytes(0, b"hello vulkan!")?;
//!     Ok(())
//! }
//! ```

pub mod buffer;
pub mod command;
pub mod descriptor;
pub mod device;
pub mod error;
pub mod flags;
pub mod image;
pub mod instance;
pub mod loader;
pub mod memory;
pub mod pipeline;
pub mod render_pass;
pub mod shader;
pub mod surface;
pub mod sync;
pub(crate) mod sys;
pub mod types;

// Core re-exports
pub use buffer::{Buffer, BufferDesc};
pub use command::{
    BufferBarrierDesc, BufferCopyToImageDesc, CommandBuffer, CommandPool, CommandRecorder,
    ImageBarrierDesc,
};
pub use descriptor::{
    DescriptorPool, DescriptorPoolSize, DescriptorSet, DescriptorSetLayout,
    DescriptorSetLayoutBinding,
};
pub use device::{Device, DeviceDesc, Queue, QueueRequest, SubmitInfo};
pub use error::{Result, VkResultCode, VulkanError};
pub use flags::{
    AccessFlags, BufferUsageFlags, ColorComponentFlags, CommandBufferUsageFlags,
    CommandPoolCreateFlags, CompositeAlphaFlags, CullModeFlags, DebugMessageTypeFlags,
    DebugSeverityFlags, DescriptorPoolCreateFlags, ImageAspectFlags, ImageUsageFlags,
    MemoryHeapFlags, MemoryPropertyFlags, PipelineStageFlags, QueueFlags, SampleCountFlags,
    ShaderStageFlags, SurfaceTransformFlags,
};
pub use image::{Image, ImageDesc, ImageView, ImageViewDesc, Sampler, SamplerDesc};
pub use instance::{
    DebugMessenger, ExtensionInfo, Instance, InstanceDesc, LayerInfo, MemoryHeapInfo,
    MemoryTypeInfo, PhysicalDevice, PhysicalDeviceInfo, QueueFamilyInfo,
};
pub use loader::Entry;
pub use memory::{DeviceMemory, MappedMemory, MappedMemoryMut, MemoryRequirements};
pub use pipeline::{
    ColorBlendAttachment, ComputePipeline, GraphicsPipeline, GraphicsPipelineDesc, PipelineLayout,
    PushConstantRange, VertexInputAttribute, VertexInputBinding,
};
pub use render_pass::{
    AttachmentDesc, AttachmentRef, Framebuffer, RenderPass, RenderPassDesc, SubpassDependency,
    SubpassDesc,
};
pub use shader::{ShaderModule, SpirvCode, SPIRV_MAGIC, SPIRV_MIN_WORDS};
pub use surface::{
    AcquiredImage, Surface, SurfaceCapabilities, SurfaceFormat, Swapchain, SwapchainDesc,
};
pub use sync::{Fence, Semaphore};
pub use types::{
    ApiVersion, BlendFactor, BlendOp, ClearValue, ColorSpace, CompareOp, DescriptorType, Extent2D,
    Extent3D, Filter, Format, FrontFace, ImageLayout, ImageTiling, ImageType, ImageViewType,
    IndexType, LoadOp, Offset2D, Offset3D, PhysicalDeviceType, PipelineBindPoint, PolygonMode,
    PresentMode, PrimitiveTopology, Rect2D, SamplerAddressMode, SamplerMipmapMode, SharingMode,
    StoreOp, VertexInputRate, Viewport,
};
