//! Descriptor set layouts, descriptor pools, and bounds-checked descriptor updates.

use std::fmt;
use std::ptr;
use std::sync::Arc;

use crate::buffer::Buffer;
use crate::device::{Device, DeviceInner};
use crate::error::{Result, VulkanError};
use crate::flags::{DescriptorPoolCreateFlags, ShaderStageFlags};
use crate::image::{ImageView, Sampler};
use crate::sys;
use crate::types::{DescriptorType, ImageLayout};

/// Single binding entry within a [`DescriptorSetLayout`].
#[derive(Debug, Clone, Copy)]
pub struct DescriptorSetLayoutBinding {
    /// Shader binding number (`layout(binding = N)`).
    pub binding: u32,
    /// Descriptor resource type.
    pub descriptor_type: DescriptorType,
    /// Number of descriptors in this binding array (`>= 1`).
    pub descriptor_count: u32,
    /// Shader stages that may access this binding.
    pub stage_flags: ShaderStageFlags,
}

/// RAII wrapper for a Vulkan descriptor set layout (`VkDescriptorSetLayout`).
pub struct DescriptorSetLayout {
    device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkDescriptorSetLayout,
}

// SAFETY: `VkDescriptorSetLayout` is immutable after creation and destroyed in `Drop`.
unsafe impl Send for DescriptorSetLayout {}
unsafe impl Sync for DescriptorSetLayout {}

impl fmt::Debug for DescriptorSetLayout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DescriptorSetLayout")
            .field("handle", &self.handle)
            .finish()
    }
}

impl Drop for DescriptorSetLayout {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `self.device.handle` is alive and `self.handle` is valid.
            unsafe {
                (self.device.fns.destroy_descriptor_set_layout)(
                    self.device.handle,
                    self.handle,
                    ptr::null(),
                )
            };
        }
    }
}

impl DescriptorSetLayout {
    /// Creates a new [`DescriptorSetLayout`] from a slice of bindings.
    pub fn new(device: &Device, bindings: &[DescriptorSetLayoutBinding]) -> Result<Self> {
        let raw_bindings: Vec<sys::VkDescriptorSetLayoutBinding> = bindings
            .iter()
            .map(|b| sys::VkDescriptorSetLayoutBinding {
                binding: b.binding,
                descriptorType: b.descriptor_type as i32,
                descriptorCount: b.descriptor_count,
                stageFlags: b.stage_flags.bits(),
                pImmutableSamplers: ptr::null(),
            })
            .collect();

        let binding_count =
            u32::try_from(raw_bindings.len()).map_err(|_| VulkanError::IntegerOverflow {
                context: "DescriptorSetLayout::bindings",
            })?;

        let create_info = sys::VkDescriptorSetLayoutCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            bindingCount: binding_count,
            pBindings: if raw_bindings.is_empty() {
                ptr::null()
            } else {
                raw_bindings.as_ptr()
            },
        };

        let mut handle: sys::VkDescriptorSetLayout = sys::VK_NULL_HANDLE;
        // SAFETY: `raw_bindings` and `create_info` remain live through the call.
        let res = unsafe {
            (device.inner.fns.create_descriptor_set_layout)(
                device.inner.handle,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreateDescriptorSetLayout", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateDescriptorSetLayout",
            });
        }

        Ok(Self {
            device: Arc::clone(&device.inner),
            handle,
        })
    }

    /// Returns the raw `VkDescriptorSetLayout` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}

/// Pool capacity entry for a specific [`DescriptorType`].
#[derive(Debug, Clone, Copy)]
pub struct DescriptorPoolSize {
    /// Descriptor type to reserve capacity for.
    pub descriptor_type: DescriptorType,
    /// Number of descriptors of this type (`>= 1`).
    pub count: u32,
}

pub(crate) struct DescriptorPoolInner {
    pub(crate) device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkDescriptorPool,
}

// SAFETY: `VkDescriptorPool` is destroyed once when the pool and all its sets drop.
unsafe impl Send for DescriptorPoolInner {}
unsafe impl Sync for DescriptorPoolInner {}

impl Drop for DescriptorPoolInner {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: All `DescriptorSet`s hold `Arc<DescriptorPoolInner>`, so none outlive the pool.
            unsafe {
                (self.device.fns.destroy_descriptor_pool)(
                    self.device.handle,
                    self.handle,
                    ptr::null(),
                )
            };
        }
    }
}

/// RAII wrapper for a Vulkan descriptor pool (`VkDescriptorPool`).
pub struct DescriptorPool {
    inner: Arc<DescriptorPoolInner>,
}

impl fmt::Debug for DescriptorPool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DescriptorPool")
            .field("handle", &self.inner.handle)
            .finish()
    }
}

impl DescriptorPool {
    /// Creates a new [`DescriptorPool`] with capacity for up to `max_sets` descriptor sets.
    pub fn new(
        device: &Device,
        max_sets: u32,
        pool_sizes: &[DescriptorPoolSize],
        flags: DescriptorPoolCreateFlags,
    ) -> Result<Self> {
        if max_sets == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "DescriptorPool::max_sets",
                reason: "max_sets must be greater than zero",
            });
        }
        if pool_sizes.is_empty() {
            return Err(VulkanError::InvalidParameter {
                parameter: "DescriptorPool::pool_sizes",
                reason: "pool_sizes must not be empty",
            });
        }
        for ps in pool_sizes {
            if ps.count == 0 {
                return Err(VulkanError::InvalidParameter {
                    parameter: "DescriptorPoolSize::count",
                    reason: "descriptor count must be greater than zero",
                });
            }
        }

        let raw_sizes: Vec<sys::VkDescriptorPoolSize> = pool_sizes
            .iter()
            .map(|ps| sys::VkDescriptorPoolSize {
                typ: ps.descriptor_type as i32,
                descriptorCount: ps.count,
            })
            .collect();

        let size_count =
            u32::try_from(raw_sizes.len()).map_err(|_| VulkanError::IntegerOverflow {
                context: "DescriptorPool::pool_sizes",
            })?;

        let create_info = sys::VkDescriptorPoolCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO,
            pNext: ptr::null(),
            flags: flags.bits(),
            maxSets: max_sets,
            poolSizeCount: size_count,
            pPoolSizes: raw_sizes.as_ptr(),
        };

        let mut handle: sys::VkDescriptorPool = sys::VK_NULL_HANDLE;
        // SAFETY: `raw_sizes` and `create_info` remain live through `vkCreateDescriptorPool`.
        let res = unsafe {
            (device.inner.fns.create_descriptor_pool)(
                device.inner.handle,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreateDescriptorPool", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateDescriptorPool",
            });
        }

        Ok(Self {
            inner: Arc::new(DescriptorPoolInner {
                device: Arc::clone(&device.inner),
                handle,
            }),
        })
    }

    /// Allocates a single [`DescriptorSet`] matching `layout`.
    pub fn allocate(&mut self, layout: &DescriptorSetLayout) -> Result<DescriptorSet> {
        let alloc_info = sys::VkDescriptorSetAllocateInfo {
            sType: sys::VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO,
            pNext: ptr::null(),
            descriptorPool: self.inner.handle,
            descriptorSetCount: 1,
            pSetLayouts: &layout.handle,
        };
        let mut handle: sys::VkDescriptorSet = sys::VK_NULL_HANDLE;
        // SAFETY: `&mut self` enforces Vulkan external synchronization on `VkDescriptorPool`.
        let res = unsafe {
            (self.inner.device.fns.allocate_descriptor_sets)(
                self.inner.device.handle,
                &alloc_info,
                &mut handle,
            )
        };
        VulkanError::check_vk("vkAllocateDescriptorSets", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkAllocateDescriptorSets",
            });
        }
        Ok(DescriptorSet {
            pool: Arc::clone(&self.inner),
            handle,
        })
    }

    /// Resets the pool, reclaiming all previously allocated descriptor sets.
    pub fn reset(&mut self) -> Result<()> {
        // SAFETY: `&mut self` enforces Vulkan external synchronization on `VkDescriptorPool`.
        let res = unsafe {
            (self.inner.device.fns.reset_descriptor_pool)(
                self.inner.device.handle,
                self.inner.handle,
                0,
            )
        };
        VulkanError::check_vk("vkResetDescriptorPool", res)?;
        Ok(())
    }
}

/// Handle to a descriptor set allocated from a [`DescriptorPool`].
///
/// Keeps its parent [`DescriptorPool`] alive via an internal `Arc`.
pub struct DescriptorSet {
    pool: Arc<DescriptorPoolInner>,
    pub(crate) handle: sys::VkDescriptorSet,
}

// SAFETY: `VkDescriptorSet` is safe to read/bind across threads once updated.
unsafe impl Send for DescriptorSet {}
unsafe impl Sync for DescriptorSet {}

impl fmt::Debug for DescriptorSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DescriptorSet")
            .field("handle", &self.handle)
            .finish()
    }
}

impl DescriptorSet {
    /// Updates a buffer descriptor binding with bounds and overflow validation.
    pub fn write_buffer(
        &mut self,
        binding: u32,
        descriptor_type: DescriptorType,
        buffer: &Buffer,
        offset: u64,
        range: u64,
    ) -> Result<()> {
        if range == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "DescriptorSet::write_buffer::range",
                reason: "buffer descriptor range must be greater than zero",
            });
        }
        let end = offset
            .checked_add(range)
            .ok_or(VulkanError::IntegerOverflow {
                context: "DescriptorSet::write_buffer range",
            })?;
        if end > buffer.size() {
            return Err(VulkanError::OutOfBounds {
                context: "DescriptorSet::write_buffer",
                offset,
                length: range,
                capacity: buffer.size(),
            });
        }

        let buf_info = sys::VkDescriptorBufferInfo {
            buffer: buffer.handle,
            offset,
            range,
        };
        let write = sys::VkWriteDescriptorSet {
            sType: sys::VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET,
            pNext: ptr::null(),
            dstSet: self.handle,
            dstBinding: binding,
            dstArrayElement: 0,
            descriptorCount: 1,
            descriptorType: descriptor_type as i32,
            pImageInfo: ptr::null(),
            pBufferInfo: &buf_info,
            pTexelBufferView: ptr::null(),
        };
        // SAFETY: `&mut self` ensures exclusive access during descriptor update.
        unsafe {
            (self.pool.device.fns.update_descriptor_sets)(
                self.pool.device.handle,
                1,
                &write,
                0,
                ptr::null(),
            );
        }
        Ok(())
    }

    /// Updates a combined image + sampler (or sampled/storage image) descriptor binding.
    pub fn write_image(
        &mut self,
        binding: u32,
        descriptor_type: DescriptorType,
        image_view: &ImageView,
        image_layout: ImageLayout,
        sampler: Option<&Sampler>,
    ) {
        let img_info = sys::VkDescriptorImageInfo {
            sampler: sampler.map_or(sys::VK_NULL_HANDLE, |s| s.handle),
            imageView: image_view.handle,
            imageLayout: image_layout as i32,
        };
        let write = sys::VkWriteDescriptorSet {
            sType: sys::VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET,
            pNext: ptr::null(),
            dstSet: self.handle,
            dstBinding: binding,
            dstArrayElement: 0,
            descriptorCount: 1,
            descriptorType: descriptor_type as i32,
            pImageInfo: &img_info,
            pBufferInfo: ptr::null(),
            pTexelBufferView: ptr::null(),
        };
        // SAFETY: `&mut self` ensures exclusive access during descriptor update.
        unsafe {
            (self.pool.device.fns.update_descriptor_sets)(
                self.pool.device.handle,
                1,
                &write,
                0,
                ptr::null(),
            );
        }
    }

    /// Returns the raw `VkDescriptorSet` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}
