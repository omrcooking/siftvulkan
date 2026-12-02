//! Logical Vulkan device (`Device`) and command submission queue (`Queue`).

use std::collections::HashSet;
use std::ffi::{c_char, c_void, CString};
use std::fmt;
use std::ptr;
use std::sync::Arc;

use crate::command::CommandBuffer;
use crate::error::{Result, VulkanError};
use crate::flags::{MemoryPropertyFlags, PipelineStageFlags};
use crate::instance::{InstanceInner, PhysicalDevice};
use crate::loader::DeviceFn;
use crate::sync::{Fence, Semaphore};
use crate::sys;

/// Request to create one or more queues from a specific queue family.
#[derive(Debug, Clone)]
pub struct QueueRequest {
    /// Queue family index on the physical device.
    pub family_index: u32,
    /// Per-queue scheduling priorities in `[0.0, 1.0]`. Length determines queue count.
    pub priorities: Vec<f32>,
}

impl QueueRequest {
    /// Creates a request for a single queue with priority `1.0`.
    pub fn single(family_index: u32) -> Self {
        Self {
            family_index,
            priorities: vec![1.0],
        }
    }
}

/// Configuration descriptor for creating a logical Vulkan [`Device`].
#[derive(Debug, Clone, Default)]
pub struct DeviceDesc {
    /// Queue families and queue counts to create.
    pub queues: Vec<QueueRequest>,
    /// Device extensions to enable (e.g. `"VK_KHR_swapchain"`).
    pub enabled_extensions: Vec<String>,
    /// Enable anisotropic texture filtering (`samplerAnisotropy`).
    pub sampler_anisotropy: bool,
    /// Enable non-solid polygon fill modes (`fillModeNonSolid`).
    pub fill_mode_non_solid: bool,
    /// Enable wide lines (`wideLines`).
    pub wide_lines: bool,
}

impl DeviceDesc {
    /// Creates a [`DeviceDesc`] requesting a single queue from `queue_family_index`.
    pub fn single_queue(queue_family_index: u32) -> Self {
        Self {
            queues: vec![QueueRequest::single(queue_family_index)],
            ..Self::default()
        }
    }

    /// Adds an additional queue family request.
    pub fn with_queue(mut self, request: QueueRequest) -> Self {
        self.queues.push(request);
        self
    }

    /// Enables a device extension (e.g. `"VK_KHR_swapchain"`).
    pub fn with_extension(mut self, extension: impl Into<String>) -> Self {
        let ext = extension.into();
        if !self.enabled_extensions.contains(&ext) {
            self.enabled_extensions.push(ext);
        }
        self
    }

    /// Enables `VK_KHR_swapchain` on the logical device.
    pub fn with_swapchain(self) -> Self {
        self.with_extension("VK_KHR_swapchain")
    }
}

/// Shared inner ownership for `VkDevice`.
///
/// Holds an `Arc<InstanceInner>` so the parent `VkInstance` and Vulkan shared library
/// always outlive the `VkDevice` and all device-owned resources.
pub(crate) struct DeviceInner {
    pub(crate) _instance: Arc<InstanceInner>,
    pub(crate) handle: sys::VkDevice,
    pub(crate) fns: DeviceFn,
    pub(crate) memory_properties: sys::VkPhysicalDeviceMemoryProperties,
    pub(crate) non_coherent_atom_size: u64,
    pub(crate) max_push_constants_size: u32,
    pub(crate) max_sampler_anisotropy: f32,
    pub(crate) max_image_dimension_2d: u32,
    pub(crate) sampler_anisotropy_enabled: bool,
}

// SAFETY: `VkDevice` and its immutable dispatch table are thread-safe per Vulkan spec;
// `vkDeviceWaitIdle` + `vkDestroyDevice` execute once when the last `Arc<DeviceInner>` drops.
unsafe impl Send for DeviceInner {}
unsafe impl Sync for DeviceInner {}

impl Drop for DeviceInner {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: Ensure all GPU work completes before tearing down the logical device.
            let _ = unsafe { (self.fns.device_wait_idle)(self.handle) };
            // SAFETY: All child resources hold `Arc<DeviceInner>`, so none remain alive here.
            unsafe { (self.fns.destroy_device)(self.handle, ptr::null()) };
        }
    }
}

impl DeviceInner {
    /// Finds a memory type index matching `type_bits` and `required_flags`.
    pub(crate) fn find_memory_type(
        &self,
        type_bits: u32,
        required_flags: MemoryPropertyFlags,
    ) -> Result<u32> {
        let count = (self.memory_properties.memoryTypeCount as usize).min(sys::VK_MAX_MEMORY_TYPES);
        for i in 0..count {
            let bit = 1u32.checked_shl(i as u32).unwrap_or(0);
            let flags =
                MemoryPropertyFlags::from_bits_raw(self.memory_properties.memoryTypes[i].propertyFlags);
            if (type_bits & bit) != 0 && flags.contains(required_flags) {
                return Ok(i as u32);
            }
        }
        Err(VulkanError::NoSuitableMemoryType {
            type_bits,
            required_flags: required_flags.bits(),
        })
    }

    /// Returns the memory property flags for a given memory type index.
    pub(crate) fn memory_type_flags(&self, memory_type_index: u32) -> Result<MemoryPropertyFlags> {
        let count = (self.memory_properties.memoryTypeCount as usize).min(sys::VK_MAX_MEMORY_TYPES);
        let idx = memory_type_index as usize;
        if idx >= count {
            return Err(VulkanError::OutOfBounds {
                context: "memory_type_index",
                offset: u64::from(memory_type_index),
                length: 1,
                capacity: count as u64,
            });
        }
        Ok(MemoryPropertyFlags::from_bits_raw(
            self.memory_properties.memoryTypes[idx].propertyFlags,
        ))
    }
}

/// Safe, RAII-managed logical Vulkan device (`VkDevice`).
#[derive(Clone)]
pub struct Device {
    pub(crate) inner: Arc<DeviceInner>,
}

impl fmt::Debug for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Device")
            .field("handle", &self.inner.handle)
            .finish()
    }
}

impl Device {
    /// Creates a new logical [`Device`] from a [`PhysicalDevice`] and [`DeviceDesc`].
    pub fn new(physical_device: &PhysicalDevice, desc: &DeviceDesc) -> Result<Self> {
        if desc.queues.is_empty() {
            return Err(VulkanError::InvalidParameter {
                parameter: "DeviceDesc::queues",
                reason: "at least one queue request is required",
            });
        }

        let qf_list = &physical_device.info().queue_families;
        let mut seen_families = HashSet::with_capacity(desc.queues.len());
        let mut queue_create_infos = Vec::with_capacity(desc.queues.len());

        for req in &desc.queues {
            if !seen_families.insert(req.family_index) {
                return Err(VulkanError::InvalidParameter {
                    parameter: "QueueRequest::family_index",
                    reason: "duplicate queue family index in DeviceDesc::queues",
                });
            }
            let Some(qf) = qf_list.get(req.family_index as usize) else {
                return Err(VulkanError::OutOfBounds {
                    context: "QueueRequest::family_index",
                    offset: u64::from(req.family_index),
                    length: 1,
                    capacity: qf_list.len() as u64,
                });
            };
            if req.priorities.is_empty() {
                return Err(VulkanError::InvalidParameter {
                    parameter: "QueueRequest::priorities",
                    reason: "queue priorities slice must not be empty",
                });
            }
            let queue_count = u32::try_from(req.priorities.len()).map_err(|_| {
                VulkanError::IntegerOverflow {
                    context: "QueueRequest::priorities",
                }
            })?;
            if queue_count > qf.queue_count {
                return Err(VulkanError::OutOfBounds {
                    context: "QueueRequest::queue_count",
                    offset: 0,
                    length: u64::from(queue_count),
                    capacity: u64::from(qf.queue_count),
                });
            }
            for &p in &req.priorities {
                if !p.is_finite() || !(0.0..=1.0).contains(&p) {
                    return Err(VulkanError::InvalidParameter {
                        parameter: "QueueRequest::priorities",
                        reason: "every queue priority must be finite and within [0.0, 1.0]",
                    });
                }
            }

            queue_create_infos.push(sys::VkDeviceQueueCreateInfo {
                sType: sys::VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
                pNext: ptr::null(),
                flags: 0,
                queueFamilyIndex: req.family_index,
                queueCount: queue_count,
                pQueuePriorities: req.priorities.as_ptr(),
            });
        }

        let ext_cstrings: Vec<CString> = desc
            .enabled_extensions
            .iter()
            .map(|s| {
                CString::new(s.as_str()).map_err(|_| VulkanError::InvalidString {
                    context: "DeviceDesc::enabled_extensions",
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let ext_ptrs: Vec<*const c_char> = ext_cstrings.iter().map(|s| s.as_ptr()).collect();

        let queue_create_info_count = u32::try_from(queue_create_infos.len()).map_err(|_| {
            VulkanError::IntegerOverflow {
                context: "DeviceDesc::queues",
            }
        })?;
        let enabled_extension_count = u32::try_from(ext_ptrs.len()).map_err(|_| {
            VulkanError::IntegerOverflow {
                context: "DeviceDesc::enabled_extensions",
            }
        })?;

        let features = sys::VkPhysicalDeviceFeatures {
            samplerAnisotropy: if desc.sampler_anisotropy {
                sys::VK_TRUE
            } else {
                sys::VK_FALSE
            },
            fillModeNonSolid: if desc.fill_mode_non_solid {
                sys::VK_TRUE
            } else {
                sys::VK_FALSE
            },
            wideLines: if desc.wide_lines {
                sys::VK_TRUE
            } else {
                sys::VK_FALSE
            },
            ..sys::VkPhysicalDeviceFeatures::default()
        };

        let create_info = sys::VkDeviceCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            queueCreateInfoCount: queue_create_info_count,
            pQueueCreateInfos: queue_create_infos.as_ptr(),
            enabledLayerCount: 0,
            ppEnabledLayerNames: ptr::null(),
            enabledExtensionCount: enabled_extension_count,
            ppEnabledExtensionNames: if ext_ptrs.is_empty() {
                ptr::null()
            } else {
                ext_ptrs.as_ptr()
            },
            pEnabledFeatures: &features,
        };

        let mut handle: sys::VkDevice = ptr::null_mut();
        // SAFETY: All pointers in `create_info` remain live for the duration of `vkCreateDevice`.
        let res = unsafe {
            (physical_device.instance.fns.create_device)(
                physical_device.handle,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreateDevice", res)?;
        if handle.is_null() {
            return Err(VulkanError::NullHandle {
                context: "vkCreateDevice",
            });
        }

        // SAFETY: `handle` is a valid newly created `VkDevice`.
        let fns = match unsafe {
            DeviceFn::load(physical_device.instance.fns.get_device_proc_addr, handle)
        } {
            Ok(f) => f,
            Err(e) => {
                if let Some(destroy) = unsafe {
                    crate::loader::load_device_fn_opt::<sys::PFN_vkDestroyDevice>(
                        physical_device.instance.fns.get_device_proc_addr,
                        handle,
                        b"vkDestroyDevice\0",
                    )
                } {
                    // SAFETY: `handle` is valid and has no live child objects.
                    unsafe { destroy(handle, ptr::null()) };
                }
                return Err(e);
            }
        };

        let info = physical_device.info();
        Ok(Self {
            inner: Arc::new(DeviceInner {
                _instance: Arc::clone(&physical_device.instance),
                handle,
                fns,
                memory_properties: physical_device.raw_memory_properties,
                non_coherent_atom_size: info.non_coherent_atom_size,
                max_push_constants_size: info.max_push_constants_size,
                max_sampler_anisotropy: info.max_sampler_anisotropy,
                max_image_dimension_2d: info.max_image_dimension_2d,
                sampler_anisotropy_enabled: desc.sampler_anisotropy,
            }),
        })
    }

    /// Retrieves a [`Queue`] handle previously requested in [`DeviceDesc::queues`].
    pub fn get_queue(&self, family_index: u32, queue_index: u32) -> Result<Queue> {
        let mut handle: sys::VkQueue = ptr::null_mut();
        // SAFETY: `self.inner.handle` is valid and `handle` is a valid out-pointer.
        unsafe {
            (self.inner.fns.get_device_queue)(
                self.inner.handle,
                family_index,
                queue_index,
                &mut handle,
            );
        }
        if handle.is_null() {
            return Err(VulkanError::NullHandle {
                context: "vkGetDeviceQueue",
            });
        }
        Ok(Queue {
            device: Arc::clone(&self.inner),
            handle,
            family_index,
            queue_index,
        })
    }

    /// Blocks the calling thread until all queues on this device have finished executing.
    pub fn wait_idle(&self) -> Result<()> {
        // SAFETY: `self.inner.handle` is a valid `VkDevice`.
        let res = unsafe { (self.inner.fns.device_wait_idle)(self.inner.handle) };
        VulkanError::check_vk("vkDeviceWaitIdle", res)?;
        Ok(())
    }

    /// Returns the raw `VkDevice` handle for interoperability.
    #[inline]
    pub fn raw_handle(&self) -> *mut c_void {
        self.inner.handle
    }
}

/// Parameters for submitting command buffers to a [`Queue`].
#[derive(Debug)]
pub struct SubmitInfo<'a> {
    /// Semaphores to wait on before executing the command buffers.
    pub wait_semaphores: &'a [&'a Semaphore],
    /// Pipeline stages corresponding 1-to-1 with `wait_semaphores`.
    pub wait_stages: &'a [PipelineStageFlags],
    /// Command buffers to execute.
    pub command_buffers: &'a [&'a CommandBuffer],
    /// Semaphores to signal once all command buffers complete.
    pub signal_semaphores: &'a [&'a Semaphore],
}

impl<'a> SubmitInfo<'a> {
    /// Creates a minimal [`SubmitInfo`] with only command buffers and no semaphores.
    pub fn command_buffers(command_buffers: &'a [&'a CommandBuffer]) -> Self {
        Self {
            wait_semaphores: &[],
            wait_stages: &[],
            command_buffers,
            signal_semaphores: &[],
        }
    }
}

/// Safe handle to a Vulkan device queue (`VkQueue`).
#[derive(Clone)]
pub struct Queue {
    pub(crate) device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkQueue,
    family_index: u32,
    queue_index: u32,
}

// SAFETY: `VkQueue` is owned by `DeviceInner`; external synchronization on submit/present is
// enforced via `&mut` or user-managed queue ownership.
unsafe impl Send for Queue {}

impl fmt::Debug for Queue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Queue")
            .field("family_index", &self.family_index)
            .field("queue_index", &self.queue_index)
            .finish()
    }
}

impl Queue {
    /// Returns the queue family index of this queue.
    #[inline]
    pub const fn family_index(&self) -> u32 {
        self.family_index
    }

    /// Returns the queue index within its queue family.
    #[inline]
    pub const fn queue_index(&self) -> u32 {
        self.queue_index
    }

    /// Submits a batch of command buffers to this queue, optionally signaling a [`Fence`].
    pub fn submit(&mut self, submit: &SubmitInfo<'_>, fence: Option<&Fence>) -> Result<()> {
        if submit.wait_semaphores.len() != submit.wait_stages.len() {
            return Err(VulkanError::InvalidParameter {
                parameter: "SubmitInfo::wait_stages",
                reason: "wait_semaphores and wait_stages must have identical lengths",
            });
        }

        let wait_sems: Vec<sys::VkSemaphore> =
            submit.wait_semaphores.iter().map(|s| s.handle).collect();
        let wait_stages: Vec<sys::VkFlags> =
            submit.wait_stages.iter().map(|s| s.bits()).collect();
        let cmd_bufs: Vec<sys::VkCommandBuffer> =
            submit.command_buffers.iter().map(|c| c.handle).collect();
        let signal_sems: Vec<sys::VkSemaphore> =
            submit.signal_semaphores.iter().map(|s| s.handle).collect();

        let wait_count = u32::try_from(wait_sems.len()).map_err(|_| VulkanError::IntegerOverflow {
            context: "SubmitInfo::wait_semaphores",
        })?;
        let cmd_count = u32::try_from(cmd_bufs.len()).map_err(|_| VulkanError::IntegerOverflow {
            context: "SubmitInfo::command_buffers",
        })?;
        let signal_count =
            u32::try_from(signal_sems.len()).map_err(|_| VulkanError::IntegerOverflow {
                context: "SubmitInfo::signal_semaphores",
            })?;

        let raw_submit = sys::VkSubmitInfo {
            sType: sys::VK_STRUCTURE_TYPE_SUBMIT_INFO,
            pNext: ptr::null(),
            waitSemaphoreCount: wait_count,
            pWaitSemaphores: if wait_sems.is_empty() {
                ptr::null()
            } else {
                wait_sems.as_ptr()
            },
            pWaitDstStageMask: if wait_stages.is_empty() {
                ptr::null()
            } else {
                wait_stages.as_ptr()
            },
            commandBufferCount: cmd_count,
            pCommandBuffers: if cmd_bufs.is_empty() {
                ptr::null()
            } else {
                cmd_bufs.as_ptr()
            },
            signalSemaphoreCount: signal_count,
            pSignalSemaphores: if signal_sems.is_empty() {
                ptr::null()
            } else {
                signal_sems.as_ptr()
            },
        };

        let fence_handle = fence.map_or(sys::VK_NULL_HANDLE, |f| f.handle);
        // SAFETY: All slices in `raw_submit` live for the duration of `vkQueueSubmit`,
        // and `&mut self` enforces Vulkan's host synchronization requirement on `VkQueue`.
        let res = unsafe { (self.device.fns.queue_submit)(self.handle, 1, &raw_submit, fence_handle) };
        VulkanError::check_vk("vkQueueSubmit", res)?;
        Ok(())
    }

    /// Blocks until all previously submitted commands on this queue have completed.
    pub fn wait_idle(&mut self) -> Result<()> {
        // SAFETY: `&mut self` enforces Vulkan's external synchronization requirement on `VkQueue`.
        let res = unsafe { (self.device.fns.queue_wait_idle)(self.handle) };
        VulkanError::check_vk("vkQueueWaitIdle", res)?;
        Ok(())
    }

    /// Returns the raw `VkQueue` handle for interoperability.
    #[inline]
    pub fn raw_handle(&self) -> *mut c_void {
        self.handle
    }
}
