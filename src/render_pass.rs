//! Safe, RAII-managed [`RenderPass`] and [`Framebuffer`] abstractions.

use std::fmt;
use std::ptr;
use std::sync::Arc;

use crate::device::{Device, DeviceInner};
use crate::error::{Result, VulkanError};
use crate::flags::{AccessFlags, PipelineStageFlags, SampleCountFlags};
use crate::image::ImageView;
use crate::sys;
use crate::types::{Format, ImageLayout, LoadOp, PipelineBindPoint, StoreOp};

/// Render pass attachment description (`VkAttachmentDescription`).
#[derive(Debug, Clone, Copy)]
pub struct AttachmentDesc {
    /// Attachment pixel format.
    pub format: Format,
    /// Sample count.
    pub samples: SampleCountFlags,
    /// Load operation at render pass start.
    pub load_op: LoadOp,
    /// Store operation at render pass end.
    pub store_op: StoreOp,
    /// Stencil load operation.
    pub stencil_load_op: LoadOp,
    /// Stencil store operation.
    pub stencil_store_op: StoreOp,
    /// Expected layout before the render pass begins.
    pub initial_layout: ImageLayout,
    /// Target layout after the render pass ends.
    pub final_layout: ImageLayout,
}

impl AttachmentDesc {
    /// Standard color attachment that clears on load and stores for presentation.
    pub const fn color_present(format: Format) -> Self {
        Self {
            format,
            samples: SampleCountFlags::TYPE_1,
            load_op: LoadOp::Clear,
            store_op: StoreOp::Store,
            stencil_load_op: LoadOp::DontCare,
            stencil_store_op: StoreOp::DontCare,
            initial_layout: ImageLayout::Undefined,
            final_layout: ImageLayout::PresentSrcKhr,
        }
    }

    /// Standard color attachment that clears on load and stores as a color attachment.
    pub const fn color_offscreen(format: Format) -> Self {
        Self {
            format,
            samples: SampleCountFlags::TYPE_1,
            load_op: LoadOp::Clear,
            store_op: StoreOp::Store,
            stencil_load_op: LoadOp::DontCare,
            stencil_store_op: StoreOp::DontCare,
            initial_layout: ImageLayout::Undefined,
            final_layout: ImageLayout::ColorAttachmentOptimal,
        }
    }
}

/// Reference to an attachment index in [`RenderPassDesc::attachments`].
#[derive(Debug, Clone, Copy)]
pub struct AttachmentRef {
    /// Zero-based index into `RenderPassDesc::attachments`.
    pub attachment: u32,
    /// Image layout during the subpass.
    pub layout: ImageLayout,
}

/// Subpass configuration within a [`RenderPassDesc`].
#[derive(Debug, Clone)]
pub struct SubpassDesc {
    /// Pipeline bind point (typically [`PipelineBindPoint::Graphics`]).
    pub bind_point: PipelineBindPoint,
    /// Color attachment references.
    pub color_attachments: Vec<AttachmentRef>,
    /// Optional depth/stencil attachment reference.
    pub depth_stencil_attachment: Option<AttachmentRef>,
}

/// Synchronization dependency between two subpasses (or `SUBPASS_EXTERNAL`).
#[derive(Debug, Clone, Copy)]
pub struct SubpassDependency {
    /// Source subpass index (`u32::MAX` for `VK_SUBPASS_EXTERNAL`).
    pub src_subpass: u32,
    /// Destination subpass index (`u32::MAX` for `VK_SUBPASS_EXTERNAL`).
    pub dst_subpass: u32,
    /// Source pipeline stages.
    pub src_stage_mask: PipelineStageFlags,
    /// Destination pipeline stages.
    pub dst_stage_mask: PipelineStageFlags,
    /// Source access mask.
    pub src_access_mask: AccessFlags,
    /// Destination access mask.
    pub dst_access_mask: AccessFlags,
}

impl SubpassDependency {
    /// Sentinel value for `VK_SUBPASS_EXTERNAL`.
    pub const EXTERNAL: u32 = sys::VK_SUBPASS_EXTERNAL;
}

/// Configuration descriptor for creating a [`RenderPass`].
#[derive(Debug, Clone)]
pub struct RenderPassDesc {
    /// Attachments referenced by subpasses.
    pub attachments: Vec<AttachmentDesc>,
    /// Subpasses (must be non-empty).
    pub subpasses: Vec<SubpassDesc>,
    /// Optional subpass execution/memory dependencies.
    pub dependencies: Vec<SubpassDependency>,
}

impl RenderPassDesc {
    /// Convenience single-subpass color-only render pass descriptor.
    pub fn single_color(attachment: AttachmentDesc) -> Self {
        Self {
            attachments: vec![attachment],
            subpasses: vec![SubpassDesc {
                bind_point: PipelineBindPoint::Graphics,
                color_attachments: vec![AttachmentRef {
                    attachment: 0,
                    layout: ImageLayout::ColorAttachmentOptimal,
                }],
                depth_stencil_attachment: None,
            }],
            dependencies: vec![SubpassDependency {
                src_subpass: SubpassDependency::EXTERNAL,
                dst_subpass: 0,
                src_stage_mask: PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                dst_stage_mask: PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                src_access_mask: AccessFlags::EMPTY,
                dst_access_mask: AccessFlags::COLOR_ATTACHMENT_WRITE,
            }],
        }
    }
}

/// RAII wrapper for a Vulkan render pass (`VkRenderPass`).
pub struct RenderPass {
    device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkRenderPass,
}

// SAFETY: `VkRenderPass` is immutable after creation and destroyed in `Drop`.
unsafe impl Send for RenderPass {}
unsafe impl Sync for RenderPass {}

impl fmt::Debug for RenderPass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RenderPass")
            .field("handle", &self.handle)
            .finish()
    }
}

impl Drop for RenderPass {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `self.device.handle` is alive and `self.handle` is valid.
            unsafe {
                (self.device.fns.destroy_render_pass)(self.device.handle, self.handle, ptr::null())
            };
        }
    }
}

impl RenderPass {
    /// Creates a new [`RenderPass`] after validating all attachment references.
    pub fn new(device: &Device, desc: &RenderPassDesc) -> Result<Self> {
        if desc.subpasses.is_empty() {
            return Err(VulkanError::InvalidParameter {
                parameter: "RenderPassDesc::subpasses",
                reason: "render pass must contain at least one subpass",
            });
        }

        let att_count = desc.attachments.len() as u64;
        for sp in &desc.subpasses {
            for r in &sp.color_attachments {
                if u64::from(r.attachment) >= att_count {
                    return Err(VulkanError::OutOfBounds {
                        context: "SubpassDesc::color_attachments",
                        offset: u64::from(r.attachment),
                        length: 1,
                        capacity: att_count,
                    });
                }
            }
            if let Some(ds) = sp.depth_stencil_attachment {
                if u64::from(ds.attachment) >= att_count {
                    return Err(VulkanError::OutOfBounds {
                        context: "SubpassDesc::depth_stencil_attachment",
                        offset: u64::from(ds.attachment),
                        length: 1,
                        capacity: att_count,
                    });
                }
            }
        }

        let raw_attachments: Vec<sys::VkAttachmentDescription> = desc
            .attachments
            .iter()
            .map(|a| sys::VkAttachmentDescription {
                flags: 0,
                format: a.format.raw(),
                samples: a.samples.bits(),
                loadOp: a.load_op as i32,
                storeOp: a.store_op as i32,
                stencilLoadOp: a.stencil_load_op as i32,
                stencilStoreOp: a.stencil_store_op as i32,
                initialLayout: a.initial_layout as i32,
                finalLayout: a.final_layout as i32,
            })
            .collect();

        let color_ref_storage: Vec<Vec<sys::VkAttachmentReference>> = desc
            .subpasses
            .iter()
            .map(|sp| {
                sp.color_attachments
                    .iter()
                    .map(|r| sys::VkAttachmentReference {
                        attachment: r.attachment,
                        layout: r.layout as i32,
                    })
                    .collect()
            })
            .collect();

        let depth_ref_storage: Vec<Option<sys::VkAttachmentReference>> = desc
            .subpasses
            .iter()
            .map(|sp| {
                sp.depth_stencil_attachment.map(|r| sys::VkAttachmentReference {
                    attachment: r.attachment,
                    layout: r.layout as i32,
                })
            })
            .collect();

        let mut raw_subpasses = Vec::with_capacity(desc.subpasses.len());
        for (i, sp) in desc.subpasses.iter().enumerate() {
            let color_refs = &color_ref_storage[i];
            let color_count =
                u32::try_from(color_refs.len()).map_err(|_| VulkanError::IntegerOverflow {
                    context: "SubpassDesc::color_attachments",
                })?;
            let depth_ptr = depth_ref_storage[i]
                .as_ref()
                .map_or(ptr::null(), |r| r as *const sys::VkAttachmentReference);
            raw_subpasses.push(sys::VkSubpassDescription {
                flags: 0,
                pipelineBindPoint: sp.bind_point as i32,
                inputAttachmentCount: 0,
                pInputAttachments: ptr::null(),
                colorAttachmentCount: color_count,
                pColorAttachments: if color_refs.is_empty() {
                    ptr::null()
                } else {
                    color_refs.as_ptr()
                },
                pResolveAttachments: ptr::null(),
                pDepthStencilAttachment: depth_ptr,
                preserveAttachmentCount: 0,
                pPreserveAttachments: ptr::null(),
            });
        }

        let raw_deps: Vec<sys::VkSubpassDependency> = desc
            .dependencies
            .iter()
            .map(|d| sys::VkSubpassDependency {
                srcSubpass: d.src_subpass,
                dstSubpass: d.dst_subpass,
                srcStageMask: d.src_stage_mask.bits(),
                dstStageMask: d.dst_stage_mask.bits(),
                srcAccessMask: d.src_access_mask.bits(),
                dstAccessMask: d.dst_access_mask.bits(),
                dependencyFlags: 0,
            })
            .collect();

        let attachment_count =
            u32::try_from(raw_attachments.len()).map_err(|_| VulkanError::IntegerOverflow {
                context: "RenderPassDesc::attachments",
            })?;
        let subpass_count =
            u32::try_from(raw_subpasses.len()).map_err(|_| VulkanError::IntegerOverflow {
                context: "RenderPassDesc::subpasses",
            })?;
        let dep_count =
            u32::try_from(raw_deps.len()).map_err(|_| VulkanError::IntegerOverflow {
                context: "RenderPassDesc::dependencies",
            })?;

        let create_info = sys::VkRenderPassCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            attachmentCount: attachment_count,
            pAttachments: if raw_attachments.is_empty() {
                ptr::null()
            } else {
                raw_attachments.as_ptr()
            },
            subpassCount: subpass_count,
            pSubpasses: raw_subpasses.as_ptr(),
            dependencyCount: dep_count,
            pDependencies: if raw_deps.is_empty() {
                ptr::null()
            } else {
                raw_deps.as_ptr()
            },
        };

        let mut handle: sys::VkRenderPass = sys::VK_NULL_HANDLE;
        // SAFETY: All backing vectors live through `vkCreateRenderPass`.
        let res = unsafe {
            (device.inner.fns.create_render_pass)(
                device.inner.handle,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreateRenderPass", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateRenderPass",
            });
        }

        Ok(Self {
            device: Arc::clone(&device.inner),
            handle,
        })
    }

    /// Returns the raw `VkRenderPass` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}

/// RAII wrapper for a Vulkan framebuffer (`VkFramebuffer`).
pub struct Framebuffer {
    device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkFramebuffer,
    width: u32,
    height: u32,
}

// SAFETY: `VkFramebuffer` is immutable after creation and destroyed in `Drop`.
unsafe impl Send for Framebuffer {}
unsafe impl Sync for Framebuffer {}

impl fmt::Debug for Framebuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Framebuffer")
            .field("handle", &self.handle)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

impl Drop for Framebuffer {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `self.device.handle` is alive and `self.handle` is valid.
            unsafe {
                (self.device.fns.destroy_framebuffer)(self.device.handle, self.handle, ptr::null())
            };
        }
    }
}

impl Framebuffer {
    /// Creates a new [`Framebuffer`] binding `attachments` to `render_pass`.
    pub fn new(
        device: &Device,
        render_pass: &RenderPass,
        attachments: &[&ImageView],
        width: u32,
        height: u32,
        layers: u32,
    ) -> Result<Self> {
        if width == 0 || height == 0 || layers == 0 {
            return Err(VulkanError::InvalidParameter {
                parameter: "Framebuffer::dimensions",
                reason: "width, height, and layers must all be greater than zero",
            });
        }
        let raw_views: Vec<sys::VkImageView> = attachments.iter().map(|v| v.handle).collect();
        let attachment_count =
            u32::try_from(raw_views.len()).map_err(|_| VulkanError::IntegerOverflow {
                context: "Framebuffer::attachments",
            })?;

        let create_info = sys::VkFramebufferCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            renderPass: render_pass.handle,
            attachmentCount: attachment_count,
            pAttachments: if raw_views.is_empty() {
                ptr::null()
            } else {
                raw_views.as_ptr()
            },
            width,
            height,
            layers,
        };

        let mut handle: sys::VkFramebuffer = sys::VK_NULL_HANDLE;
        // SAFETY: `raw_views` and `create_info` remain live through `vkCreateFramebuffer`.
        let res = unsafe {
            (device.inner.fns.create_framebuffer)(
                device.inner.handle,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreateFramebuffer", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateFramebuffer",
            });
        }

        Ok(Self {
            device: Arc::clone(&device.inner),
            handle,
            width,
            height,
        })
    }

    /// Returns the framebuffer width in pixels.
    #[inline]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Returns the framebuffer height in pixels.
    #[inline]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Returns the raw `VkFramebuffer` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}
