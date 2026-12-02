//! Zero-dependency type-safe Vulkan bitflag wrappers.
//!
//! Each bitflag type wraps a `u32` (`VkFlags`) and supports bitwise combinations
//! (`|`, `|=`, `&`, `&=`), `contains`, `is_empty`, `bits`, and `from_bits_raw`.

use std::fmt;
use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign};

macro_rules! define_vk_flags {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $(
                $(#[$const_meta:meta])*
                pub const $const_name:ident = $const_val:expr;
            )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
        #[repr(transparent)]
        pub struct $name(u32);

        impl $name {
            /// Empty bitmask (0).
            pub const EMPTY: Self = Self(0);

            $(
                $(#[$const_meta])*
                pub const $const_name: Self = Self($const_val);
            )*

            /// Constructs flags directly from raw `VkFlags` (`u32`) bits.
            #[inline]
            pub const fn from_bits_raw(bits: u32) -> Self {
                Self(bits)
            }

            /// Returns the underlying raw `VkFlags` (`u32`) bitmask.
            #[inline]
            pub const fn bits(self) -> u32 {
                self.0
            }

            /// Returns `true` if no bits are set.
            #[inline]
            pub const fn is_empty(self) -> bool {
                self.0 == 0
            }

            /// Returns `true` if all bits in `other` are set in `self`.
            #[inline]
            pub const fn contains(self, other: Self) -> bool {
                (self.0 & other.0) == other.0
            }

            /// Returns `true` if any bit in `other` is set in `self`.
            #[inline]
            pub const fn intersects(self, other: Self) -> bool {
                (self.0 & other.0) != 0
            }

            /// Combines two flag masks in a `const` context.
            #[inline]
            pub const fn union(self, other: Self) -> Self {
                Self(self.0 | other.0)
            }
        }

        impl BitOr for $name {
            type Output = Self;
            #[inline]
            fn bitor(self, rhs: Self) -> Self::Output {
                Self(self.0 | rhs.0)
            }
        }

        impl BitOrAssign for $name {
            #[inline]
            fn bitor_assign(&mut self, rhs: Self) {
                self.0 |= rhs.0;
            }
        }

        impl BitAnd for $name {
            type Output = Self;
            #[inline]
            fn bitand(self, rhs: Self) -> Self::Output {
                Self(self.0 & rhs.0)
            }
        }

        impl BitAndAssign for $name {
            #[inline]
            fn bitand_assign(&mut self, rhs: Self) {
                self.0 &= rhs.0;
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}(0x{:08x})", stringify!($name), self.0)
            }
        }
    };
}

define_vk_flags! {
    /// Queue family capability flags (`VkQueueFlags`).
    pub struct QueueFlags {
        /// Supports graphics operations.
        pub const GRAPHICS = 0x0000_0001;
        /// Supports compute operations.
        pub const COMPUTE = 0x0000_0002;
        /// Supports transfer operations.
        pub const TRANSFER = 0x0000_0004;
        /// Supports sparse resource memory management operations.
        pub const SPARSE_BINDING = 0x0000_0008;
        /// Supports protected memory operations (Vulkan 1.1+).
        pub const PROTECTED = 0x0000_0010;
    }
}

define_vk_flags! {
    /// Device memory property flags (`VkMemoryPropertyFlags`).
    pub struct MemoryPropertyFlags {
        /// Memory is local to the GPU device (fastest for GPU access).
        pub const DEVICE_LOCAL = 0x0000_0001;
        /// Memory can be mapped for CPU access via `vkMapMemory`.
        pub const HOST_VISIBLE = 0x0000_0002;
        /// Host cache management (`flush`/`invalidate`) is not needed.
        pub const HOST_COHERENT = 0x0000_0004;
        /// Memory is cached on the host (fast CPU reads).
        pub const HOST_CACHED = 0x0000_0008;
        /// Memory is lazily allocated.
        pub const LAZILY_ALLOCATED = 0x0000_0010;
        /// Protected device memory.
        pub const PROTECTED = 0x0000_0020;
    }
}

define_vk_flags! {
    /// Memory heap flags (`VkMemoryHeapFlags`).
    pub struct MemoryHeapFlags {
        /// Heap corresponds to device-local memory.
        pub const DEVICE_LOCAL = 0x0000_0001;
        /// Heap is replicated across multiple devices in a device group.
        pub const MULTI_INSTANCE = 0x0000_0002;
    }
}

define_vk_flags! {
    /// Buffer usage flags (`VkBufferUsageFlags`).
    pub struct BufferUsageFlags {
        /// Buffer can be used as the source of a transfer command.
        pub const TRANSFER_SRC = 0x0000_0001;
        /// Buffer can be used as the destination of a transfer command.
        pub const TRANSFER_DST = 0x0000_0002;
        /// Buffer can be used to create a uniform texel buffer view.
        pub const UNIFORM_TEXEL_BUFFER = 0x0000_0004;
        /// Buffer can be used to create a storage texel buffer view.
        pub const STORAGE_TEXEL_BUFFER = 0x0000_0008;
        /// Buffer can be used as a uniform buffer (`UBO`).
        pub const UNIFORM_BUFFER = 0x0000_0010;
        /// Buffer can be used as a storage buffer (`SSBO`).
        pub const STORAGE_BUFFER = 0x0000_0020;
        /// Buffer can be bound as an index buffer.
        pub const INDEX_BUFFER = 0x0000_0040;
        /// Buffer can be bound as a vertex buffer.
        pub const VERTEX_BUFFER = 0x0000_0080;
        /// Buffer can be used for indirect draw/dispatch commands.
        pub const INDIRECT_BUFFER = 0x0000_0100;
        /// Buffer can be queried for a shader device address (Vulkan 1.2+).
        pub const SHADER_DEVICE_ADDRESS = 0x0002_0000;
    }
}

define_vk_flags! {
    /// Image usage flags (`VkImageUsageFlags`).
    pub struct ImageUsageFlags {
        /// Image can be used as the source of a transfer command.
        pub const TRANSFER_SRC = 0x0000_0001;
        /// Image can be used as the destination of a transfer command.
        pub const TRANSFER_DST = 0x0000_0002;
        /// Image can be sampled in a shader.
        pub const SAMPLED = 0x0000_0004;
        /// Image can be used as a storage image in a shader.
        pub const STORAGE = 0x0000_0008;
        /// Image can be used as a color attachment in a framebuffer.
        pub const COLOR_ATTACHMENT = 0x0000_0010;
        /// Image can be used as a depth/stencil attachment in a framebuffer.
        pub const DEPTH_STENCIL_ATTACHMENT = 0x0000_0020;
        /// Image is a transient attachment.
        pub const TRANSIENT_ATTACHMENT = 0x0000_0040;
        /// Image can be used as an input attachment in a render pass.
        pub const INPUT_ATTACHMENT = 0x0000_0080;
    }
}

define_vk_flags! {
    /// Image aspect flags (`VkImageAspectFlags`).
    pub struct ImageAspectFlags {
        /// Color aspect.
        pub const COLOR = 0x0000_0001;
        /// Depth aspect.
        pub const DEPTH = 0x0000_0002;
        /// Stencil aspect.
        pub const STENCIL = 0x0000_0004;
        /// Metadata aspect.
        pub const METADATA = 0x0000_0008;
    }
}

define_vk_flags! {
    /// Shader stage flags (`VkShaderStageFlags`).
    pub struct ShaderStageFlags {
        /// Vertex shader stage.
        pub const VERTEX = 0x0000_0001;
        /// Tessellation control shader stage.
        pub const TESSELLATION_CONTROL = 0x0000_0002;
        /// Tessellation evaluation shader stage.
        pub const TESSELLATION_EVALUATION = 0x0000_0004;
        /// Geometry shader stage.
        pub const GEOMETRY = 0x0000_0008;
        /// Fragment shader stage.
        pub const FRAGMENT = 0x0000_0010;
        /// Compute shader stage.
        pub const COMPUTE = 0x0000_0020;
        /// All graphics shader stages.
        pub const ALL_GRAPHICS = 0x0000_001F;
        /// All shader stages.
        pub const ALL = 0x7FFF_FFFF;
    }
}

define_vk_flags! {
    /// Pipeline stage flags (`VkPipelineStageFlags`).
    pub struct PipelineStageFlags {
        /// Top of pipe (first stage).
        pub const TOP_OF_PIPE = 0x0000_0001;
        /// Draw indirect stage.
        pub const DRAW_INDIRECT = 0x0000_0002;
        /// Vertex input stage.
        pub const VERTEX_INPUT = 0x0000_0004;
        /// Vertex shader stage.
        pub const VERTEX_SHADER = 0x0000_0008;
        /// Tessellation control shader stage.
        pub const TESSELLATION_CONTROL_SHADER = 0x0000_0010;
        /// Tessellation evaluation shader stage.
        pub const TESSELLATION_EVALUATION_SHADER = 0x0000_0020;
        /// Geometry shader stage.
        pub const GEOMETRY_SHADER = 0x0000_0040;
        /// Fragment shader stage.
        pub const FRAGMENT_SHADER = 0x0000_0080;
        /// Early fragment tests stage.
        pub const EARLY_FRAGMENT_TESTS = 0x0000_0100;
        /// Late fragment tests stage.
        pub const LATE_FRAGMENT_TESTS = 0x0000_0200;
        /// Color attachment output stage.
        pub const COLOR_ATTACHMENT_OUTPUT = 0x0000_0400;
        /// Compute shader stage.
        pub const COMPUTE_SHADER = 0x0000_0800;
        /// Transfer stage.
        pub const TRANSFER = 0x0000_1000;
        /// Bottom of pipe (last stage).
        pub const BOTTOM_OF_PIPE = 0x0000_2000;
        /// Host read/write stage.
        pub const HOST = 0x0000_4000;
        /// All graphics stages.
        pub const ALL_GRAPHICS = 0x0000_8000;
        /// All commands.
        pub const ALL_COMMANDS = 0x0001_0000;
    }
}

define_vk_flags! {
    /// Memory access flags (`VkAccessFlags`).
    pub struct AccessFlags {
        /// Indirect command read.
        pub const INDIRECT_COMMAND_READ = 0x0000_0001;
        /// Index buffer read.
        pub const INDEX_READ = 0x0000_0002;
        /// Vertex attribute read.
        pub const VERTEX_ATTRIBUTE_READ = 0x0000_0004;
        /// Uniform buffer read.
        pub const UNIFORM_READ = 0x0000_0008;
        /// Input attachment read.
        pub const INPUT_ATTACHMENT_READ = 0x0000_0010;
        /// Shader read.
        pub const SHADER_READ = 0x0000_0020;
        /// Shader write.
        pub const SHADER_WRITE = 0x0000_0040;
        /// Color attachment read.
        pub const COLOR_ATTACHMENT_READ = 0x0000_0080;
        /// Color attachment write.
        pub const COLOR_ATTACHMENT_WRITE = 0x0000_0100;
        /// Depth/stencil attachment read.
        pub const DEPTH_STENCIL_ATTACHMENT_READ = 0x0000_0200;
        /// Depth/stencil attachment write.
        pub const DEPTH_STENCIL_ATTACHMENT_WRITE = 0x0000_0400;
        /// Transfer read.
        pub const TRANSFER_READ = 0x0000_0800;
        /// Transfer write.
        pub const TRANSFER_WRITE = 0x0000_1000;
        /// Host read.
        pub const HOST_READ = 0x0000_2000;
        /// Host write.
        pub const HOST_WRITE = 0x0000_4000;
        /// Generic memory read.
        pub const MEMORY_READ = 0x0000_8000;
        /// Generic memory write.
        pub const MEMORY_WRITE = 0x0001_0000;
    }
}

define_vk_flags! {
    /// Command pool creation flags (`VkCommandPoolCreateFlags`).
    pub struct CommandPoolCreateFlags {
        /// Command buffers allocated from the pool will be short-lived.
        pub const TRANSIENT = 0x0000_0001;
        /// Individual command buffers can be reset via `reset()`.
        pub const RESET_COMMAND_BUFFER = 0x0000_0002;
        /// Command buffers are protected.
        pub const PROTECTED = 0x0000_0004;
    }
}

define_vk_flags! {
    /// Command buffer usage flags (`VkCommandBufferUsageFlags`).
    pub struct CommandBufferUsageFlags {
        /// Command buffer will be submitted once and then reset/re-recorded.
        pub const ONE_TIME_SUBMIT = 0x0000_0001;
        /// Secondary command buffer is entirely inside a render pass.
        pub const RENDER_PASS_CONTINUE = 0x0000_0002;
        /// Command buffer can be resubmitted while still pending execution.
        pub const SIMULTANEOUS_USE = 0x0000_0004;
    }
}

define_vk_flags! {
    /// Color component write mask flags (`VkColorComponentFlags`).
    pub struct ColorComponentFlags {
        /// Red channel.
        pub const R = 0x0000_0001;
        /// Green channel.
        pub const G = 0x0000_0002;
        /// Blue channel.
        pub const B = 0x0000_0004;
        /// Alpha channel.
        pub const A = 0x0000_0008;
        /// All RGBA channels.
        pub const RGBA = 0x0000_000F;
    }
}

define_vk_flags! {
    /// Triangle face culling mode flags (`VkCullModeFlags`).
    pub struct CullModeFlags {
        /// No triangles are discarded.
        pub const NONE = 0x0000_0000;
        /// Front-facing triangles are discarded.
        pub const FRONT = 0x0000_0001;
        /// Back-facing triangles are discarded.
        pub const BACK = 0x0000_0002;
        /// All triangles are discarded.
        pub const FRONT_AND_BACK = 0x0000_0003;
    }
}

define_vk_flags! {
    /// Multisampling sample count flags (`VkSampleCountFlags`).
    pub struct SampleCountFlags {
        /// 1 sample per pixel.
        pub const TYPE_1 = 0x0000_0001;
        /// 2 samples per pixel.
        pub const TYPE_2 = 0x0000_0002;
        /// 4 samples per pixel.
        pub const TYPE_4 = 0x0000_0004;
        /// 8 samples per pixel.
        pub const TYPE_8 = 0x0000_0008;
        /// 16 samples per pixel.
        pub const TYPE_16 = 0x0000_0010;
        /// 32 samples per pixel.
        pub const TYPE_32 = 0x0000_0020;
        /// 64 samples per pixel.
        pub const TYPE_64 = 0x0000_0040;
    }
}

define_vk_flags! {
    /// Descriptor pool creation flags (`VkDescriptorPoolCreateFlags`).
    pub struct DescriptorPoolCreateFlags {
        /// Allows individual descriptor sets to be freed back to the pool.
        pub const FREE_DESCRIPTOR_SET = 0x0000_0001;
        /// Allows descriptor sets to be updated after being bound (Vulkan 1.2+).
        pub const UPDATE_AFTER_BIND = 0x0000_0002;
    }
}

define_vk_flags! {
    /// Debug utils message severity flags (`VkDebugUtilsMessageSeverityFlagsEXT`).
    pub struct DebugSeverityFlags {
        /// Verbose diagnostic output.
        pub const VERBOSE = 0x0000_0001;
        /// Informational messages.
        pub const INFO = 0x0000_0010;
        /// Potential misuse or performance warnings.
        pub const WARNING = 0x0000_0100;
        /// Specification violations or errors.
        pub const ERROR = 0x0000_1000;
    }
}

define_vk_flags! {
    /// Debug utils message type flags (`VkDebugUtilsMessageTypeFlagsEXT`).
    pub struct DebugMessageTypeFlags {
        /// General messages unrelated to spec or performance.
        pub const GENERAL = 0x0000_0001;
        /// Specification violation messages.
        pub const VALIDATION = 0x0000_0002;
        /// Performance-related messages.
        pub const PERFORMANCE = 0x0000_0004;
    }
}

define_vk_flags! {
    /// Surface transform flags (`VkSurfaceTransformFlagsKHR`).
    pub struct SurfaceTransformFlags {
        /// Identity (no rotation/mirror).
        pub const IDENTITY = 0x0000_0001;
        /// 90 degree clockwise rotation.
        pub const ROTATE_90 = 0x0000_0002;
        /// 180 degree rotation.
        pub const ROTATE_180 = 0x0000_0004;
        /// 270 degree clockwise rotation.
        pub const ROTATE_270 = 0x0000_0008;
        /// Inherit transform from windowing system.
        pub const INHERIT = 0x0000_0100;
    }
}

define_vk_flags! {
    /// Composite alpha flags (`VkCompositeAlphaFlagsKHR`).
    pub struct CompositeAlphaFlags {
        /// Alpha channel is ignored (treated as 1.0).
        pub const OPAQUE = 0x0000_0001;
        /// Pre-multiplied alpha.
        pub const PRE_MULTIPLIED = 0x0000_0002;
        /// Post-multiplied alpha.
        pub const POST_MULTIPLIED = 0x0000_0004;
        /// Inherit alpha behavior from windowing system.
        pub const INHERIT = 0x0000_0008;
    }
}
