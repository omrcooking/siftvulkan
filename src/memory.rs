//! RAII device memory allocation and safe CPU mapping guards.
//!
//! [`MappedMemory`] and [`MappedMemoryMut`] guarantee automatic `vkUnmapMemory` on `Drop`,
//! prevent simultaneous double-mapping via an atomic lock, and perform checked bounds and
//! overflow validation on every access.

use std::ffi::c_void;
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::device::{Device, DeviceInner};
use crate::error::{Result, VulkanError};
use crate::flags::MemoryPropertyFlags;
use crate::sys;

/// Memory requirements reported by Vulkan for a buffer or image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryRequirements {
    /// Required allocation size in bytes.
    pub size: u64,
    /// Required memory offset alignment in bytes.
    pub alignment: u64,
    /// Bitmask of supported memory type indices.
    pub memory_type_bits: u32,
}

impl From<sys::VkMemoryRequirements> for MemoryRequirements {
    fn from(raw: sys::VkMemoryRequirements) -> Self {
        Self {
            size: raw.size,
            alignment: raw.alignment,
            memory_type_bits: raw.memoryTypeBits,
        }
    }
}

/// RAII-managed GPU device memory allocation (`VkDeviceMemory`).
pub struct DeviceMemory {
    pub(crate) device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkDeviceMemory,
    size: u64,
    memory_type_index: u32,
    properties: MemoryPropertyFlags,
    is_mapped: AtomicBool,
}

// SAFETY: `VkDeviceMemory` is freed on `Drop` and exclusive CPU mapping is enforced by `is_mapped`.
unsafe impl Send for DeviceMemory {}
unsafe impl Sync for DeviceMemory {}

impl fmt::Debug for DeviceMemory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceMemory")
            .field("handle", &self.handle)
            .field("size", &self.size)
            .field("memory_type_index", &self.memory_type_index)
            .field("properties", &self.properties)
            .finish()
    }
}

impl Drop for DeviceMemory {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: No `MappedMemory` guards can outlive `&self`, so the memory is unmapped.
            unsafe { (self.device.fns.free_memory)(self.device.handle, self.handle, ptr::null()) };
        }
    }
}

impl DeviceMemory {
    /// Allocates `size` bytes of device memory from `memory_type_index`.
    pub fn allocate(device: &Device, size: u64, memory_type_index: u32) -> Result<Self> {
        Self::allocate_inner(Arc::clone(&device.inner), size, memory_type_index)
    }

    pub(crate) fn allocate_inner(
        device: Arc<DeviceInner>,
        size: u64,
        memory_type_index: u32,
    ) -> Result<Self> {
        if size == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "DeviceMemory::size",
                reason: "allocation size must be greater than zero",
            });
        }
        let properties = device.memory_type_flags(memory_type_index)?;

        let alloc_info = sys::VkMemoryAllocateInfo {
            sType: sys::VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
            pNext: ptr::null(),
            allocationSize: size,
            memoryTypeIndex: memory_type_index,
        };

        let mut handle: sys::VkDeviceMemory = sys::VK_NULL_HANDLE;
        // SAFETY: `alloc_info` is valid and `device.handle` is a live `VkDevice`.
        let res = unsafe {
            (device.fns.allocate_memory)(device.handle, &alloc_info, ptr::null(), &mut handle)
        };
        VulkanError::check_vk("vkAllocateMemory", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkAllocateMemory",
            });
        }

        Ok(Self {
            device,
            handle,
            size,
            memory_type_index,
            properties,
            is_mapped: AtomicBool::new(false),
        })
    }

    /// Returns the total allocated size in bytes.
    #[inline]
    pub const fn size(&self) -> u64 {
        self.size
    }

    /// Returns the memory type index used for this allocation.
    #[inline]
    pub const fn memory_type_index(&self) -> u32 {
        self.memory_type_index
    }

    /// Returns the [`MemoryPropertyFlags`] of this allocation.
    #[inline]
    pub const fn properties(&self) -> MemoryPropertyFlags {
        self.properties
    }

    /// Returns `true` if this memory is host-visible and can be mapped to CPU memory.
    #[inline]
    pub const fn is_host_visible(&self) -> bool {
        self.properties.contains(MemoryPropertyFlags::HOST_VISIBLE)
    }

    /// Returns `true` if this memory is host-coherent (no explicit flush/invalidate required).
    #[inline]
    pub const fn is_host_coherent(&self) -> bool {
        self.properties.contains(MemoryPropertyFlags::HOST_COHERENT)
    }

    /// Maps a byte range `[offset, offset + size)` for read-only CPU access.
    pub fn map(&self, offset: u64, size: u64) -> Result<MappedMemory<'_>> {
        let (ptr, len) = self.map_raw(offset, size)?;
        Ok(MappedMemory {
            memory: self,
            ptr: ptr.cast::<u8>(),
            offset,
            len,
        })
    }

    /// Maps a byte range `[offset, offset + size)` for mutable CPU access.
    pub fn map_mut(&self, offset: u64, size: u64) -> Result<MappedMemoryMut<'_>> {
        let (ptr, len) = self.map_raw(offset, size)?;
        Ok(MappedMemoryMut {
            memory: self,
            ptr: ptr.cast::<u8>(),
            offset,
            len,
        })
    }

    fn map_raw(&self, offset: u64, size: u64) -> Result<(*mut c_void, usize)> {
        if !self.is_host_visible() {
            return Err(VulkanError::InvalidState {
                reason: "cannot map DeviceMemory without HOST_VISIBLE property",
            });
        }
        if size == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "map::size",
                reason: "mapped byte size must be greater than zero",
            });
        }
        let end = offset.checked_add(size).ok_or(VulkanError::IntegerOverflow {
            context: "DeviceMemory::map range",
        })?;
        if end > self.size {
            return Err(VulkanError::OutOfBounds {
                context: "DeviceMemory::map",
                offset,
                length: size,
                capacity: self.size,
            });
        }
        let len = usize::try_from(size).map_err(|_| VulkanError::IntegerOverflow {
            context: "DeviceMemory::map usize length",
        })?;

        if self
            .is_mapped
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return Err(VulkanError::InvalidState {
                reason: "DeviceMemory is already mapped",
            });
        }

        let mut data: *mut c_void = ptr::null_mut();
        // SAFETY: Range `[offset, offset + size)` is bounds-checked and exclusive via `is_mapped`.
        let res = unsafe {
            (self.device.fns.map_memory)(
                self.device.handle,
                self.handle,
                offset,
                size,
                0,
                &mut data,
            )
        };
        if let Err(e) = VulkanError::check_vk("vkMapMemory", res) {
            self.is_mapped.store(false, Ordering::Release);
            return Err(e);
        }
        if data.is_null() {
            // SAFETY: Unmap before clearing lock if driver returned a null pointer.
            unsafe { (self.device.fns.unmap_memory)(self.device.handle, self.handle) };
            self.is_mapped.store(false, Ordering::Release);
            return Err(VulkanError::NullHandle {
                context: "vkMapMemory",
            });
        }

        Ok((data, len))
    }

    fn unmap_raw(&self) {
        // SAFETY: Only called by `MappedMemory` / `MappedMemoryMut` Drop while `is_mapped` is true.
        unsafe { (self.device.fns.unmap_memory)(self.device.handle, self.handle) };
        self.is_mapped.store(false, Ordering::Release);
    }

    fn aligned_range(&self, offset: u64, size: u64) -> sys::VkMappedMemoryRange {
        let atom = self.device.non_coherent_atom_size.max(1);
        let aligned_offset = (offset / atom) * atom;
        let end = offset.saturating_add(size).min(self.size);
        let aligned_end = end
            .saturating_add(atom - 1)
            .checked_div(atom)
            .map_or(self.size, |q| q.saturating_mul(atom));
        let range_size = if aligned_end >= self.size {
            sys::VK_WHOLE_SIZE
        } else {
            aligned_end.saturating_sub(aligned_offset)
        };
        sys::VkMappedMemoryRange {
            sType: sys::VK_STRUCTURE_TYPE_MAPPED_MEMORY_RANGE,
            pNext: ptr::null(),
            memory: self.handle,
            offset: aligned_offset,
            size: range_size,
        }
    }

    /// Flushes host writes so they become visible to the GPU (required for non-coherent memory).
    pub fn flush_range(&self, offset: u64, size: u64) -> Result<()> {
        if self.is_host_coherent() {
            return Ok(());
        }
        let range = self.aligned_range(offset, size);
        // SAFETY: `range` is aligned to `nonCoherentAtomSize` and within allocation bounds.
        let res =
            unsafe { (self.device.fns.flush_mapped_memory_ranges)(self.device.handle, 1, &range) };
        VulkanError::check_vk("vkFlushMappedMemoryRanges", res)?;
        Ok(())
    }

    /// Invalidates host caches so GPU writes become visible to the CPU (required for non-coherent memory).
    pub fn invalidate_range(&self, offset: u64, size: u64) -> Result<()> {
        if self.is_host_coherent() {
            return Ok(());
        }
        let range = self.aligned_range(offset, size);
        // SAFETY: `range` is aligned to `nonCoherentAtomSize` and within allocation bounds.
        let res = unsafe {
            (self.device.fns.invalidate_mapped_memory_ranges)(self.device.handle, 1, &range)
        };
        VulkanError::check_vk("vkInvalidateMappedMemoryRanges", res)?;
        Ok(())
    }

    /// Returns the raw `VkDeviceMemory` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}

/// RAII guard for read-only CPU-mapped [`DeviceMemory`]. Automatically unmaps on `Drop`.
pub struct MappedMemory<'a> {
    memory: &'a DeviceMemory,
    ptr: *const u8,
    offset: u64,
    len: usize,
}

impl fmt::Debug for MappedMemory<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MappedMemory")
            .field("offset", &self.offset)
            .field("len", &self.len)
            .finish()
    }
}

impl MappedMemory<'_> {
    /// Returns the mapped bytes as an immutable slice.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: `self.ptr` is valid for `self.len` bytes for the lifetime of this guard.
        unsafe { slice::from_raw_parts(self.ptr, self.len) }
    }

    /// Invalidates host cache for this mapped range on non-coherent memory.
    pub fn invalidate(&self) -> Result<()> {
        self.memory.invalidate_range(self.offset, self.len as u64)
    }
}

impl Deref for MappedMemory<'_> {
    type Target = [u8];
    #[inline]
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

impl Drop for MappedMemory<'_> {
    fn drop(&mut self) {
        self.memory.unmap_raw();
    }
}

/// RAII guard for mutable CPU-mapped [`DeviceMemory`]. Automatically unmaps on `Drop`.
pub struct MappedMemoryMut<'a> {
    memory: &'a DeviceMemory,
    ptr: *mut u8,
    offset: u64,
    len: usize,
}

impl fmt::Debug for MappedMemoryMut<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MappedMemoryMut")
            .field("offset", &self.offset)
            .field("len", &self.len)
            .finish()
    }
}

impl MappedMemoryMut<'_> {
    /// Returns the mapped bytes as an immutable slice.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: `self.ptr` is valid and exclusively mapped for `self.len` bytes.
        unsafe { slice::from_raw_parts(self.ptr, self.len) }
    }

    /// Returns the mapped bytes as a mutable slice.
    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: `self.ptr` is valid and exclusively mapped for `self.len` bytes.
        unsafe { slice::from_raw_parts_mut(self.ptr, self.len) }
    }

    /// Copies `data` into the mapped memory at `byte_offset` with strict bounds and overflow checks.
    pub fn write_bytes(&mut self, byte_offset: usize, data: &[u8]) -> Result<()> {
        let end = byte_offset
            .checked_add(data.len())
            .ok_or(VulkanError::IntegerOverflow {
                context: "MappedMemoryMut::write_bytes",
            })?;
        if end > self.len {
            return Err(VulkanError::OutOfBounds {
                context: "MappedMemoryMut::write_bytes",
                offset: byte_offset as u64,
                length: data.len() as u64,
                capacity: self.len as u64,
            });
        }
        self.as_mut_slice()[byte_offset..end].copy_from_slice(data);
        Ok(())
    }

    /// Flushes host writes to the GPU on non-coherent memory.
    pub fn flush(&self) -> Result<()> {
        self.memory.flush_range(self.offset, self.len as u64)
    }

    /// Invalidates host cache for this mapped range on non-coherent memory.
    pub fn invalidate(&self) -> Result<()> {
        self.memory.invalidate_range(self.offset, self.len as u64)
    }
}

impl Deref for MappedMemoryMut<'_> {
    type Target = [u8];
    #[inline]
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

impl DerefMut for MappedMemoryMut<'_> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.as_mut_slice()
    }
}

impl Drop for MappedMemoryMut<'_> {
    fn drop(&mut self) {
        self.memory.unmap_raw();
    }
}
