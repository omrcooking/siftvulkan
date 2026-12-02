//! Safe, RAII-managed GPU images (`VkImage`), image views (`VkImageView`), and samplers (`VkSampler`).

use std::fmt;
use std::ptr;
use std::sync::Arc;

use crate::device::{Device, DeviceInner};
use crate::error::{Result, VulkanError};
use crate::flags::{ImageAspectFlags, ImageUsageFlags, MemoryPropertyFlags, SampleCountFlags};
use crate::memory::{DeviceMemory, MemoryRequirements};
use crate::sys;
use crate::types::{
    CompareOp, Extent3D, Filter, Format, ImageLayout, ImageTiling, ImageType, ImageViewType,
    SamplerAddressMode, SamplerMipmapMode, SharingMode,
};

/// Configuration descriptor for creating a GPU [`Image`].
#[derive(Debug, Clone)]
pub struct ImageDesc {
    /// Image dimensionality (1D, 2D, or 3D).
    pub image_type: ImageType,
    /// Pixel format.
    pub format: Format,
    /// Dimensions in texels (all components must be `>= 1`).
    pub extent: Extent3D,
    /// Number of mipmap levels (`>= 1`).
    pub mip_levels: u32,
    /// Number of array layers (`>= 1`).
    pub array_layers: u32,
    /// Multisampling sample count.
    pub samples: SampleCountFlags,
    /// Memory tiling arrangement.
    pub tiling: ImageTiling,
    /// Image usage flags (must be non-empty).
    pub usage: ImageUsageFlags,
    /// Queue sharing mode.
    pub sharing_mode: SharingMode,
    /// Initial layout (`Undefined` or `Preinitialized`).
    pub initial_layout: ImageLayout,
    /// Required device memory properties.
    pub memory_properties: MemoryPropertyFlags,
}

impl ImageDesc {
    /// Creates a standard 2D optimal-tiled, device-local texture/attachment descriptor.
    pub const fn texture_2d(width: u32, height: u32, format: Format, usage: ImageUsageFlags) -> Self {
        Self {
            image_type: ImageType::Type2D,
            format,
            extent: Extent3D::new(width, height, 1),
            mip_levels: 1,
            array_layers: 1,
            samples: SampleCountFlags::TYPE_1,
            tiling: ImageTiling::Optimal,
            usage,
            sharing_mode: SharingMode::Exclusive,
            initial_layout: ImageLayout::Undefined,
            memory_properties: MemoryPropertyFlags::DEVICE_LOCAL,
        }
    }
}

/// Safe, RAII-managed GPU image (`VkImage`) with dedicated backing [`DeviceMemory`].
pub struct Image {
    device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkImage,
    _memory: Option<DeviceMemory>,
    format: Format,
    extent: Extent3D,
    mip_levels: u32,
    array_layers: u32,
    owned: bool,
}

// SAFETY: `VkImage` and its backing `DeviceMemory` are exclusively owned and freed on `Drop`.
unsafe impl Send for Image {}
unsafe impl Sync for Image {}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Image")
            .field("handle", &self.handle)
            .field("format", &self.format)
            .field("extent", &self.extent)
            .field("mip_levels", &self.mip_levels)
            .field("array_layers", &self.array_layers)
            .finish()
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        if self.owned && self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `vkDestroyImage` runs before `self._memory` drops and frees device memory.
            unsafe {
                (self.device.fns.destroy_image)(self.device.handle, self.handle, ptr::null())
            };
        }
    }
}

impl Image {
    /// Creates a new [`Image`], allocates compatible [`DeviceMemory`], and binds them together.
    pub fn new(device: &Device, desc: &ImageDesc) -> Result<Self> {
        if desc.extent.width == 0 || desc.extent.height == 0 || desc.extent.depth == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "ImageDesc::extent",
                reason: "width, height, and depth must all be greater than zero",
            });
        }
        if desc.mip_levels == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "ImageDesc::mip_levels",
                reason: "mip_levels must be at least 1",
            });
        }
        if desc.array_layers == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "ImageDesc::array_layers",
                reason: "array_layers must be at least 1",
            });
        }
        if desc.usage.is_empty() {
            return Err(VulkanError::InvalidParameter {
                parameter: "ImageDesc::usage",
                reason: "at least one ImageUsageFlags bit must be set",
            });
        }
        if desc.format == Format::Undefined {
            return Err(VulkanError::InvalidParameter {
                parameter: "ImageDesc::format",
                reason: "format must not be Format::Undefined",
            });
        }
        if matches!(desc.image_type, ImageType::Type2D)
            && (desc.extent.width > device.inner.max_image_dimension_2d
                || desc.extent.height > device.inner.max_image_dimension_2d)
        {
            return Err(VulkanError::OutOfBounds {
                context: "ImageDesc::extent (maxImageDimension2D)",
                offset: 0,
                length: u64::from(desc.extent.width.max(desc.extent.height)),
                capacity: u64::from(device.inner.max_image_dimension_2d),
            });
        }

        let create_info = sys::VkImageCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            imageType: desc.image_type as i32,
            format: desc.format.raw(),
            extent: desc.extent,
            mipLevels: desc.mip_levels,
            arrayLayers: desc.array_layers,
            samples: desc.samples.bits(),
            tiling: desc.tiling as i32,
            usage: desc.usage.bits(),
            sharingMode: desc.sharing_mode as i32,
            queueFamilyIndexCount: 0,
            pQueueFamilyIndices: ptr::null(),
            initialLayout: desc.initial_layout as i32,
        };

        let mut handle: sys::VkImage = sys::VK_NULL_HANDLE;
        // SAFETY: `create_info` and `device.inner.handle` are valid.
        let res = unsafe {
            (device.inner.fns.create_image)(
                device.inner.handle,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreateImage", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateImage",
            });
        }

        let mut raw_reqs = sys::VkMemoryRequirements::default();
        // SAFETY: `handle` is a valid `VkImage`.
        unsafe {
            (device.inner.fns.get_image_memory_requirements)(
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
                // SAFETY: Clean up image on memory type selection failure.
                unsafe {
                    (device.inner.fns.destroy_image)(device.inner.handle, handle, ptr::null());
                }
                return Err(e);
            }
        };

        let memory = match DeviceMemory::allocate_inner(Arc::clone(&device.inner), reqs.size, mem_type)
        {
            Ok(m) => m,
            Err(e) => {
                // SAFETY: Clean up image on allocation failure.
                unsafe {
                    (device.inner.fns.destroy_image)(device.inner.handle, handle, ptr::null());
                }
                return Err(e);
            }
        };

        // SAFETY: `memory` satisfies `reqs` and is bound at offset 0.
        let bind_res = unsafe {
            (device.inner.fns.bind_image_memory)(device.inner.handle, handle, memory.handle, 0)
        };
        if let Err(e) = VulkanError::check_vk("vkBindImageMemory", bind_res) {
            // SAFETY: Destroy image before `memory` drops.
            unsafe {
                (device.inner.fns.destroy_image)(device.inner.handle, handle, ptr::null());
            }
            return Err(e);
        }

        Ok(Self {
            device: Arc::clone(&device.inner),
            handle,
            _memory: Some(memory),
            format: desc.format,
            extent: desc.extent,
            mip_levels: desc.mip_levels,
            array_layers: desc.array_layers,
            owned: true,
        })
    }

    /// Creates a non-owning wrapper for a swapchain-owned `VkImage`.
    pub(crate) fn from_swapchain(
        device: Arc<DeviceInner>,
        handle: sys::VkImage,
        format: Format,
        extent: Extent3D,
    ) -> Self {
        Self {
            device,
            handle,
            _memory: None,
            format,
            extent,
            mip_levels: 1,
            array_layers: 1,
            owned: false,
        }
    }

    /// Returns the pixel format of this image.
    #[inline]
    pub const fn format(&self) -> Format {
        self.format
    }

    /// Returns the 3D texel extent of this image.
    #[inline]
    pub const fn extent(&self) -> Extent3D {
        self.extent
    }

    /// Returns the mipmap level count.
    #[inline]
    pub const fn mip_levels(&self) -> u32 {
        self.mip_levels
    }

    /// Returns the array layer count.
    #[inline]
    pub const fn array_layers(&self) -> u32 {
        self.array_layers
    }

    /// Creates an [`ImageView`] referencing this image.
    pub fn create_view(&self, desc: &ImageViewDesc) -> Result<ImageView> {
        ImageView::from_raw_image(Arc::clone(&self.device), self.handle, desc)
    }

    /// Returns the raw `VkImage` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}

/// Configuration descriptor for creating an [`ImageView`].
#[derive(Debug, Clone)]
pub struct ImageViewDesc {
    /// View dimensionality.
    pub view_type: ImageViewType,
    /// View format (must be compatible with the underlying image).
    pub format: Format,
    /// Image aspect mask (e.g. `COLOR`, `DEPTH`).
    pub aspect_mask: ImageAspectFlags,
    /// First mipmap level accessible to the view.
    pub base_mip_level: u32,
    /// Number of mipmap levels accessible to the view (`>= 1`).
    pub level_count: u32,
    /// First array layer accessible to the view.
    pub base_array_layer: u32,
    /// Number of array layers accessible to the view (`>= 1`).
    pub layer_count: u32,
}

impl ImageViewDesc {
    /// Convenience descriptor for a 2D single-mip, single-layer color image view.
    pub const fn color_2d(format: Format) -> Self {
        Self {
            view_type: ImageViewType::Type2D,
            format,
            aspect_mask: ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        }
    }

    /// Convenience descriptor for a 2D depth image view.
    pub const fn depth_2d(format: Format) -> Self {
        Self {
            view_type: ImageViewType::Type2D,
            format,
            aspect_mask: ImageAspectFlags::DEPTH,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        }
    }
}

/// RAII wrapper for a Vulkan image view (`VkImageView`).
pub struct ImageView {
    device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkImageView,
}

// SAFETY: `VkImageView` is immutable after creation and destroyed on `Drop`.
unsafe impl Send for ImageView {}
unsafe impl Sync for ImageView {}

impl fmt::Debug for ImageView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImageView")
            .field("handle", &self.handle)
            .finish()
    }
}

impl Drop for ImageView {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `self.device.handle` is alive and `self.handle` is a valid `VkImageView`.
            unsafe {
                (self.device.fns.destroy_image_view)(self.device.handle, self.handle, ptr::null())
            };
        }
    }
}

impl ImageView {
    pub(crate) fn from_raw_image(
        device: Arc<DeviceInner>,
        image: sys::VkImage,
        desc: &ImageViewDesc,
    ) -> Result<Self> {
        if desc.aspect_mask.is_empty() {
            return Err(VulkanError::InvalidParameter {
                parameter: "ImageViewDesc::aspect_mask",
                reason: "aspect_mask must not be empty",
            });
        }
        if desc.level_count == 0 || desc.layer_count == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "ImageViewDesc::level_count/layer_count",
                reason: "level_count and layer_count must be at least 1",
            });
        }
        let create_info = sys::VkImageViewCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            image,
            viewType: desc.view_type as i32,
            format: desc.format.raw(),
            components: sys::VkComponentMapping {
                r: 0,
                g: 0,
                b: 0,
                a: 0,
            },
            subresourceRange: sys::VkImageSubresourceRange {
                aspectMask: desc.aspect_mask.bits(),
                baseMipLevel: desc.base_mip_level,
                levelCount: desc.level_count,
                baseArrayLayer: desc.base_array_layer,
                layerCount: desc.layer_count,
            },
        };

        let mut handle: sys::VkImageView = sys::VK_NULL_HANDLE;
        // SAFETY: `create_info` and `device.handle` are valid.
        let res = unsafe {
            (device.fns.create_image_view)(device.handle, &create_info, ptr::null(), &mut handle)
        };
        VulkanError::check_vk("vkCreateImageView", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateImageView",
            });
        }
        Ok(Self { device, handle })
    }

    /// Returns the raw `VkImageView` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}

/// Configuration descriptor for creating a texture [`Sampler`].
#[derive(Debug, Clone)]
pub struct SamplerDesc {
    /// Magnification filter.
    pub mag_filter: Filter,
    /// Minification filter.
    pub min_filter: Filter,
    /// Mipmap interpolation mode.
    pub mipmap_mode: SamplerMipmapMode,
    /// Addressing mode along U.
    pub address_mode_u: SamplerAddressMode,
    /// Addressing mode along V.
    pub address_mode_v: SamplerAddressMode,
    /// Addressing mode along W.
    pub address_mode_w: SamplerAddressMode,
    /// Enable anisotropic filtering (requires `DeviceDesc::sampler_anisotropy`).
    pub anisotropy_enable: bool,
    /// Maximum anisotropy factor (clamped/validated against device limits).
    pub max_anisotropy: f32,
    /// Minimum LOD.
    pub min_lod: f32,
    /// Maximum LOD.
    pub max_lod: f32,
    /// Optional depth comparison operator.
    pub compare_op: Option<CompareOp>,
}

impl Default for SamplerDesc {
    fn default() -> Self {
        Self {
            mag_filter: Filter::Linear,
            min_filter: Filter::Linear,
            mipmap_mode: SamplerMipmapMode::Linear,
            address_mode_u: SamplerAddressMode::Repeat,
            address_mode_v: SamplerAddressMode::Repeat,
            address_mode_w: SamplerAddressMode::Repeat,
            anisotropy_enable: false,
            max_anisotropy: 1.0,
            min_lod: 0.0,
            max_lod: 1000.0,
            compare_op: None,
        }
    }
}

/// RAII wrapper for a Vulkan texture sampler (`VkSampler`).
pub struct Sampler {
    device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkSampler,
}

// SAFETY: `VkSampler` is immutable after creation and destroyed in `Drop`.
unsafe impl Send for Sampler {}
unsafe impl Sync for Sampler {}

impl fmt::Debug for Sampler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sampler")
            .field("handle", &self.handle)
            .finish()
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `self.device.handle` is alive and `self.handle` is valid.
            unsafe {
                (self.device.fns.destroy_sampler)(self.device.handle, self.handle, ptr::null())
            };
        }
    }
}

impl Sampler {
    /// Creates a new [`Sampler`] with validated anisotropy and LOD bounds.
    pub fn new(device: &Device, desc: &SamplerDesc) -> Result<Self> {
        if !desc.min_lod.is_finite() || !desc.max_lod.is_finite() || desc.min_lod > desc.max_lod {
            return Err(VulkanError::InvalidParameter {
                parameter: "SamplerDesc::min_lod/max_lod",
                reason: "LOD bounds must be finite with min_lod <= max_lod",
            });
        }
        if desc.anisotropy_enable {
            if !device.inner.sampler_anisotropy_enabled {
                return Err(VulkanError::UnsupportedFeature {
                    feature: "samplerAnisotropy (enable DeviceDesc::sampler_anisotropy)",
                });
            }
            if !desc.max_anisotropy.is_finite()
                || desc.max_anisotropy < 1.0
                || desc.max_anisotropy > device.inner.max_sampler_anisotropy
            {
                return Err(VulkanError::InvalidParameter {
                    parameter: "SamplerDesc::max_anisotropy",
                    reason: "max_anisotropy must be within [1.0, maxSamplerAnisotropy]",
                });
            }
        }

        let create_info = sys::VkSamplerCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            magFilter: desc.mag_filter as i32,
            minFilter: desc.min_filter as i32,
            mipmapMode: desc.mipmap_mode as i32,
            addressModeU: desc.address_mode_u as i32,
            addressModeV: desc.address_mode_v as i32,
            addressModeW: desc.address_mode_w as i32,
            mipLodBias: 0.0,
            anisotropyEnable: if desc.anisotropy_enable {
                sys::VK_TRUE
            } else {
                sys::VK_FALSE
            },
            maxAnisotropy: desc.max_anisotropy,
            compareEnable: if desc.compare_op.is_some() {
                sys::VK_TRUE
            } else {
                sys::VK_FALSE
            },
            compareOp: desc.compare_op.unwrap_or(CompareOp::Always) as i32,
            minLod: desc.min_lod,
            maxLod: desc.max_lod,
            borderColor: 0,
            unnormalizedCoordinates: sys::VK_FALSE,
        };

        let mut handle: sys::VkSampler = sys::VK_NULL_HANDLE;
        // SAFETY: `create_info` and `device.inner.handle` are valid.
        let res = unsafe {
            (device.inner.fns.create_sampler)(
                device.inner.handle,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreateSampler", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateSampler",
            });
        }
        Ok(Self {
            device: Arc::clone(&device.inner),
            handle,
        })
    }

    /// Returns the raw `VkSampler` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}
