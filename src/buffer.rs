//! Safe, RAII-managed GPU buffer resources (`VkBuffer` + bound [`DeviceMemory`]).

use std::fmt;
use std::ptr;
use std::sync::Arc;

use crate::device::{Device, DeviceInner};
use crate::error::{Result, VulkanError};
use crate::flags::{BufferUsageFlags, MemoryPropertyFlags};
use crate::memory::{DeviceMemory, MappedMemory, MappedMemoryMut, MemoryRequirements};
use crate::sys;
use crate::types::SharingMode;

/// Configuration descriptor for creating a GPU [`Buffer`].
#[derive(Debug, Clone)]
pub struct BufferDesc {
    /// Size of the buffer in bytes (must be greater than zero).
    pub size: u64,
    /// Permitted buffer usage flags (must be non-empty).
    pub usage: BufferUsageFlags,
    /// Required memory property flags (e.g. `HOST_VISIBLE | HOST_COHERENT` or `DEVICE_LOCAL`).
    pub memory_properties: MemoryPropertyFlags,
    /// Queue sharing mode (defaults to [`SharingMode::Exclusive`]).
    pub sharing_mode: SharingMode,
}

impl BufferDesc {
    /// Creates a new [`BufferDesc`].
    pub const fn new(
        size: u64,
        usage: BufferUsageFlags,
        memory_properties: MemoryPropertyFlags,
    ) -> Self {
        Self {
            size,
            usage,
            memory_properties,
            sharing_mode: SharingMode::Exclusive,
        }
    }

    /// Convenience descriptor for a CPU-writable staging buffer (`TRANSFER_SRC`).
    pub const fn staging(size: u64) -> Self {
        Self::new(
            size,
            BufferUsageFlags::TRANSFER_SRC,
            MemoryPropertyFlags::HOST_VISIBLE.union(MemoryPropertyFlags::HOST_COHERENT),
        )
    }

    /// Convenience descriptor for a host-visible uniform buffer (`UNIFORM_BUFFER`).
    pub const fn uniform(size: u64) -> Self {
        Self::new(
            size,
            BufferUsageFlags::UNIFORM_BUFFER,
            MemoryPropertyFlags::HOST_VISIBLE.union(MemoryPropertyFlags::HOST_COHERENT),
        )
    }

    /// Convenience descriptor for a device-local vertex buffer (`VERTEX_BUFFER | TRANSFER_DST`).
    pub const fn vertex_device_local(size: u64) -> Self {
        Self::new(
            size,
            BufferUsageFlags::VERTEX_BUFFER.union(BufferUsageFlags::TRANSFER_DST),
            MemoryPropertyFlags::DEVICE_LOCAL,
        )
    }

    /// Convenience descriptor for a host-visible storage buffer (`STORAGE_BUFFER`).
    pub const fn storage_host_visible(size: u64) -> Self {
        Self::new(
            size,
            BufferUsageFlags::STORAGE_BUFFER,
            MemoryPropertyFlags::HOST_VISIBLE.union(MemoryPropertyFlags::HOST_COHERENT),
        )
    }
}

/// Safe, RAII-managed GPU buffer with dedicated bound [`DeviceMemory`].
///
/// On `Drop`, `vkDestroyBuffer` is called strictly before `DeviceMemory` frees its backing
/// memory, honoring the Vulkan specification's teardown ordering.
pub struct Buffer {
    device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkBuffer,
    memory: DeviceMemory,
    size: u64,
    usage: BufferUsageFlags,
}

// SAFETY: `Buffer` exclusively owns its `VkBuffer` and `DeviceMemory`; CPU mapping is guarded.
unsafe impl Send for Buffer {}
unsafe impl Sync for Buffer {}

impl fmt::Debug for Buffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Buffer")
            .field("handle", &self.handle)
            .field("size", &self.size)
            .field("usage", &self.usage)
            .finish()
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `vkDestroyBuffer` runs here before `self.memory` drops and calls `vkFreeMemory`.
            unsafe {
                (self.device.fns.destroy_buffer)(self.device.handle, self.handle, ptr::null())
            };
        }
    }
}

impl Buffer {
    /// Creates a new GPU [`Buffer`], allocates suitable [`DeviceMemory`], and binds it.
    pub fn new(device: &Device, desc: &BufferDesc) -> Result<Self> {
        if desc.size == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "BufferDesc::size",
                reason: "buffer size must be greater than zero",
            });
        }
        if desc.usage.is_empty() {
            return Err(VulkanError::InvalidParameter {
                parameter: "BufferDesc::usage",
                reason: "at least one BufferUsageFlags bit must be set",
            });
        }

        let create_info = sys::VkBufferCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            size: desc.size,
            usage: desc.usage.bits(),
            sharingMode: desc.sharing_mode as i32,
            queueFamilyIndexCount: 0,
            pQueueFamilyIndices: ptr::null(),
        };

        let mut handle: sys::VkBuffer = sys::VK_NULL_HANDLE;
        // SAFETY: `create_info` and `device.inner.handle` are valid.
        let res = unsafe {
            (device.inner.fns.create_buffer)(
                device.inner.handle,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreateBuffer", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateBuffer",
            });
        }

        let mut raw_reqs = sys::VkMemoryRequirements::default();
        // SAFETY: `handle` is a valid `VkBuffer`.
        unsafe {
            (device.inner.fns.get_buffer_memory_requirements)(
                device.inner.handle,
                handle,
                &mut raw_reqs,
            );
        }
        let reqs = MemoryRequirements::from(raw_reqs);

        let mem_type = match device
            .inner
            .find_memory_type(reqs.memory_type_bits, desc.memory_properties)
        {
            Ok(idx) => idx,
            Err(e) => {
                // SAFETY: Clean up buffer on memory type selection failure.
                unsafe {
                    (device.inner.fns.destroy_buffer)(device.inner.handle, handle, ptr::null());
                }
                return Err(e);
            }
        };

        let memory = match DeviceMemory::allocate_inner(Arc::clone(&device.inner), reqs.size, mem_type)
        {
            Ok(m) => m,
            Err(e) => {
                // SAFETY: Clean up buffer on allocation failure.
                unsafe {
                    (device.inner.fns.destroy_buffer)(device.inner.handle, handle, ptr::null());
                }
                return Err(e);
            }
        };

        // SAFETY: `memory` was allocated with `reqs.size` and a compatible `memory_type_index`.
        let bind_res = unsafe {
            (device.inner.fns.bind_buffer_memory)(device.inner.handle, handle, memory.handle, 0)
        };
        if let Err(e) = VulkanError::check_vk("vkBindBufferMemory", bind_res) {
            // SAFETY: Destroy buffer before `memory` drops.
            unsafe {
                (device.inner.fns.destroy_buffer)(device.inner.handle, handle, ptr::null());
            }
            return Err(e);
        }

        Ok(Self {
            device: Arc::clone(&device.inner),
            handle,
            memory,
            size: desc.size,
            usage: desc.usage,
        })
    }

    /// Returns the logical size of this buffer in bytes.
    #[inline]
    pub const fn size(&self) -> u64 {
        self.size
    }

    /// Returns the usage flags this buffer was created with.
    #[inline]
    pub const fn usage(&self) -> BufferUsageFlags {
        self.usage
    }

    /// Returns a reference to the backing [`DeviceMemory`].
    #[inline]
    pub fn memory(&self) -> &DeviceMemory {
        &self.memory
    }

    /// Maps the entire buffer for read-only CPU access.
    pub fn map(&self) -> Result<MappedMemory<'_>> {
        self.memory.map(0, self.size)
    }

    /// Maps the entire buffer for mutable CPU access.
    pub fn map_mut(&self) -> Result<MappedMemoryMut<'_>> {
        self.memory.map_mut(0, self.size)
    }

    /// Maps a sub-range `[offset, offset + size)` for read-only CPU access.
    pub fn map_range(&self, offset: u64, size: u64) -> Result<MappedMemory<'_>> {
        let end = offset.checked_add(size).ok_or(VulkanError::IntegerOverflow {
            context: "Buffer::map_range",
        })?;
        if end > self.size {
            return Err(VulkanError::OutOfBounds {
                context: "Buffer::map_range",
                offset,
                length: size,
                capacity: self.size,
            });
        }
        self.memory.map(offset, size)
    }

    /// Maps a sub-range `[offset, offset + size)` for mutable CPU access.
    pub fn map_range_mut(&self, offset: u64, size: u64) -> Result<MappedMemoryMut<'_>> {
        let end = offset.checked_add(size).ok_or(VulkanError::IntegerOverflow {
            context: "Buffer::map_range_mut",
        })?;
        if end > self.size {
            return Err(VulkanError::OutOfBounds {
                context: "Buffer::map_range_mut",
                offset,
                length: size,
                capacity: self.size,
            });
        }
        self.memory.map_mut(offset, size)
    }

    /// Convenience helper that maps the buffer, writes `data` at `byte_offset`, flushes if
    /// non-coherent, and unmaps automatically.
    pub fn write_bytes(&self, byte_offset: u64, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let data_len = data.len() as u64;
        let end = byte_offset
            .checked_add(data_len)
            .ok_or(VulkanError::IntegerOverflow {
                context: "Buffer::write_bytes",
            })?;
        if end > self.size {
            return Err(VulkanError::OutOfBounds {
                context: "Buffer::write_bytes",
                offset: byte_offset,
                length: data_len,
                capacity: self.size,
            });
        }
        let mut guard = self.memory.map_mut(byte_offset, data_len)?;
        guard.write_bytes(0, data)?;
        guard.flush()?;
        Ok(())
    }

    /// Convenience helper that maps the buffer, invalidates if non-coherent, reads into `dst`,
    /// and unmaps automatically.
    pub fn read_bytes(&self, byte_offset: u64, dst: &mut [u8]) -> Result<()> {
        if dst.is_empty() {
            return Ok(());
        }
        let dst_len = dst.len() as u64;
        let end = byte_offset
            .checked_add(dst_len)
            .ok_or(VulkanError::IntegerOverflow {
                context: "Buffer::read_bytes",
            })?;
        if end > self.size {
            return Err(VulkanError::OutOfBounds {
                context: "Buffer::read_bytes",
                offset: byte_offset,
                length: dst_len,
                capacity: self.size,
            });
        }
        let guard = self.memory.map(byte_offset, dst_len)?;
        guard.invalidate()?;
        dst.copy_from_slice(guard.as_slice());
        Ok(())
    }

    /// Returns the raw `VkBuffer` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}
