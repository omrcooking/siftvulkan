# siftvulkan

A memory-safe, ergonomic, **zero-dependency**, security-hardened Vulkan 1.0–1.3 frontend for Rust.

`siftvulkan` brings the safety and ergonomics philosophy of `siftx12` to Vulkan:

- **Zero Third-Party Dependencies:** Directly loads `vulkan-1.dll` (Windows), `libvulkan.so.1` (Linux), or `libvulkan.1.dylib` / `libMoltenVK.dylib` (macOS) using native OS dynamic linking and resolves `vkGetInstanceProcAddr` / `vkGetDeviceProcAddr` dispatch tables.
- **FFI Encapsulation & Explicit Safety Invariants:** Every `unsafe` FFI call is encapsulated behind validated Rust types with explicit `// SAFETY:` comments and `#![forbid(unsafe_op_in_unsafe_fn)]`.
- **Zero Panicking Unwraps:** All fallible operations return `siftvulkan::Result<T>` (`VulkanError`), with clippy denies on `unwrap_used`, `expect_used`, `panic`, `todo`, and `unimplemented`.
- **RAII Lifecycle & Teardown Ordering:** Every Vulkan handle (`Instance`, `Device`, `DeviceMemory`, `Buffer`, `Image`, `ImageView`, `Sampler`, `CommandPool`, `CommandBuffer`, `Fence`, `Semaphore`, `ShaderModule`, `RenderPass`, `Framebuffer`, `DescriptorPool`, `PipelineLayout`, `GraphicsPipeline`, `ComputePipeline`, `Surface`, `Swapchain`, `DebugMessenger`) is deterministically destroyed in reverse dependency order on `Drop`.
- **Security & Bounds Hardening:** Checked integer arithmetic on all byte ranges, strict alignment checks on push constants and mapped memory flushes, double-map prevention on `DeviceMemory`, SPIR-V magic/header validation in `SpirvCode`, and panic-safe C FFI trampolines for debug callbacks.

## Quick Start

```rust
use siftvulkan::{
    Buffer, BufferDesc, Device, DeviceDesc, Entry, Instance, InstanceDesc, QueueFlags,
};

fn main() -> siftvulkan::Result<()> {
    let entry = Entry::load()?;
    let instance = Instance::new(&entry, &InstanceDesc::new("hello-siftvulkan"))?;
    let physical = instance.select_best_physical_device()?;
    let qf = physical
        .find_queue_family(QueueFlags::GRAPHICS)
        .ok_or(siftvulkan::VulkanError::NoSuitablePhysicalDevice)?;
    let device = Device::new(&physical, &DeviceDesc::single_queue(qf))?;

    let staging = Buffer::new(&device, &BufferDesc::staging(256))?;
    staging.write_bytes(0, b"hello vulkan!")?;
    Ok(())
}
```

## License

Dual-licensed under either of:

- MIT license ([LICENSE-MIT](LICENSE-MIT))
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))

at your option.
