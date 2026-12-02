//! Core value types, enums, and geometric structs for `siftvulkan`.

use std::fmt;

/// Packed Vulkan API version (`VK_MAKE_API_VERSION`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct ApiVersion(u32);

impl ApiVersion {
    /// Vulkan 1.0.0.
    pub const V1_0: Self = Self::new(1, 0, 0);
    /// Vulkan 1.1.0.
    pub const V1_1: Self = Self::new(1, 1, 0);
    /// Vulkan 1.2.0.
    pub const V1_2: Self = Self::new(1, 2, 0);
    /// Vulkan 1.3.0.
    pub const V1_3: Self = Self::new(1, 3, 0);

    /// Encodes `(major, minor, patch)` using the standard Vulkan API version layout.
    #[inline]
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self(((major & 0x7F) << 22) | ((minor & 0x3FF) << 12) | (patch & 0xFFF))
    }

    /// Creates an [`ApiVersion`] from a raw packed `u32`.
    #[inline]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// Returns the raw packed `u32`.
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Extracts the major version number.
    #[inline]
    pub const fn major(self) -> u32 {
        (self.0 >> 22) & 0x7F
    }

    /// Extracts the minor version number.
    #[inline]
    pub const fn minor(self) -> u32 {
        (self.0 >> 12) & 0x3FF
    }

    /// Extracts the patch version number.
    #[inline]
    pub const fn patch(self) -> u32 {
        self.0 & 0xFFF
    }
}

impl fmt::Debug for ApiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ApiVersion({}.{}.{})", self.major(), self.minor(), self.patch())
    }
}

impl fmt::Display for ApiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major(), self.minor(), self.patch())
    }
}

/// Common Vulkan pixel/vertex formats (`VkFormat`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Format {
    /// `VK_FORMAT_UNDEFINED`
    Undefined = 0,
    /// `VK_FORMAT_R8_UNORM`
    R8Unorm = 9,
    /// `VK_FORMAT_R8G8_UNORM`
    R8G8Unorm = 16,
    /// `VK_FORMAT_R8G8B8A8_UNORM`
    R8G8B8A8Unorm = 37,
    /// `VK_FORMAT_R8G8B8A8_SRGB`
    R8G8B8A8Srgb = 43,
    /// `VK_FORMAT_B8G8R8A8_UNORM`
    B8G8R8A8Unorm = 44,
    /// `VK_FORMAT_B8G8R8A8_SRGB`
    B8G8R8A8Srgb = 50,
    /// `VK_FORMAT_A2B10G10R10_UNORM_PACK32`
    A2B10G10R10UnormPack32 = 64,
    /// `VK_FORMAT_R16_SFLOAT`
    R16Sfloat = 76,
    /// `VK_FORMAT_R16G16_SFLOAT`
    R16G16Sfloat = 83,
    /// `VK_FORMAT_R16G16B16A16_SFLOAT`
    R16G16B16A16Sfloat = 97,
    /// `VK_FORMAT_R32_UINT`
    R32Uint = 98,
    /// `VK_FORMAT_R32_SINT`
    R32Sint = 99,
    /// `VK_FORMAT_R32_SFLOAT`
    R32Sfloat = 100,
    /// `VK_FORMAT_R32G32_SFLOAT`
    R32G32Sfloat = 103,
    /// `VK_FORMAT_R32G32B32_SFLOAT`
    R32G32B32Sfloat = 106,
    /// `VK_FORMAT_R32G32B32A32_SFLOAT`
    R32G32B32A32Sfloat = 109,
    /// `VK_FORMAT_D16_UNORM`
    D16Unorm = 124,
    /// `VK_FORMAT_D32_SFLOAT`
    D32Sfloat = 126,
    /// `VK_FORMAT_D24_UNORM_S8_UINT`
    D24UnormS8Uint = 129,
    /// `VK_FORMAT_D32_SFLOAT_S8_UINT`
    D32SfloatS8Uint = 130,
}

impl Format {
    /// Converts a raw `VkFormat` (`i32`) into a known [`Format`], or `None` if not mapped.
    pub const fn from_raw(raw: i32) -> Option<Self> {
        match raw {
            0 => Some(Self::Undefined),
            9 => Some(Self::R8Unorm),
            16 => Some(Self::R8G8Unorm),
            37 => Some(Self::R8G8B8A8Unorm),
            43 => Some(Self::R8G8B8A8Srgb),
            44 => Some(Self::B8G8R8A8Unorm),
            50 => Some(Self::B8G8R8A8Srgb),
            64 => Some(Self::A2B10G10R10UnormPack32),
            76 => Some(Self::R16Sfloat),
            83 => Some(Self::R16G16Sfloat),
            97 => Some(Self::R16G16B16A16Sfloat),
            98 => Some(Self::R32Uint),
            99 => Some(Self::R32Sint),
            100 => Some(Self::R32Sfloat),
            103 => Some(Self::R32G32Sfloat),
            106 => Some(Self::R32G32B32Sfloat),
            109 => Some(Self::R32G32B32A32Sfloat),
            124 => Some(Self::D16Unorm),
            126 => Some(Self::D32Sfloat),
            129 => Some(Self::D24UnormS8Uint),
            130 => Some(Self::D32SfloatS8Uint),
            _ => None,
        }
    }

    /// Returns the raw `VkFormat` integer value.
    #[inline]
    pub const fn raw(self) -> i32 {
        self as i32
    }
}

/// Image layout (`VkImageLayout`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum ImageLayout {
    /// `VK_IMAGE_LAYOUT_UNDEFINED`
    Undefined = 0,
    /// `VK_IMAGE_LAYOUT_GENERAL`
    General = 1,
    /// `VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL`
    ColorAttachmentOptimal = 2,
    /// `VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL`
    DepthStencilAttachmentOptimal = 3,
    /// `VK_IMAGE_LAYOUT_DEPTH_STENCIL_READ_ONLY_OPTIMAL`
    DepthStencilReadOnlyOptimal = 4,
    /// `VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL`
    ShaderReadOnlyOptimal = 5,
    /// `VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL`
    TransferSrcOptimal = 6,
    /// `VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL`
    TransferDstOptimal = 7,
    /// `VK_IMAGE_LAYOUT_PREINITIALIZED`
    Preinitialized = 8,
    /// `VK_IMAGE_LAYOUT_PRESENT_SRC_KHR`
    PresentSrcKhr = 1_000_001_002,
}

/// Image dimensionality (`VkImageType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum ImageType {
    /// 1D image (`VK_IMAGE_TYPE_1D`).
    Type1D = 0,
    /// 2D image (`VK_IMAGE_TYPE_2D`).
    Type2D = 1,
    /// 3D image (`VK_IMAGE_TYPE_3D`).
    Type3D = 2,
}

/// Image view dimensionality (`VkImageViewType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum ImageViewType {
    /// 1D image view.
    Type1D = 0,
    /// 2D image view.
    Type2D = 1,
    /// 3D image view.
    Type3D = 2,
    /// Cube map view.
    Cube = 3,
    /// 1D array image view.
    Type1DArray = 4,
    /// 2D array image view.
    Type2DArray = 5,
    /// Cube map array view.
    CubeArray = 6,
}

/// Image memory tiling arrangement (`VkImageTiling`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum ImageTiling {
    /// Implementation-defined optimal tiling for GPU access.
    Optimal = 0,
    /// Row-major linear tiling accessible by the CPU.
    Linear = 1,
}

/// Resource queue sharing mode (`VkSharingMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum SharingMode {
    /// Resource is owned by one queue family at a time.
    Exclusive = 0,
    /// Resource can be accessed concurrently by multiple queue families.
    Concurrent = 1,
}

/// Pipeline bind point (`VkPipelineBindPoint`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum PipelineBindPoint {
    /// Graphics pipeline.
    Graphics = 0,
    /// Compute pipeline.
    Compute = 1,
}

/// Primitive assembly topology (`VkPrimitiveTopology`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum PrimitiveTopology {
    /// List of individual points.
    PointList = 0,
    /// List of independent line segments.
    LineList = 1,
    /// Connected strip of line segments.
    LineStrip = 2,
    /// List of independent triangles.
    TriangleList = 3,
    /// Connected strip of triangles.
    TriangleStrip = 4,
    /// Fan of triangles sharing the first vertex.
    TriangleFan = 5,
}

/// Polygon rasterization mode (`VkPolygonMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum PolygonMode {
    /// Solid filled polygons.
    Fill = 0,
    /// Wireframe edges.
    Line = 1,
    /// Vertices as points.
    Point = 2,
}

/// Front-face winding order (`VkFrontFace`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum FrontFace {
    /// Counter-clockwise vertices define front-facing triangles.
    CounterClockwise = 0,
    /// Clockwise vertices define front-facing triangles.
    Clockwise = 1,
}

/// Comparison operator (`VkCompareOp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum CompareOp {
    /// Always fails.
    Never = 0,
    /// Passes if `a < b`.
    Less = 1,
    /// Passes if `a == b`.
    Equal = 2,
    /// Passes if `a <= b`.
    LessOrEqual = 3,
    /// Passes if `a > b`.
    Greater = 4,
    /// Passes if `a != b`.
    NotEqual = 5,
    /// Passes if `a >= b`.
    GreaterOrEqual = 6,
    /// Always passes.
    Always = 7,
}

/// Color blend factor (`VkBlendFactor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum BlendFactor {
    /// `0`
    Zero = 0,
    /// `1`
    One = 1,
    /// Source color.
    SrcColor = 2,
    /// `1 - src_color`
    OneMinusSrcColor = 3,
    /// Destination color.
    DstColor = 4,
    /// `1 - dst_color`
    OneMinusDstColor = 5,
    /// Source alpha.
    SrcAlpha = 6,
    /// `1 - src_alpha`
    OneMinusSrcAlpha = 7,
    /// Destination alpha.
    DstAlpha = 8,
    /// `1 - dst_alpha`
    OneMinusDstAlpha = 9,
}

/// Color blend operation (`VkBlendOp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum BlendOp {
    /// `src + dst`
    Add = 0,
    /// `src - dst`
    Subtract = 1,
    /// `dst - src`
    ReverseSubtract = 2,
    /// `min(src, dst)`
    Min = 3,
    /// `max(src, dst)`
    Max = 4,
}

/// Render pass attachment load operation (`VkAttachmentLoadOp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum LoadOp {
    /// Preserve previous contents.
    Load = 0,
    /// Clear attachment to a specified value.
    Clear = 1,
    /// Contents are undefined (best for overwritten targets).
    DontCare = 2,
}

/// Render pass attachment store operation (`VkAttachmentStoreOp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum StoreOp {
    /// Store rendered contents to memory.
    Store = 0,
    /// Contents need not be preserved after the render pass.
    DontCare = 1,
}

/// Texture filtering mode (`VkFilter`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Filter {
    /// Nearest-neighbor texel lookup.
    Nearest = 0,
    /// Bilinear interpolation.
    Linear = 1,
}

/// Sampler mipmap interpolation mode (`VkSamplerMipmapMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum SamplerMipmapMode {
    /// Nearest mip level.
    Nearest = 0,
    /// Linearly blend adjacent mip levels.
    Linear = 1,
}

/// Sampler texture coordinate wrapping mode (`VkSamplerAddressMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum SamplerAddressMode {
    /// Tile the texture.
    Repeat = 0,
    /// Tile with alternating mirroring.
    MirroredRepeat = 1,
    /// Clamp coordinates to edge texels.
    ClampToEdge = 2,
    /// Use constant border color outside `[0, 1]`.
    ClampToBorder = 3,
}

/// Descriptor type (`VkDescriptorType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum DescriptorType {
    /// Sampler object.
    Sampler = 0,
    /// Combined image + sampler.
    CombinedImageSampler = 1,
    /// Sampled image.
    SampledImage = 2,
    /// Storage image.
    StorageImage = 3,
    /// Uniform texel buffer.
    UniformTexelBuffer = 4,
    /// Storage texel buffer.
    StorageTexelBuffer = 5,
    /// Uniform buffer (`UBO`).
    UniformBuffer = 6,
    /// Storage buffer (`SSBO`).
    StorageBuffer = 7,
    /// Dynamic uniform buffer.
    UniformBufferDynamic = 8,
    /// Dynamic storage buffer.
    StorageBufferDynamic = 9,
    /// Input attachment.
    InputAttachment = 10,
}

/// Vertex buffer input step rate (`VkVertexInputRate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum VertexInputRate {
    /// Advance once per vertex.
    Vertex = 0,
    /// Advance once per instance.
    Instance = 1,
}

/// Index buffer element type (`VkIndexType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum IndexType {
    /// 16-bit unsigned integer indices.
    Uint16 = 0,
    /// 32-bit unsigned integer indices.
    Uint32 = 1,
}

/// Swapchain presentation mode (`VkPresentModeKHR`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum PresentMode {
    /// Immediate presentation without V-Sync (may tear).
    Immediate = 0,
    /// Triple-buffered low-latency V-Sync (replaces queued frame).
    Mailbox = 1,
    /// Strict V-Sync FIFO queue (always supported by Vulkan).
    Fifo = 2,
    /// Relaxed V-Sync FIFO.
    FifoRelaxed = 3,
}

impl PresentMode {
    /// Converts a raw `VkPresentModeKHR` (`i32`) into [`PresentMode`].
    pub const fn from_raw(raw: i32) -> Option<Self> {
        match raw {
            0 => Some(Self::Immediate),
            1 => Some(Self::Mailbox),
            2 => Some(Self::Fifo),
            3 => Some(Self::FifoRelaxed),
            _ => None,
        }
    }
}

/// Surface color space (`VkColorSpaceKHR`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum ColorSpace {
    /// Standard sRGB nonlinear color space (`VK_COLOR_SPACE_SRGB_NONLINEAR_KHR`).
    SrgbNonlinear = 0,
}

impl ColorSpace {
    /// Converts a raw `VkColorSpaceKHR` (`i32`) into [`ColorSpace`].
    pub const fn from_raw(raw: i32) -> Option<Self> {
        match raw {
            0 => Some(Self::SrgbNonlinear),
            _ => None,
        }
    }
}

/// 2D unsigned integer extent (`VkExtent2D`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(C)]
pub struct Extent2D {
    /// Width in pixels/texels.
    pub width: u32,
    /// Height in pixels/texels.
    pub height: u32,
}

impl Extent2D {
    /// Creates a new 2D extent.
    #[inline]
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }
}

/// 3D unsigned integer extent (`VkExtent3D`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(C)]
pub struct Extent3D {
    /// Width in texels.
    pub width: u32,
    /// Height in texels.
    pub height: u32,
    /// Depth in texels.
    pub depth: u32,
}

impl Extent3D {
    /// Creates a new 3D extent.
    #[inline]
    pub const fn new(width: u32, height: u32, depth: u32) -> Self {
        Self {
            width,
            height,
            depth,
        }
    }
}

/// 2D signed integer offset (`VkOffset2D`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(C)]
pub struct Offset2D {
    /// X offset.
    pub x: i32,
    /// Y offset.
    pub y: i32,
}

/// 3D signed integer offset (`VkOffset3D`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(C)]
pub struct Offset3D {
    /// X offset.
    pub x: i32,
    /// Y offset.
    pub y: i32,
    /// Z offset.
    pub z: i32,
}

/// 2D rectangle (`VkRect2D`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(C)]
pub struct Rect2D {
    /// Top-left offset.
    pub offset: Offset2D,
    /// Width and height.
    pub extent: Extent2D,
}

impl Rect2D {
    /// Creates a rectangle starting at `(0, 0)` with the given dimensions.
    #[inline]
    pub const fn from_extent(width: u32, height: u32) -> Self {
        Self {
            offset: Offset2D { x: 0, y: 0 },
            extent: Extent2D { width, height },
        }
    }
}

/// Graphics viewport (`VkViewport`).
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct Viewport {
    /// X origin.
    pub x: f32,
    /// Y origin.
    pub y: f32,
    /// Viewport width.
    pub width: f32,
    /// Viewport height.
    pub height: f32,
    /// Minimum depth (`0.0..=1.0`).
    pub min_depth: f32,
    /// Maximum depth (`0.0..=1.0`).
    pub max_depth: f32,
}

impl Viewport {
    /// Creates a standard full-frame viewport with depth range `[0.0, 1.0]`.
    #[inline]
    pub const fn new(width: f32, height: f32) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width,
            height,
            min_depth: 0.0,
            max_depth: 1.0,
        }
    }
}

/// Attachment clear value (`VkClearValue`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClearValue {
    /// Floating-point RGBA color clear value.
    ColorFloat([f32; 4]),
    /// Signed integer RGBA color clear value.
    ColorInt([i32; 4]),
    /// Unsigned integer RGBA color clear value.
    ColorUint([u32; 4]),
    /// Depth and stencil clear value.
    DepthStencil {
        /// Depth clear value (`0.0..=1.0`).
        depth: f32,
        /// Stencil clear value.
        stencil: u32,
    },
}

/// Physical device classification (`VkPhysicalDeviceType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum PhysicalDeviceType {
    /// Unclassified device.
    Other = 0,
    /// Integrated GPU sharing host memory.
    IntegratedGpu = 1,
    /// Dedicated discrete GPU with VRAM.
    DiscreteGpu = 2,
    /// Virtualized GPU.
    VirtualGpu = 3,
    /// CPU software renderer (e.g. SwiftShader / Lavapipe).
    Cpu = 4,
}

impl PhysicalDeviceType {
    /// Converts a raw `VkPhysicalDeviceType` integer into [`PhysicalDeviceType`].
    pub const fn from_raw(raw: i32) -> Self {
        match raw {
            1 => Self::IntegratedGpu,
            2 => Self::DiscreteGpu,
            3 => Self::VirtualGpu,
            4 => Self::Cpu,
            _ => Self::Other,
        }
    }
}
