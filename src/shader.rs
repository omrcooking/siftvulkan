//! Security-hardened SPIR-V bytecode validation and RAII [`ShaderModule`].

use std::fmt;
use std::ptr;
use std::sync::Arc;

use crate::device::{Device, DeviceInner};
use crate::error::{Result, VulkanError};
use crate::sys;

/// Standard little-endian SPIR-V magic number (`SpvMagicNumber`).
pub const SPIRV_MAGIC: u32 = 0x0723_0203;
/// Minimum SPIR-V header size in 32-bit words (magic, version, generator, bound, schema).
pub const SPIRV_MIN_WORDS: usize = 5;

/// Validated, properly aligned SPIR-V bytecode buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpirvCode {
    words: Vec<u32>,
}

impl SpirvCode {
    /// Validates and wraps a slice of 32-bit SPIR-V words.
    pub fn from_words(words: &[u32]) -> Result<Self> {
        if words.len() < SPIRV_MIN_WORDS {
            return Err(VulkanError::InvalidSpirv {
                reason: "SPIR-V module is shorter than the 5-word (20-byte) header",
            });
        }
        if words[0] != SPIRV_MAGIC {
            return Err(VulkanError::InvalidSpirv {
                reason: "SPIR-V magic number mismatch (expected 0x07230203)",
            });
        }
        let _byte_len = words.len().checked_mul(4).ok_or(VulkanError::IntegerOverflow {
            context: "SpirvCode::from_words byte length",
        })?;
        Ok(Self {
            words: words.to_vec(),
        })
    }

    /// Validates and decodes raw little-endian SPIR-V bytes without unaligned pointer casts.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.is_empty() {
            return Err(VulkanError::InvalidSpirv {
                reason: "SPIR-V byte slice is empty",
            });
        }
        if bytes.len() % 4 != 0 {
            return Err(VulkanError::InvalidSpirv {
                reason: "SPIR-V byte length must be a multiple of 4",
            });
        }
        let words: Vec<u32> = bytes
            .chunks_exact(4)
            .map(|chunk| u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
            .collect();
        Self::from_words(&words)
    }

    /// Returns the validated 32-bit SPIR-V word slice.
    #[inline]
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// Returns the SPIR-V bytecode size in bytes.
    #[inline]
    pub fn byte_len(&self) -> usize {
        self.words.len().saturating_mul(4)
    }

    /// Extracts the SPIR-V `(major, minor)` version from header word 1.
    #[inline]
    pub fn spirv_version(&self) -> (u8, u8) {
        let v = self.words[1];
        (((v >> 16) & 0xFF) as u8, ((v >> 8) & 0xFF) as u8)
    }
}

/// RAII wrapper for a compiled Vulkan shader module (`VkShaderModule`).
pub struct ShaderModule {
    device: Arc<DeviceInner>,
    pub(crate) handle: sys::VkShaderModule,
}

// SAFETY: `VkShaderModule` is immutable after creation and destroyed in `Drop`.
unsafe impl Send for ShaderModule {}
unsafe impl Sync for ShaderModule {}

impl fmt::Debug for ShaderModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShaderModule")
            .field("handle", &self.handle)
            .finish()
    }
}

impl Drop for ShaderModule {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `self.device.handle` is alive and `self.handle` is valid.
            unsafe {
                (self.device.fns.destroy_shader_module)(
                    self.device.handle,
                    self.handle,
                    ptr::null(),
                )
            };
        }
    }
}

impl ShaderModule {
    /// Creates a [`ShaderModule`] from validated [`SpirvCode`].
    pub fn new(device: &Device, code: &SpirvCode) -> Result<Self> {
        let code_size = code
            .words()
            .len()
            .checked_mul(4)
            .ok_or(VulkanError::IntegerOverflow {
                context: "ShaderModule::new code_size",
            })?;

        let create_info = sys::VkShaderModuleCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            codeSize: code_size,
            pCode: code.words().as_ptr(),
        };

        let mut handle: sys::VkShaderModule = sys::VK_NULL_HANDLE;
        // SAFETY: `code.words()` is 4-byte aligned, non-empty, and validated SPIR-V.
        let res = unsafe {
            (device.inner.fns.create_shader_module)(
                device.inner.handle,
                &create_info,
                ptr::null(),
                &mut handle,
            )
        };
        VulkanError::check_vk("vkCreateShaderModule", res)?;
        if handle == sys::VK_NULL_HANDLE {
            return Err(VulkanError::NullHandle {
                context: "vkCreateShaderModule",
            });
        }

        Ok(Self {
            device: Arc::clone(&device.inner),
            handle,
        })
    }

    /// Convenience helper that validates raw SPIR-V bytes and creates a [`ShaderModule`].
    pub fn from_bytes(device: &Device, bytes: &[u8]) -> Result<Self> {
        let code = SpirvCode::from_bytes(bytes)?;
        Self::new(device, &code)
    }

    /// Returns the raw `VkShaderModule` handle.
    #[inline]
    pub const fn raw_handle(&self) -> u64 {
        self.handle
    }
}
