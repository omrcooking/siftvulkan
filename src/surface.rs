//! Window surface (`VK_KHR_surface`, `VK_KHR_win32_surface`) and swapchain (`VK_KHR_swapchain`).

use std::ffi::c_void;
use std::fmt;
use std::ptr;
use std::sync::Arc;

use crate::device::{Device, DeviceInner, Queue};
use crate::error::{Result, VkResultCode, VulkanError};
use crate::flags::{CompositeAlphaFlags, ImageUsageFlags, SurfaceTransformFlags};
use crate::image::Image;
use crate::instance::{Instance, InstanceInner, PhysicalDevice};
use crate::sync::{Fence, Semaphore};
use crate::sys;
use crate::types::{ColorSpace, Extent2D, Extent3D, Format, PresentMode, SharingMode};

/// Capabilities reported for a [`Surface`] on a specific [`PhysicalDevice`].
#[derive(Debug, Clone, Copy)]
pub struct SurfaceCapabilities {
    /// Minimum supported swapchain image count.
    pub min_image_count: u32,
    /// Maximum supported swapchain image count (`0` means no upper limit).
    pub max_image_count: u32,
    /// Current surface extent (`u32::MAX` indicates window-manager-determined extent).
    pub current_extent: Extent2D,
    /// Minimum allowed swapchain extent.
    pub min_image_extent: Extent2D,
    /// Maximum allowed swapchain extent.
    pub max_image_extent: Extent2D,
    /// Current surface transform.
    pub current_transform: SurfaceTransformFlags,
    /// Supported composite alpha modes.
    pub supported_composite_alpha: CompositeAlphaFlags,
    /// Supported swapchain image usage flags.
    pub supported_usage_flags: ImageUsageFlags,
}

/// Supported pixel format and color space pair for a [`Surface`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceFormat {
    /// Pixel format.
    pub format: Format,
    /// Color space.
    pub color_space: ColorSpace,
}

/// RAII wrapper for a Vulkan window surface (`VkSurfaceKHR`).
pub struct Surface {
    instance: Arc<InstanceInner>,
    pub(crate) handle: sys::VkSurfaceKHR,
    destroy_fn: sys::PFN_vkDestroySurfaceKHR,
}

// SAFETY: `VkSurfaceKHR` is destroyed once when `Surface` drops.
unsafe impl Send for Surface {}
unsafe impl Sync for Surface {}

impl fmt::Debug for Surface {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Surface")
            .field("handle", &self.handle)
            .finish()
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `self.instance.handle` is alive and `self.handle` is valid.
            unsafe { (self.destroy_fn)(self.instance.handle, self.handle, ptr::null()) };
        }
    }
}

impl Surface {
    /// Creates a Win32 [`Surface`] from raw `HINSTANCE` and `HWND` handles.
    ///
    /// Requires `VK_KHR_surface` and `VK_KHR_win32_surface` instance extensions.
    ///
    /// # Safety
    /// `hinstance` and `hwnd` must be valid, live Win32 handles that outlive the returned [`Surface`].
    #[cfg(windows)]
    pub unsafe fn from_win32(
        instance: &Instance,
        hinstance: *const c_void,
        hwnd: *const c_void,
    ) -> Result<Self> {
        if hinstance.is_null() {
            return Err(VulkanError::NullHandle {
                context: "Surface::from_win32::hinstance",
            });
        }
        if hwnd.is_null() {
            return Err(VulkanError::NullHandle {
                context: "Surface::from_win32::hwnd",
            });
        }
        let create_fn =
            instance
                .inner
                .fns
                .create_win32_surface_khr
                .ok_or(VulkanError::UnsupportedFeature {
                    feature: "VK_KHR_win32_surface",
                })?;
        let destroy_fn =
            instance
                .inner
                .fns
                .destroy_surface_khr
                .ok_or(VulkanError::UnsupportedFeature {
                    feature: "VK_KHR_surface",
                })?;

        let create_info = sys::VkWin32SurfaceCreateInfoKHR {
            sType: sys::VK_STRUCTURE_TYPE_WIN32_SURFACE_CREATE_INFO_KHR,
            pNext: ptr::null(),
            flags: 0,
            hinstance,
            hwnd,
        };
        let mut handle: sys::VkSurfaceKHR = sys::VK_NULL_HANDLE;
        // SAFETY: Caller guarantees `hinstance` and `hwnd` are valid live Win32 handles.
        let res = unsafe { create_fn(instance.inner.handle, &create_info, ptr::null(), &mut handle) };
        VulkanError::check_vk("vkCreateWin32SurfaceKHR", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateWin32SurfaceKHR",
            });
        }
        Ok(Self {
            instance: Arc::clone(&instance.inner),
            handle,
            destroy_fn,
        })
    }

    /// Checks whether `queue_family_index` on `physical_device` supports presenting to this surface.
    pub fn is_queue_family_supported(
        &self,
        physical_device: &PhysicalDevice,
        queue_family_index: u32,
    ) -> Result<bool> {
        let f = self
            .instance
            .fns
            .get_physical_device_surface_support_khr
            .ok_or(VulkanError::UnsupportedFeature {
                feature: "VK_KHR_surface",
            })?;
        let mut supported: sys::VkBool32 = sys::VK_FALSE;
        // SAFETY: `physical_device.handle` and `self.handle` are valid.
        let res = unsafe { f(physical_device.handle, queue_family_index, self.handle, &mut supported) };
        VulkanError::check_vk("vkGetPhysicalDeviceSurfaceSupportKHR", res)?;
        Ok(supported == sys::VK_TRUE)
    }

    /// Queries the surface capabilities on `physical_device`.
    pub fn capabilities(&self, physical_device: &PhysicalDevice) -> Result<SurfaceCapabilities> {
        let f = self
            .instance
            .fns
            .get_physical_device_surface_capabilities_khr
            .ok_or(VulkanError::UnsupportedFeature {
                feature: "VK_KHR_surface",
            })?;
        let mut raw = sys::VkSurfaceCapabilitiesKHR::default();
        // SAFETY: `physical_device.handle` and `self.handle` are valid.
        let res = unsafe { f(physical_device.handle, self.handle, &mut raw) };
        VulkanError::check_vk("vkGetPhysicalDeviceSurfaceCapabilitiesKHR", res)?;
        Ok(SurfaceCapabilities {
            min_image_count: raw.minImageCount,
            max_image_count: raw.maxImageCount,
            current_extent: raw.currentExtent,
            min_image_extent: raw.minImageExtent,
            max_image_extent: raw.maxImageExtent,
            current_transform: SurfaceTransformFlags::from_bits_raw(raw.currentTransform),
            supported_composite_alpha: CompositeAlphaFlags::from_bits_raw(
                raw.supportedCompositeAlpha,
            ),
            supported_usage_flags: ImageUsageFlags::from_bits_raw(raw.supportedUsageFlags),
        })
    }

    /// Queries the supported surface formats on `physical_device`.
    pub fn formats(&self, physical_device: &PhysicalDevice) -> Result<Vec<SurfaceFormat>> {
        let f = self
            .instance
            .fns
            .get_physical_device_surface_formats_khr
            .ok_or(VulkanError::UnsupportedFeature {
                feature: "VK_KHR_surface",
            })?;
        let mut count = 0u32;
        // SAFETY: Querying count with null output array.
        let res = unsafe { f(physical_device.handle, self.handle, &mut count, ptr::null_mut()) };
        VulkanError::check_vk("vkGetPhysicalDeviceSurfaceFormatsKHR", res)?;
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut raw = vec![sys::VkSurfaceFormatKHR::default(); count as usize];
        // SAFETY: `raw` has capacity for `count` entries.
        let res = unsafe { f(physical_device.handle, self.handle, &mut count, raw.as_mut_ptr()) };
        VulkanError::check_vk("vkGetPhysicalDeviceSurfaceFormatsKHR", res)?;
        raw.truncate(count as usize);

        Ok(raw
            .into_iter()
            .filter_map(|sf| {
                Some(SurfaceFormat {
                    format: Format::from_raw(sf.format)?,
                    color_space: ColorSpace::from_raw(sf.colorSpace)?,
                })
            })
            .collect())
    }

    /// Queries the supported presentation modes on `physical_device`.
    pub fn present_modes(&self, physical_device: &PhysicalDevice) -> Result<Vec<PresentMode>> {
        let f = self
            .instance
            .fns
            .get_physical_device_surface_present_modes_khr
            .ok_or(VulkanError::UnsupportedFeature {
                feature: "VK_KHR_surface",
            })?;
        let mut count = 0u32;
        // SAFETY: Querying count with null output array.
        let res = unsafe { f(physical_device.handle, self.handle, &mut count, ptr::null_mut()) };
        VulkanError::check_vk("vkGetPhysicalDeviceSurfacePresentModesKHR", res)?;
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut raw = vec![0i32; count as usize];
        // SAFETY: `raw` has capacity for `count` entries.
        let res = unsafe { f(physical_device.handle, self.handle, &mut count, raw.as_mut_ptr()) };
        VulkanError::check_vk("vkGetPhysicalDeviceSurfacePresentModesKHR", res)?;
        raw.truncate(count as usize);

        Ok(raw.into_iter().filter_map(PresentMode::from_raw).collect())
    }

    /// Returns the raw `VkSurfaceKHR` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}

/// Configuration descriptor for creating a [`Swapchain`].
#[derive(Debug, Clone)]
pub struct SwapchainDesc {
    /// Minimum number of swapchain images (e.g. `2` or `3`).
    pub min_image_count: u32,
    /// Swapchain image pixel format.
    pub format: Format,
    /// Swapchain color space.
    pub color_space: ColorSpace,
    /// Swapchain extent in pixels (width & height must be non-zero).
    pub extent: Extent2D,
    /// Usage flags for swapchain images (typically `COLOR_ATTACHMENT`).
    pub image_usage: ImageUsageFlags,
    /// Pre-transform applied to presented images.
    pub pre_transform: SurfaceTransformFlags,
    /// Composite alpha mode.
    pub composite_alpha: CompositeAlphaFlags,
    /// Presentation mode (`Fifo`, `Mailbox`, `Immediate`).
    pub present_mode: PresentMode,
    /// Allow Vulkan to discard obscured pixels.
    pub clipped: bool,
}

/// Result of acquiring the next presentable image from a [`Swapchain`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcquiredImage {
    /// Index into `Swapchain::images()`.
    pub image_index: u32,
    /// `true` if the swapchain is suboptimal (`VK_SUBOPTIMAL_KHR`) and should be recreated soon.
    pub suboptimal: bool,
}

/// RAII wrapper for a Vulkan swapchain (`VkSwapchainKHR`) and its non-owning [`Image`]s.
pub struct Swapchain {
    device: Arc<DeviceInner>,
    handle: sys::VkSwapchainKHR,
    destroy_fn: sys::PFN_vkDestroySwapchainKHR,
    images: Vec<Image>,
    format: Format,
    extent: Extent2D,
}

// SAFETY: `VkSwapchainKHR` is destroyed once when `Swapchain` drops.
unsafe impl Send for Swapchain {}

impl fmt::Debug for Swapchain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Swapchain")
            .field("handle", &self.handle)
            .field("image_count", &self.images.len())
            .field("format", &self.format)
            .field("extent", &self.extent)
            .finish()
    }
}

impl Drop for Swapchain {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `self.device.handle` is alive and `self.handle` is valid.
            unsafe { (self.destroy_fn)(self.device.handle, self.handle, ptr::null()) };
        }
    }
}

impl Swapchain {
    /// Creates a new [`Swapchain`] bound to `surface`.
    ///
    /// Requires the `VK_KHR_swapchain` device extension.
    pub fn new(device: &Device, surface: &Surface, desc: &SwapchainDesc) -> Result<Self> {
        if desc.extent.width == 0 || desc.extent.height == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "SwapchainDesc::extent",
                reason: "swapchain width and height must be greater than zero",
            });
        }
        if desc.min_image_count == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "SwapchainDesc::min_image_count",
                reason: "min_image_count must be greater than zero",
            });
        }

        let create_fn =
            device
                .inner
                .fns
                .create_swapchain_khr
                .ok_or(VulkanError::UnsupportedFeature {
                    feature: "VK_KHR_swapchain",
                })?;
        let destroy_fn =
            device
                .inner
                .fns
                .destroy_swapchain_khr
                .ok_or(VulkanError::UnsupportedFeature {
                    feature: "VK_KHR_swapchain",
                })?;
        let get_images_fn =
            device
                .inner
                .fns
                .get_swapchain_images_khr
                .ok_or(VulkanError::UnsupportedFeature {
                    feature: "VK_KHR_swapchain",
                })?;

        let create_info = sys::VkSwapchainCreateInfoKHR {
            sType: sys::VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR,
            pNext: ptr::null(),
            flags: 0,
            surface: surface.handle,
            minImageCount: desc.min_image_count,
            imageFormat: desc.format.raw(),
            imageColorSpace: desc.color_space as i32,
            imageExtent: desc.extent,
            imageArrayLayers: 1,
            imageUsage: desc.image_usage.bits(),
            imageSharingMode: SharingMode::Exclusive as i32,
            queueFamilyIndexCount: 0,
            pQueueFamilyIndices: ptr::null(),
            preTransform: desc.pre_transform.bits(),
            compositeAlpha: desc.composite_alpha.bits(),
            presentMode: desc.present_mode as i32,
            clipped: if desc.clipped {
                sys::VK_TRUE
            } else {
                sys::VK_FALSE
            },
            oldSwapchain: sys::VK_NULL_HANDLE,
        };

        let mut handle: sys::VkSwapchainKHR = sys::VK_NULL_HANDLE;
        // SAFETY: `create_info` and `device.inner.handle` are valid.
        let res = unsafe { create_fn(device.inner.handle, &create_info, ptr::null(), &mut handle) };
        VulkanError::check_vk("vkCreateSwapchainKHR", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateSwapchainKHR",
            });
        }

        let mut img_count = 0u32;
        // SAFETY: Querying swapchain image count.
        let res = unsafe { get_images_fn(device.inner.handle, handle, &mut img_count, ptr::null_mut()) };
        if let Err(e) = VulkanError::check_vk("vkGetSwapchainImagesKHR", res) {
            // SAFETY: Clean up swapchain on failure.
            unsafe { destroy_fn(device.inner.handle, handle, ptr::null()) };
            return Err(e);
        }
        let mut raw_imgs = vec![sys::VK_NULL_HANDLE; img_count as usize];
        if img_count > 0 {
            // SAFETY: `raw_imgs` has capacity for `img_count` handles.
            let res = unsafe {
                get_images_fn(
                    device.inner.handle,
                    handle,
                    &mut img_count,
                    raw_imgs.as_mut_ptr(),
                )
            };
            if let Err(e) = VulkanError::check_vk("vkGetSwapchainImagesKHR", res) {
                // SAFETY: Clean up swapchain on failure.
                unsafe { destroy_fn(device.inner.handle, handle, ptr::null()) };
                return Err(e);
            }
            raw_imgs.truncate(img_count as usize);
        }

        let extent3d = Extent3D::new(desc.extent.width, desc.extent.height, 1);
        let images = raw_imgs
            .into_iter()
            .map(|h| Image::from_swapchain(Arc::clone(&device.inner), h, desc.format, extent3d))
            .collect();

        Ok(Self {
            device: Arc::clone(&device.inner),
            handle,
            destroy_fn,
            images,
            format: desc.format,
            extent: desc.extent,
        })
    }

    /// Returns the slice of swapchain images.
    #[inline]
    pub fn images(&self) -> &[Image] {
        &self.images
    }

    /// Returns the swapchain pixel format.
    #[inline]
    pub const fn format(&self) -> Format {
        self.format
    }

    /// Returns the swapchain 2D extent.
    #[inline]
    pub const fn extent(&self) -> Extent2D {
        self.extent
    }

    /// Acquires the next presentable image index, signaling `semaphore` and/or `fence`.
    pub fn acquire_next_image(
        &self,
        timeout_ns: u64,
        semaphore: Option<&Semaphore>,
        fence: Option<&Fence>,
    ) -> Result<AcquiredImage> {
        let f = self
            .device
            .fns
            .acquire_next_image_khr
            .ok_or(VulkanError::UnsupportedFeature {
                feature: "VK_KHR_swapchain",
            })?;
        let mut index = 0u32;
        // SAFETY: `self.handle`, semaphore, and fence handles are valid.
        let res = unsafe {
            f(
                self.device.handle,
                self.handle,
                timeout_ns,
                semaphore.map_or(sys::VK_NULL_HANDLE, |s| s.handle),
                fence.map_or(sys::VK_NULL_HANDLE, |fc| fc.handle),
                &mut index,
            )
        };
        let code = VulkanError::check_vk("vkAcquireNextImageKHR", res)?;
        Ok(AcquiredImage {
            image_index: index,
            suboptimal: code == VkResultCode::SUBOPTIMAL_KHR,
        })
    }

    /// Presents `image_index` on `queue` after waiting on `wait_semaphores`.
    ///
    /// Returns `Ok(true)` if the swapchain is suboptimal (`VK_SUBOPTIMAL_KHR`).
    pub fn present(
        &self,
        queue: &mut Queue,
        image_index: u32,
        wait_semaphores: &[&Semaphore],
    ) -> Result<bool> {
        if (image_index as usize) >= self.images.len() {
            return Err(VulkanError::OutOfBounds {
                context: "Swapchain::present::image_index",
                offset: u64::from(image_index),
                length: 1,
                capacity: self.images.len() as u64,
            });
        }
        let f = self
            .device
            .fns
            .queue_present_khr
            .ok_or(VulkanError::UnsupportedFeature {
                feature: "VK_KHR_swapchain",
            })?;

        let raw_waits: Vec<sys::VkSemaphore> = wait_semaphores.iter().map(|s| s.handle).collect();
        let wait_count =
            u32::try_from(raw_waits.len()).map_err(|_| VulkanError::IntegerOverflow {
                context: "Swapchain::present::wait_semaphores",
            })?;

        let present_info = sys::VkPresentInfoKHR {
            sType: sys::VK_STRUCTURE_TYPE_PRESENT_INFO_KHR,
            pNext: ptr::null(),
            waitSemaphoreCount: wait_count,
            pWaitSemaphores: if raw_waits.is_empty() {
                ptr::null()
            } else {
                raw_waits.as_ptr()
            },
            swapchainCount: 1,
            pSwapchains: &self.handle,
            pImageIndices: &image_index,
            pResults: ptr::null_mut(),
        };

        // SAFETY: `&mut queue` enforces external synchronization on `VkQueue`.
        let res = unsafe { f(queue.handle, &present_info) };
        let code = VulkanError::check_vk("vkQueuePresentKHR", res)?;
        Ok(code == VkResultCode::SUBOPTIMAL_KHR)
    }

    /// Returns the raw `VkSwapchainKHR` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}
