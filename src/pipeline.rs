//! Pipeline layouts, compute pipelines, and graphics pipelines with full parameter validation.

use std::ffi::CString;
use std::fmt;
use std::ptr;
use std::sync::Arc;

use crate::descriptor::DescriptorSetLayout;
use crate::device::{Device, DeviceInner};
use crate::error::{Result, VulkanError};
use crate::flags::{ColorComponentFlags, CullModeFlags, SampleCountFlags, ShaderStageFlags};
use crate::render_pass::RenderPass;
use crate::shader::ShaderModule;
use crate::sys;
use crate::types::{
    BlendFactor, BlendOp, CompareOp, Format, FrontFace, PolygonMode, PrimitiveTopology, Rect2D,
    VertexInputRate, Viewport,
};

/// Push constant range declaration (`VkPushConstantRange`).
#[derive(Debug, Clone, Copy)]
pub struct PushConstantRange {
    /// Shader stages accessing this range.
    pub stages: ShaderStageFlags,
    /// Byte offset (must be a multiple of 4).
    pub offset: u32,
    /// Byte size (must be non-zero and a multiple of 4).
    pub size: u32,
}

/// RAII wrapper for a Vulkan pipeline layout (`VkPipelineLayout`).
pub struct PipelineLayout {
    device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkPipelineLayout,
}

// SAFETY: `VkPipelineLayout` is immutable after creation and destroyed in `Drop`.
unsafe impl Send for PipelineLayout {}
unsafe impl Sync for PipelineLayout {}

impl fmt::Debug for PipelineLayout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PipelineLayout")
            .field("handle", &self.handle)
            .finish()
    }
}

impl Drop for PipelineLayout {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `self.device.handle` is alive and `self.handle` is valid.
            unsafe {
                (self.device.fns.destroy_pipeline_layout)(
                    self.device.handle,
                    self.handle,
                    ptr::null(),
                )
            };
        }
    }
}

impl PipelineLayout {
    /// Creates a new [`PipelineLayout`] with validated descriptor set layouts and push constants.
    pub fn new(
        device: &Device,
        set_layouts: &[&DescriptorSetLayout],
        push_constants: &[PushConstantRange],
    ) -> Result<Self> {
        let max_pc = device.inner.max_push_constants_size;
        let mut raw_pcs = Vec::with_capacity(push_constants.len());
        for pc in push_constants {
            if pc.size == 0 {
                return Err(VulkanError::InvalidParameter {
                    parameter: "PushConstantRange::size",
                    reason: "push constant size must be greater than zero",
                });
            }
            if pc.offset % 4 != 0 {
                return Err(VulkanError::InvalidAlignment {
                    context: "PushConstantRange::offset",
                    value: u64::from(pc.offset),
                    required: 4,
                });
            }
            if pc.size % 4 != 0 {
                return Err(VulkanError::InvalidAlignment {
                    context: "PushConstantRange::size",
                    value: u64::from(pc.size),
                    required: 4,
                });
            }
            let end = pc
                .offset
                .checked_add(pc.size)
                .ok_or(VulkanError::IntegerOverflow {
                    context: "PushConstantRange::offset + size",
                })?;
            if end > max_pc {
                return Err(VulkanError::OutOfBounds {
                    context: "PushConstantRange (maxPushConstantsSize)",
                    offset: u64::from(pc.offset),
                    length: u64::from(pc.size),
                    capacity: u64::from(max_pc),
                });
            }
            raw_pcs.push(sys::VkPushConstantRange {
                stageFlags: pc.stages.bits(),
                offset: pc.offset,
                size: pc.size,
            });
        }

        let raw_layouts: Vec<sys::VkDescriptorSetLayout> =
            set_layouts.iter().map(|l| l.handle).collect();
        let set_layout_count =
            u32::try_from(raw_layouts.len()).map_err(|_| VulkanError::IntegerOverflow {
                context: "PipelineLayout::set_layouts",
            })?;
        let pc_count = u32::try_from(raw_pcs.len()).map_err(|_| VulkanError::IntegerOverflow {
            context: "PipelineLayout::push_constants",
        })?;

        let create_info = sys::VkPipelineLayoutCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            setLayoutCount: set_layout_count,
            pSetLayouts: if raw_layouts.is_empty() {
                ptr::null()
            } else {
                raw_layouts.as_ptr()
            },
            pushConstantRangeCount: pc_count,
            pPushConstantRanges: if raw_pcs.is_empty() {
                ptr::null()
            } else {
                raw_pcs.as_ptr()
            },
        };

        let mut handle: sys::VkPipelineLayout = sys::VK_NULL_HANDLE;
        // SAFETY: `raw_layouts` and `raw_pcs` remain live through `vkCreatePipelineLayout`.
        let res = unsafe {
            (device.inner.fns.create_pipeline_layout)(
                device.inner.handle,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreatePipelineLayout", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreatePipelineLayout",
            });
        }

        Ok(Self {
            device: Arc::clone(&device.inner),
            handle,
        })
    }

    /// Returns the raw `VkPipelineLayout` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}

/// RAII wrapper for a Vulkan compute pipeline (`VkPipeline`).
pub struct ComputePipeline {
    device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkPipeline,
}

// SAFETY: `VkPipeline` is immutable after creation and destroyed in `Drop`.
unsafe impl Send for ComputePipeline {}
unsafe impl Sync for ComputePipeline {}

impl fmt::Debug for ComputePipeline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComputePipeline")
            .field("handle", &self.handle)
            .finish()
    }
}

impl Drop for ComputePipeline {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `self.device.handle` is alive and `self.handle` is valid.
            unsafe {
                (self.device.fns.destroy_pipeline)(self.device.handle, self.handle, ptr::null())
            };
        }
    }
}

impl ComputePipeline {
    /// Creates a new [`ComputePipeline`] from a shader module, entry point name, and layout.
    pub fn new(
        device: &Device,
        layout: &PipelineLayout,
        shader: &ShaderModule,
        entry_point: &str,
    ) -> Result<Self> {
        let entry = CString::new(entry_point).map_err(|_| VulkanError::InvalidString {
            context: "ComputePipeline::entry_point",
        })?;
        let create_info = sys::VkComputePipelineCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            stage: sys::VkPipelineShaderStageCreateInfo {
                sType: sys::VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,
                pNext: ptr::null(),
                flags: 0,
                stage: ShaderStageFlags::COMPUTE.bits(),
                module: shader.handle,
                pName: entry.as_ptr(),
                pSpecializationInfo: ptr::null(),
            },
            layout: layout.handle,
            basePipelineHandle: sys::VK_NULL_HANDLE,
            basePipelineIndex: -1,
        };

        let mut handle: sys::VkPipeline = sys::VK_NULL_HANDLE;
        // SAFETY: `create_info` and `entry` remain live through `vkCreateComputePipelines`.
        let res = unsafe {
            (device.inner.fns.create_compute_pipelines)(
                device.inner.handle,
                sys::VK_NULL_HANDLE,
                1,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreateComputePipelines", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateComputePipelines",
            });
        }
        Ok(Self {
            device: Arc::clone(&device.inner),
            handle,
        })
    }

    /// Returns the raw `VkPipeline` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}

/// Vertex buffer binding description.
#[derive(Debug, Clone, Copy)]
pub struct VertexInputBinding {
    /// Binding slot index.
    pub binding: u32,
    /// Byte stride between consecutive elements.
    pub stride: u32,
    /// Advance per vertex or per instance.
    pub input_rate: VertexInputRate,
}

/// Vertex attribute description.
#[derive(Debug, Clone, Copy)]
pub struct VertexInputAttribute {
    /// Shader input location (`layout(location = N)`).
    pub location: u32,
    /// Vertex buffer binding slot.
    pub binding: u32,
    /// Attribute format.
    pub format: Format,
    /// Byte offset within each vertex element.
    pub offset: u32,
}

/// Color blend configuration for a single render target attachment.
#[derive(Debug, Clone, Copy)]
pub struct ColorBlendAttachment {
    /// Enable alpha/color blending.
    pub blend_enable: bool,
    /// Source color blend factor.
    pub src_color_factor: BlendFactor,
    /// Destination color blend factor.
    pub dst_color_factor: BlendFactor,
    /// Color blend operator.
    pub color_blend_op: BlendOp,
    /// Source alpha blend factor.
    pub src_alpha_factor: BlendFactor,
    /// Destination alpha blend factor.
    pub dst_alpha_factor: BlendFactor,
    /// Alpha blend operator.
    pub alpha_blend_op: BlendOp,
    /// Color channel write mask.
    pub color_write_mask: ColorComponentFlags,
}

impl Default for ColorBlendAttachment {
    fn default() -> Self {
        Self {
            blend_enable: false,
            src_color_factor: BlendFactor::One,
            dst_color_factor: BlendFactor::Zero,
            color_blend_op: BlendOp::Add,
            src_alpha_factor: BlendFactor::One,
            dst_alpha_factor: BlendFactor::Zero,
            alpha_blend_op: BlendOp::Add,
            color_write_mask: ColorComponentFlags::RGBA,
        }
    }
}

/// Descriptor for creating a [`GraphicsPipeline`].
#[derive(Debug)]
pub struct GraphicsPipelineDesc<'a> {
    /// Vertex shader module.
    pub vertex_shader: &'a ShaderModule,
    /// Vertex shader entry point name (usually `"main"`).
    pub vertex_entry: &'a str,
    /// Optional fragment shader module.
    pub fragment_shader: Option<&'a ShaderModule>,
    /// Fragment shader entry point name (usually `"main"`).
    pub fragment_entry: &'a str,
    /// Vertex input bindings.
    pub vertex_bindings: &'a [VertexInputBinding],
    /// Vertex input attributes.
    pub vertex_attributes: &'a [VertexInputAttribute],
    /// Primitive topology.
    pub topology: PrimitiveTopology,
    /// Polygon rasterization mode.
    pub polygon_mode: PolygonMode,
    /// Face culling mode.
    pub cull_mode: CullModeFlags,
    /// Front-face winding order.
    pub front_face: FrontFace,
    /// Multisample count.
    pub samples: SampleCountFlags,
    /// Enable depth testing.
    pub depth_test: bool,
    /// Enable depth writing.
    pub depth_write: bool,
    /// Depth comparison operator.
    pub depth_compare_op: CompareOp,
    /// Color blend attachment states.
    pub color_blend_attachments: &'a [ColorBlendAttachment],
    /// Pipeline layout.
    pub layout: &'a PipelineLayout,
    /// Compatible render pass.
    pub render_pass: &'a RenderPass,
    /// Target subpass index within `render_pass`.
    pub subpass: u32,
}

/// RAII wrapper for a Vulkan graphics pipeline (`VkPipeline`).
pub struct GraphicsPipeline {
    device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkPipeline,
}

// SAFETY: `VkPipeline` is immutable after creation and destroyed in `Drop`.
unsafe impl Send for GraphicsPipeline {}
unsafe impl Sync for GraphicsPipeline {}

impl fmt::Debug for GraphicsPipeline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GraphicsPipeline")
            .field("handle", &self.handle)
            .finish()
    }
}

impl Drop for GraphicsPipeline {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `self.device.handle` is alive and `self.handle` is valid.
            unsafe {
                (self.device.fns.destroy_pipeline)(self.device.handle, self.handle, ptr::null())
            };
        }
    }
}

impl GraphicsPipeline {
    /// Creates a new [`GraphicsPipeline`] with dynamic viewport and scissor states enabled.
    pub fn new(device: &Device, desc: &GraphicsPipelineDesc<'_>) -> Result<Self> {
        let vs_entry = CString::new(desc.vertex_entry).map_err(|_| VulkanError::InvalidString {
            context: "GraphicsPipelineDesc::vertex_entry",
        })?;
        let fs_entry = CString::new(desc.fragment_entry).map_err(|_| VulkanError::InvalidString {
            context: "GraphicsPipelineDesc::fragment_entry",
        })?;

        let mut stages = Vec::with_capacity(2);
        stages.push(sys::VkPipelineShaderStageCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            stage: ShaderStageFlags::VERTEX.bits(),
            module: desc.vertex_shader.handle,
            pName: vs_entry.as_ptr(),
            pSpecializationInfo: ptr::null(),
        });
        if let Some(fs) = desc.fragment_shader {
            stages.push(sys::VkPipelineShaderStageCreateInfo {
                sType: sys::VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,
                pNext: ptr::null(),
                flags: 0,
                stage: ShaderStageFlags::FRAGMENT.bits(),
                module: fs.handle,
                pName: fs_entry.as_ptr(),
                pSpecializationInfo: ptr::null(),
            });
        }

        let raw_bindings: Vec<sys::VkVertexInputBindingDescription> = desc
            .vertex_bindings
            .iter()
            .map(|b| sys::VkVertexInputBindingDescription {
                binding: b.binding,
                stride: b.stride,
                inputRate: b.input_rate as i32,
            })
            .collect();
        let raw_attrs: Vec<sys::VkVertexInputAttributeDescription> = desc
            .vertex_attributes
            .iter()
            .map(|a| sys::VkVertexInputAttributeDescription {
                location: a.location,
                binding: a.binding,
                format: a.format.raw(),
                offset: a.offset,
            })
            .collect();

        let vertex_input = sys::VkPipelineVertexInputStateCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            vertexBindingDescriptionCount: u32::try_from(raw_bindings.len()).map_err(|_| {
                VulkanError::IntegerOverflow {
                    context: "vertex_bindings",
                }
            })?,
            pVertexBindingDescriptions: if raw_bindings.is_empty() {
                ptr::null()
            } else {
                raw_bindings.as_ptr()
            },
            vertexAttributeDescriptionCount: u32::try_from(raw_attrs.len()).map_err(|_| {
                VulkanError::IntegerOverflow {
                    context: "vertex_attributes",
                }
            })?,
            pVertexAttributeDescriptions: if raw_attrs.is_empty() {
                ptr::null()
            } else {
                raw_attrs.as_ptr()
            },
        };

        let input_assembly = sys::VkPipelineInputAssemblyStateCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            topology: desc.topology as i32,
            primitiveRestartEnable: sys::VK_FALSE,
        };

        let default_vp = Viewport::new(1.0, 1.0);
        let default_scissor = Rect2D::from_extent(1, 1);
        let viewport_state = sys::VkPipelineViewportStateCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            viewportCount: 1,
            pViewports: &default_vp,
            scissorCount: 1,
            pScissors: &default_scissor,
        };

        let rasterization = sys::VkPipelineRasterizationStateCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            depthClampEnable: sys::VK_FALSE,
            rasterizerDiscardEnable: sys::VK_FALSE,
            polygonMode: desc.polygon_mode as i32,
            cullMode: desc.cull_mode.bits(),
            frontFace: desc.front_face as i32,
            depthBiasEnable: sys::VK_FALSE,
            depthBiasConstantFactor: 0.0,
            depthBiasClamp: 0.0,
            depthBiasSlopeFactor: 0.0,
            lineWidth: 1.0,
        };

        let multisample = sys::VkPipelineMultisampleStateCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            rasterizationSamples: desc.samples.bits(),
            sampleShadingEnable: sys::VK_FALSE,
            minSampleShading: 1.0,
            pSampleMask: ptr::null(),
            alphaToCoverageEnable: sys::VK_FALSE,
            alphaToOneEnable: sys::VK_FALSE,
        };

        let depth_stencil = sys::VkPipelineDepthStencilStateCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            depthTestEnable: if desc.depth_test {
                sys::VK_TRUE
            } else {
                sys::VK_FALSE
            },
            depthWriteEnable: if desc.depth_write {
                sys::VK_TRUE
            } else {
                sys::VK_FALSE
            },
            depthCompareOp: desc.depth_compare_op as i32,
            depthBoundsTestEnable: sys::VK_FALSE,
            stencilTestEnable: sys::VK_FALSE,
            front: sys::VkStencilOpState::default(),
            back: sys::VkStencilOpState::default(),
            minDepthBounds: 0.0,
            maxDepthBounds: 1.0,
        };

        let raw_blends: Vec<sys::VkPipelineColorBlendAttachmentState> = desc
            .color_blend_attachments
            .iter()
            .map(|b| sys::VkPipelineColorBlendAttachmentState {
                blendEnable: if b.blend_enable {
                    sys::VK_TRUE
                } else {
                    sys::VK_FALSE
                },
                srcColorBlendFactor: b.src_color_factor as i32,
                dstColorBlendFactor: b.dst_color_factor as i32,
                colorBlendOp: b.color_blend_op as i32,
                srcAlphaBlendFactor: b.src_alpha_factor as i32,
                dstAlphaBlendFactor: b.dst_alpha_factor as i32,
                alphaBlendOp: b.alpha_blend_op as i32,
                colorWriteMask: b.color_write_mask.bits(),
            })
            .collect();

        let color_blend = sys::VkPipelineColorBlendStateCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            logicOpEnable: sys::VK_FALSE,
            logicOp: 0,
            attachmentCount: u32::try_from(raw_blends.len()).map_err(|_| {
                VulkanError::IntegerOverflow {
                    context: "color_blend_attachments",
                }
            })?,
            pAttachments: if raw_blends.is_empty() {
                ptr::null()
            } else {
                raw_blends.as_ptr()
            },
            blendConstants: [0.0; 4],
        };

        // Enable VK_DYNAMIC_STATE_VIEWPORT (0) and VK_DYNAMIC_STATE_SCISSOR (1) by default.
        let dyn_states = [0i32, 1i32];
        let dynamic_state = sys::VkPipelineDynamicStateCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            dynamicStateCount: dyn_states.len() as u32,
            pDynamicStates: dyn_states.as_ptr(),
        };

        let create_info = sys::VkGraphicsPipelineCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            stageCount: stages.len() as u32,
            pStages: stages.as_ptr(),
            pVertexInputState: &vertex_input,
            pInputAssemblyState: &input_assembly,
            pTessellationState: ptr::null(),
            pViewportState: &viewport_state,
            pRasterizationState: &rasterization,
            pMultisampleState: &multisample,
            pDepthStencilState: &depth_stencil,
            pColorBlendState: &color_blend,
            pDynamicState: &dynamic_state,
            layout: desc.layout.handle,
            renderPass: desc.render_pass.handle,
            subpass: desc.subpass,
            basePipelineHandle: sys::VK_NULL_HANDLE,
            basePipelineIndex: -1,
        };

        let mut handle: sys::VkPipeline = sys::VK_NULL_HANDLE;
        // SAFETY: All referenced state structs and CStrings live through `vkCreateGraphicsPipelines`.
        let res = unsafe {
            (device.inner.fns.create_graphics_pipelines)(
                device.inner.handle,
                sys::VK_NULL_HANDLE,
                1,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreateGraphicsPipelines", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateGraphicsPipelines",
            });
        }

        Ok(Self {
            device: Arc::clone(&device.inner),
            handle,
        })
    }

    /// Returns the raw `VkPipeline` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}
