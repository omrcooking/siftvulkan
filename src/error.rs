//! Error types and `Result` alias for `siftvulkan`.
//!
//! All fallible operations in `siftvulkan` return [`Result<T>`] and never panic
//! via `.unwrap()` or `.expect()`.

use std::fmt;

/// Convenience result alias used across `siftvulkan`.
pub type Result<T> = std::result::Result<T, VulkanError>;

/// Strongly-typed Vulkan `VkResult` status/error code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VkResultCode(pub i32);

impl VkResultCode {
    /// `VK_SUCCESS` (0)
    pub const SUCCESS: Self = Self(0);
    /// `VK_NOT_READY` (1)
    pub const NOT_READY: Self = Self(1);
    /// `VK_TIMEOUT` (2)
    pub const TIMEOUT: Self = Self(2);
    /// `VK_EVENT_SET` (3)
    pub const EVENT_SET: Self = Self(3);
    /// `VK_EVENT_RESET` (4)
    pub const EVENT_RESET: Self = Self(4);
    /// `VK_INCOMPLETE` (5)
    pub const INCOMPLETE: Self = Self(5);
    /// `VK_ERROR_OUT_OF_HOST_MEMORY` (-1)
    pub const ERROR_OUT_OF_HOST_MEMORY: Self = Self(-1);
    /// `VK_ERROR_OUT_OF_DEVICE_MEMORY` (-2)
    pub const ERROR_OUT_OF_DEVICE_MEMORY: Self = Self(-2);
    /// `VK_ERROR_INITIALIZATION_FAILED` (-3)
    pub const ERROR_INITIALIZATION_FAILED: Self = Self(-3);
    /// `VK_ERROR_DEVICE_LOST` (-4)
    pub const ERROR_DEVICE_LOST: Self = Self(-4);
    /// `VK_ERROR_MEMORY_MAP_FAILED` (-5)
    pub const ERROR_MEMORY_MAP_FAILED: Self = Self(-5);
    /// `VK_ERROR_LAYER_NOT_PRESENT` (-6)
    pub const ERROR_LAYER_NOT_PRESENT: Self = Self(-6);
    /// `VK_ERROR_EXTENSION_NOT_PRESENT` (-7)
    pub const ERROR_EXTENSION_NOT_PRESENT: Self = Self(-7);
    /// `VK_ERROR_FEATURE_NOT_PRESENT` (-8)
    pub const ERROR_FEATURE_NOT_PRESENT: Self = Self(-8);
    /// `VK_ERROR_INCOMPATIBLE_DRIVER` (-9)
    pub const ERROR_INCOMPATIBLE_DRIVER: Self = Self(-9);
    /// `VK_ERROR_TOO_MANY_OBJECTS` (-10)
    pub const ERROR_TOO_MANY_OBJECTS: Self = Self(-10);
    /// `VK_ERROR_FORMAT_NOT_SUPPORTED` (-11)
    pub const ERROR_FORMAT_NOT_SUPPORTED: Self = Self(-11);
    /// `VK_ERROR_FRAGMENTED_POOL` (-12)
    pub const ERROR_FRAGMENTED_POOL: Self = Self(-12);
    /// `VK_ERROR_UNKNOWN` (-13)
    pub const ERROR_UNKNOWN: Self = Self(-13);
    /// `VK_ERROR_OUT_OF_POOL_MEMORY` (-1000069000)
    pub const ERROR_OUT_OF_POOL_MEMORY: Self = Self(-1000069000);
    /// `VK_ERROR_INVALID_EXTERNAL_HANDLE` (-1000072003)
    pub const ERROR_INVALID_EXTERNAL_HANDLE: Self = Self(-1000072003);
    /// `VK_ERROR_FRAGMENTATION` (-1000161000)
    pub const ERROR_FRAGMENTATION: Self = Self(-1000161000);
    /// `VK_ERROR_INVALID_OPAQUE_CAPTURE_ADDRESS` (-1000257000)
    pub const ERROR_INVALID_OPAQUE_CAPTURE_ADDRESS: Self = Self(-1000257000);
    /// `VK_ERROR_SURFACE_LOST_KHR` (-1000000000)
    pub const ERROR_SURFACE_LOST_KHR: Self = Self(-1000000000);
    /// `VK_ERROR_NATIVE_WINDOW_IN_USE_KHR` (-1000000001)
    pub const ERROR_NATIVE_WINDOW_IN_USE_KHR: Self = Self(-1000000001);
    /// `VK_SUBOPTIMAL_KHR` (1000001003)
    pub const SUBOPTIMAL_KHR: Self = Self(1000001003);
    /// `VK_ERROR_OUT_OF_DATE_KHR` (-1000001004)
    pub const ERROR_OUT_OF_DATE_KHR: Self = Self(-1000001004);
    /// `VK_ERROR_INCOMPATIBLE_DISPLAY_KHR` (-1000003001)
    pub const ERROR_INCOMPATIBLE_DISPLAY_KHR: Self = Self(-1000003001);
    /// `VK_ERROR_VALIDATION_FAILED_EXT` (-1000011001)
    pub const ERROR_VALIDATION_FAILED_EXT: Self = Self(-1000011001);

    /// Returns the raw `i32` Vulkan result code.
    #[inline]
    pub const fn raw(self) -> i32 {
        self.0
    }

    /// Returns `true` if the result code represents success (`>= 0`).
    #[inline]
    pub const fn is_success(self) -> bool {
        self.0 >= 0
    }

    /// Returns a static human-readable name for known Vulkan result codes.
    pub const fn name(self) -> &'static str {
        match self.0 {
            0 => "VK_SUCCESS",
            1 => "VK_NOT_READY",
            2 => "VK_TIMEOUT",
            3 => "VK_EVENT_SET",
            4 => "VK_EVENT_RESET",
            5 => "VK_INCOMPLETE",
            -1 => "VK_ERROR_OUT_OF_HOST_MEMORY",
            -2 => "VK_ERROR_OUT_OF_DEVICE_MEMORY",
            -3 => "VK_ERROR_INITIALIZATION_FAILED",
            -4 => "VK_ERROR_DEVICE_LOST",
            -5 => "VK_ERROR_MEMORY_MAP_FAILED",
            -6 => "VK_ERROR_LAYER_NOT_PRESENT",
            -7 => "VK_ERROR_EXTENSION_NOT_PRESENT",
            -8 => "VK_ERROR_FEATURE_NOT_PRESENT",
            -9 => "VK_ERROR_INCOMPATIBLE_DRIVER",
            -10 => "VK_ERROR_TOO_MANY_OBJECTS",
            -11 => "VK_ERROR_FORMAT_NOT_SUPPORTED",
            -12 => "VK_ERROR_FRAGMENTED_POOL",
            -13 => "VK_ERROR_UNKNOWN",
            -1000069000 => "VK_ERROR_OUT_OF_POOL_MEMORY",
            -1000072003 => "VK_ERROR_INVALID_EXTERNAL_HANDLE",
            -1000161000 => "VK_ERROR_FRAGMENTATION",
            -1000257000 => "VK_ERROR_INVALID_OPAQUE_CAPTURE_ADDRESS",
            -1000000000 => "VK_ERROR_SURFACE_LOST_KHR",
            -1000000001 => "VK_ERROR_NATIVE_WINDOW_IN_USE_KHR",
            1000001003 => "VK_SUBOPTIMAL_KHR",
            -1000001004 => "VK_ERROR_OUT_OF_DATE_KHR",
            -1000003001 => "VK_ERROR_INCOMPATIBLE_DISPLAY_KHR",
            -1000011001 => "VK_ERROR_VALIDATION_FAILED_EXT",
            _ => "VK_RESULT_UNKNOWN",
        }
    }
}

impl fmt::Display for VkResultCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.name(), self.0)
    }
}

/// Unified error type returned by all fallible operations in `siftvulkan`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VulkanError {
    /// The platform Vulkan shared library (`vulkan-1.dll`, `libvulkan.so.1`, etc.)
    /// could not be loaded.
    LoaderNotFound {
        /// Diagnostic message describing the failed library load.
        message: String,
    },
    /// A required Vulkan entry point or function pointer could not be resolved.
    SymbolNotFound {
        /// Name of the missing Vulkan symbol.
        symbol: &'static str,
    },
    /// A Vulkan API call returned a negative error `VkResult`.
    VkCall {
        /// Vulkan function name that failed.
        function: &'static str,
        /// Returned `VkResult` code.
        code: VkResultCode,
    },
    /// An arithmetic overflow was detected while computing sizes, offsets, or counts.
    IntegerOverflow {
        /// Context where the overflow occurred.
        context: &'static str,
    },
    /// An index, offset, or byte range exceeded valid bounds.
    OutOfBounds {
        /// Context of the bounds violation.
        context: &'static str,
        /// Requested offset or index.
        offset: u64,
        /// Requested length (if applicable).
        length: u64,
        /// Maximum valid capacity.
        capacity: u64,
    },
    /// A size, offset, or stride failed required alignment constraints.
    InvalidAlignment {
        /// Context of the alignment check.
        context: &'static str,
        /// Actual value provided.
        value: u64,
        /// Required alignment in bytes (must be non-zero).
        required: u64,
    },
    /// A parameter value or dimension was invalid (e.g. zero size or out-of-range priority).
    InvalidParameter {
        /// Parameter or field name.
        parameter: &'static str,
        /// Reason the parameter was rejected.
        reason: &'static str,
    },
    /// A string contained an interior NUL byte and could not be passed to C FFI.
    InvalidString {
        /// Context where the string was provided.
        context: &'static str,
    },
    /// SPIR-V shader bytecode failed structural or magic-number validation.
    InvalidSpirv {
        /// Specific reason the SPIR-V module was rejected.
        reason: &'static str,
    },
    /// An operation was invoked in an invalid lifecycle state (e.g. drawing outside a render pass).
    InvalidState {
        /// Description of the invalid state transition.
        reason: &'static str,
    },
    /// No physical device satisfied the requested requirements.
    NoSuitablePhysicalDevice,
    /// No device memory type matched the required type bits and property flags.
    NoSuitableMemoryType {
        /// Supported memory type bitmask from `vkGet*MemoryRequirements`.
        type_bits: u32,
        /// Required `VkMemoryPropertyFlags` bitmask.
        required_flags: u32,
    },
    /// A required extension or feature is not enabled or supported.
    UnsupportedFeature {
        /// Name of the missing feature or extension.
        feature: &'static str,
    },
    /// A raw handle or pointer returned by Vulkan or provided by the caller was unexpectedly null.
    NullHandle {
        /// Context where the null handle was encountered.
        context: &'static str,
    },
}

impl VulkanError {
    /// Checks a raw `VkResult` (`i32`) and converts any negative code into [`VulkanError::VkCall`].
    #[inline]
    pub fn check_vk(function: &'static str, raw: i32) -> Result<VkResultCode> {
        let code = VkResultCode(raw);
        if raw < 0 {
            Err(Self::VkCall { function, code })
        } else {
            Ok(code)
        }
    }
}

impl fmt::Display for VulkanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LoaderNotFound { message } => {
                write!(f, "failed to load Vulkan shared library: {message}")
            }
            Self::SymbolNotFound { symbol } => {
                write!(f, "required Vulkan symbol not found: {symbol}")
            }
            Self::VkCall { function, code } => {
                write!(f, "Vulkan call `{function}` failed with {code}")
            }
            Self::IntegerOverflow { context } => {
                write!(f, "integer overflow in {context}")
            }
            Self::OutOfBounds {
                context,
                offset,
                length,
                capacity,
            } => write!(
                f,
                "out of bounds in {context}: offset={offset}, length={length}, capacity={capacity}"
            ),
            Self::InvalidAlignment {
                context,
                value,
                required,
            } => write!(
                f,
                "invalid alignment in {context}: value={value} is not aligned to {required}"
            ),
            Self::InvalidParameter { parameter, reason } => {
                write!(f, "invalid parameter `{parameter}`: {reason}")
            }
            Self::InvalidString { context } => {
                write!(f, "string contains interior NUL byte in {context}")
            }
            Self::InvalidSpirv { reason } => {
                write!(f, "invalid SPIR-V bytecode: {reason}")
            }
            Self::InvalidState { reason } => {
                write!(f, "invalid state: {reason}")
            }
            Self::NoSuitablePhysicalDevice => {
                write!(f, "no suitable Vulkan physical device found")
            }
            Self::NoSuitableMemoryType {
                type_bits,
                required_flags,
            } => write!(
                f,
                "no suitable Vulkan memory type (type_bits=0x{type_bits:08x}, required_flags=0x{required_flags:08x})"
            ),
            Self::UnsupportedFeature { feature } => {
                write!(f, "unsupported or disabled Vulkan feature/extension: {feature}")
            }
            Self::NullHandle { context } => {
                write!(f, "unexpected null handle in {context}")
            }
        }
    }
}

impl std::error::Error for VulkanError {}
