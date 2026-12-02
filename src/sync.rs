//! GPU/CPU synchronization primitives: [`Fence`] and [`Semaphore`].

use std::fmt;
use std::ptr;
use std::sync::Arc;

use crate::device::{Device, DeviceInner};
use crate::error::{Result, VkResultCode, VulkanError};
use crate::sys;

/// RAII wrapper for a Vulkan CPU-GPU synchronization fence (`VkFence`).
pub struct Fence {
    device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkFence,
}

// SAFETY: `VkFence` is owned exclusively by this struct and destroyed in `Drop`.
unsafe impl Send for Fence {}

impl fmt::Debug for Fence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fence")
            .field("handle", &self.handle)
            .finish()
    }
}

impl Drop for Fence {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `self.device.handle` is alive and `self.handle` is a valid `VkFence`.
            unsafe { (self.device.fns.destroy_fence)(self.device.handle, self.handle, ptr::null()) };
        }
    }
}

impl Fence {
    /// Creates a new [`Fence`]. If `signaled` is `true`, the fence starts in the signaled state.
    pub fn new(device: &Device, signaled: bool) -> Result<Self> {
        let create_info = sys::VkFenceCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_FENCE_CREATE_INFO,
            pNext: ptr::null(),
            flags: if signaled { 0x0000_0001 } else { 0 },
        };
        let mut handle: sys::VkFence = sys::VK_NULL_HANDLE;
        // SAFETY: `create_info` and `device.inner.handle` are valid.
        let res = unsafe {
            (device.inner.fns.create_fence)(
                device.inner.handle,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreateFence", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateFence",
            });
        }
        Ok(Self {
            device: Arc::clone(&device.inner),
            handle,
        })
    }

    /// Waits up to `timeout_ns` nanoseconds for the fence to become signaled.
    ///
    /// Returns `Ok(true)` if signaled, or `Ok(false)` if the timeout expired (`VK_TIMEOUT`).
    pub fn wait(&self, timeout_ns: u64) -> Result<bool> {
        // SAFETY: `self.handle` is a valid `VkFence`.
        let res = unsafe {
            (self.device.fns.wait_for_fences)(
                self.device.handle,
                1,
                &self.handle,
                sys::VK_TRUE,
                timeout_ns,
            )
        };
        let code = VulkanError::check_vk("vkWaitForFences", res)?;
        Ok(code != VkResultCode::TIMEOUT)
    }

    /// Waits indefinitely (`u64::MAX` ns) until the fence is signaled.
    pub fn wait_forever(&self) -> Result<()> {
        let _ = self.wait(u64::MAX)?;
        Ok(())
    }

    /// Resets the fence to the unsignaled state.
    pub fn reset(&mut self) -> Result<()> {
        // SAFETY: `&mut self` enforces Vulkan's external synchronization requirement on `vkResetFences`.
        let res = unsafe { (self.device.fns.reset_fences)(self.device.handle, 1, &self.handle) };
        VulkanError::check_vk("vkResetFences", res)?;
        Ok(())
    }

    /// Non-blocking query returning `true` if the fence is currently signaled.
    pub fn is_signaled(&self) -> Result<bool> {
        // SAFETY: `self.handle` is a valid `VkFence`.
        let res = unsafe { (self.device.fns.get_fence_status)(self.device.handle, self.handle) };
        let code = VulkanError::check_vk("vkGetFenceStatus", res)?;
        Ok(code == VkResultCode::SUCCESS)
    }

    /// Returns the raw `VkFence` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}

/// RAII wrapper for a Vulkan GPU-GPU binary semaphore (`VkSemaphore`).
pub struct Semaphore {
    device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkSemaphore,
}

// SAFETY: `VkSemaphore` is owned exclusively by this struct and destroyed in `Drop`.
unsafe impl Send for Semaphore {}

impl fmt::Debug for Semaphore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Semaphore")
            .field("handle", &self.handle)
            .finish()
    }
}

impl Drop for Semaphore {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `self.device.handle` is alive and `self.handle` is a valid `VkSemaphore`.
            unsafe {
                (self.device.fns.destroy_semaphore)(self.device.handle, self.handle, ptr::null())
            };
        }
    }
}

impl Semaphore {
    /// Creates a new binary [`Semaphore`].
    pub fn new(device: &Device) -> Result<Self> {
        let create_info = sys::VkSemaphoreCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
        };
        let mut handle: sys::VkSemaphore = sys::VK_NULL_HANDLE;
        // SAFETY: `create_info` and `device.inner.handle` are valid.
        let res = unsafe {
            (device.inner.fns.create_semaphore)(
                device.inner.handle,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreateSemaphore", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateSemaphore",
            });
        }
        Ok(Self {
            device: Arc::clone(&device.inner),
            handle,
        })
    }

    /// Returns the raw `VkSemaphore` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}
