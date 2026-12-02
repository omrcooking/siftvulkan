//! Zero-dependency dynamic Vulkan shared library loader and dispatch tables.
//!
//! Loads `vulkan-1.dll` on Windows (or `libvulkan.so.1` / `libvulkan.1.dylib` on Unix)
//! using native OS dynamic linking APIs, and resolves global, instance, and device
//! Vulkan function pointers via `vkGetInstanceProcAddr` / `vkGetDeviceProcAddr`.

use std::ffi::{c_char, c_void};
use std::fmt;
use std::ptr;
use std::sync::Arc;

use crate::error::{Result, VulkanError};
use crate::sys;
use crate::types::ApiVersion;

// ---------------------------------------------------------------------------
// OS-native shared library handle (zero third-party crate dependencies)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod os {
    use std::ffi::{c_char, c_void};

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(lpLibFileName: *const c_char) -> *mut c_void;
        fn GetProcAddress(hModule: *mut c_void, lpProcName: *const c_char) -> *const c_void;
        fn FreeLibrary(hLibModule: *mut c_void) -> i32;
    }

    pub const CANDIDATE_LIBS: &[&[u8]] = &[b"vulkan-1.dll\0"];

    /// # Safety
    /// `name_nul` must be a valid NUL-terminated C string.
    pub unsafe fn open_library(name_nul: &[u8]) -> *mut c_void {
        // SAFETY: `name_nul` is NUL-terminated and passed directly to Win32 LoadLibraryA.
        unsafe { LoadLibraryA(name_nul.as_ptr().cast()) }
    }

    /// # Safety
    /// `handle` must be a valid module handle from `open_library`, and `symbol_nul` NUL-terminated.
    pub unsafe fn get_symbol(handle: *mut c_void, symbol_nul: &[u8]) -> *const c_void {
        // SAFETY: `handle` is non-null and `symbol_nul` is NUL-terminated.
        unsafe { GetProcAddress(handle, symbol_nul.as_ptr().cast()) }
    }

    /// # Safety
    /// `handle` must be a valid module handle from `open_library` and not used afterwards.
    pub unsafe fn close_library(handle: *mut c_void) {
        if !handle.is_null() {
            // SAFETY: `handle` is exclusively owned by `VulkanLibrary` on Drop.
            let _ = unsafe { FreeLibrary(handle) };
        }
    }
}

#[cfg(unix)]
mod os {
    use std::ffi::{c_char, c_int, c_void};

    const RTLD_NOW: c_int = 0x0002;
    const RTLD_LOCAL: c_int = 0x0000;

    #[cfg_attr(target_os = "linux", link(name = "dl"))]
    extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }

    #[cfg(target_os = "macos")]
    pub const CANDIDATE_LIBS: &[&[u8]] = &[
        b"libvulkan.1.dylib\0",
        b"libvulkan.dylib\0",
        b"libMoltenVK.dylib\0",
    ];

    #[cfg(not(target_os = "macos"))]
    pub const CANDIDATE_LIBS: &[&[u8]] = &[b"libvulkan.so.1\0", b"libvulkan.so\0"];

    /// # Safety
    /// `name_nul` must be a valid NUL-terminated C string.
    pub unsafe fn open_library(name_nul: &[u8]) -> *mut c_void {
        // SAFETY: `name_nul` is NUL-terminated and passed to POSIX dlopen.
        unsafe { dlopen(name_nul.as_ptr().cast(), RTLD_NOW | RTLD_LOCAL) }
    }

    /// # Safety
    /// `handle` must be a valid handle from `open_library`, and `symbol_nul` NUL-terminated.
    pub unsafe fn get_symbol(handle: *mut c_void, symbol_nul: &[u8]) -> *const c_void {
        // SAFETY: `handle` is non-null and `symbol_nul` is NUL-terminated.
        unsafe { dlsym(handle, symbol_nul.as_ptr().cast()) as *const c_void }
    }

    /// # Safety
    /// `handle` must be a valid handle from `open_library` and not used afterwards.
    pub unsafe fn close_library(handle: *mut c_void) {
        if !handle.is_null() {
            // SAFETY: `handle` is exclusively owned by `VulkanLibrary` on Drop.
            let _ = unsafe { dlclose(handle) };
        }
    }
}

/// RAII wrapper around the dynamically loaded Vulkan shared library.
pub(crate) struct VulkanLibrary {
    handle: *mut c_void,
    pub(crate) get_instance_proc_addr: sys::PFN_vkGetInstanceProcAddr,
}

// SAFETY: Dynamic library handles and resolved Vulkan entry points are thread-safe
// once loaded and only freed in `Drop` when the last `Arc<VulkanLibrary>` drops.
unsafe impl Send for VulkanLibrary {}
unsafe impl Sync for VulkanLibrary {}

impl Drop for VulkanLibrary {
    fn drop(&mut self) {
        // SAFETY: All `Instance` and `Device` objects hold an `Arc<VulkanLibrary>`,
        // so the shared library is unloaded only after every Vulkan handle is destroyed.
        unsafe { os::close_library(self.handle) };
    }
}

impl fmt::Debug for VulkanLibrary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VulkanLibrary")
            .field("loaded", &(!self.handle.is_null()))
            .finish()
    }
}

/// Helper to load a required global/instance function pointer via `vkGetInstanceProcAddr`.
///
/// # Safety
/// `T` must be the exact `extern "system" fn(...)` pointer type for `symbol_nul`.
pub(crate) unsafe fn load_instance_fn<T: Copy>(
    get_proc: sys::PFN_vkGetInstanceProcAddr,
    instance: sys::VkInstance,
    symbol_nul: &'static [u8],
    symbol_name: &'static str,
) -> Result<T> {
    debug_assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<sys::PFN_vkVoidFunction>());
    // SAFETY: `symbol_nul` is a static NUL-terminated ASCII C string.
    let ptr = unsafe { get_proc(instance, symbol_nul.as_ptr().cast::<c_char>()) };
    match ptr {
        Some(f) => {
            // SAFETY: Caller guarantees `T` matches the exact Vulkan C signature of `symbol_nul`.
            Ok(unsafe { std::mem::transmute_copy::<sys::PFN_vkVoidFunction, T>(&f) })
        }
        None => Err(VulkanError::SymbolNotFound {
            symbol: symbol_name,
        }),
    }
}

/// Helper to load an optional instance function pointer (returns `None` if unavailable).
///
/// # Safety
/// `T` must be the exact `extern "system" fn(...)` pointer type for `symbol_nul`.
pub(crate) unsafe fn load_instance_fn_opt<T: Copy>(
    get_proc: sys::PFN_vkGetInstanceProcAddr,
    instance: sys::VkInstance,
    symbol_nul: &'static [u8],
) -> Option<T> {
    debug_assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<sys::PFN_vkVoidFunction>());
    // SAFETY: `symbol_nul` is a static NUL-terminated ASCII C string.
    let ptr = unsafe { get_proc(instance, symbol_nul.as_ptr().cast::<c_char>()) }?;
    // SAFETY: Caller guarantees `T` matches the exact Vulkan C signature of `symbol_nul`.
    Some(unsafe { std::mem::transmute_copy::<sys::PFN_vkVoidFunction, T>(&ptr) })
}

/// Helper to load a required device function pointer via `vkGetDeviceProcAddr`.
///
/// # Safety
/// `T` must be the exact `extern "system" fn(...)` pointer type for `symbol_nul`.
pub(crate) unsafe fn load_device_fn<T: Copy>(
    get_proc: sys::PFN_vkGetDeviceProcAddr,
    device: sys::VkDevice,
    symbol_nul: &'static [u8],
    symbol_name: &'static str,
) -> Result<T> {
    debug_assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<sys::PFN_vkVoidFunction>());
    // SAFETY: `symbol_nul` is a static NUL-terminated ASCII C string.
    let ptr = unsafe { get_proc(device, symbol_nul.as_ptr().cast::<c_char>()) };
    match ptr {
        Some(f) => {
            // SAFETY: Caller guarantees `T` matches the exact Vulkan C signature of `symbol_nul`.
            Ok(unsafe { std::mem::transmute_copy::<sys::PFN_vkVoidFunction, T>(&f) })
        }
        None => Err(VulkanError::SymbolNotFound {
            symbol: symbol_name,
        }),
    }
}

/// Helper to load an optional device function pointer.
///
/// # Safety
/// `T` must be the exact `extern "system" fn(...)` pointer type for `symbol_nul`.
pub(crate) unsafe fn load_device_fn_opt<T: Copy>(
    get_proc: sys::PFN_vkGetDeviceProcAddr,
    device: sys::VkDevice,
    symbol_nul: &'static [u8],
) -> Option<T> {
    debug_assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<sys::PFN_vkVoidFunction>());
    // SAFETY: `symbol_nul` is a static NUL-terminated ASCII C string.
    let ptr = unsafe { get_proc(device, symbol_nul.as_ptr().cast::<c_char>()) }?;
    // SAFETY: Caller guarantees `T` matches the exact Vulkan C signature of `symbol_nul`.
    Some(unsafe { std::mem::transmute_copy::<sys::PFN_vkVoidFunction, T>(&ptr) })
}

/// Loaded global Vulkan entry point (`vkGetInstanceProcAddr` + global commands).
///
/// Creating an [`Entry`] dynamically loads the system Vulkan loader library
/// (`vulkan-1.dll` on Windows, `libvulkan.so.1` on Linux, `libvulkan.1.dylib` on macOS).
#[derive(Clone)]
pub struct Entry {
    pub(crate) lib: Arc<VulkanLibrary>,
    pub(crate) enumerate_instance_version: Option<sys::PFN_vkEnumerateInstanceVersion>,
    pub(crate) enumerate_instance_layer_properties: sys::PFN_vkEnumerateInstanceLayerProperties,
    pub(crate) enumerate_instance_extension_properties:
        sys::PFN_vkEnumerateInstanceExtensionProperties,
    pub(crate) create_instance: sys::PFN_vkCreateInstance,
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry")
            .field("library", &self.lib)
            .finish()
    }
}

impl Entry {
    /// Dynamically loads the platform Vulkan loader library and resolves global commands.
    pub fn load() -> Result<Self> {
        let mut handle = ptr::null_mut();
        for &candidate in os::CANDIDATE_LIBS {
            // SAFETY: `candidate` is a static NUL-terminated library filename.
            let h = unsafe { os::open_library(candidate) };
            if !h.is_null() {
                handle = h;
                break;
            }
        }
        if handle.is_null() {
            return Err(VulkanError::LoaderNotFound {
                message: "could not load system Vulkan runtime (vulkan-1.dll / libvulkan.so.1)"
                    .to_string(),
            });
        }

        // SAFETY: `handle` is non-null and `vkGetInstanceProcAddr\0` is NUL-terminated.
        let raw_sym = unsafe { os::get_symbol(handle, b"vkGetInstanceProcAddr\0") };
        if raw_sym.is_null() {
            // SAFETY: We own `handle` and failed to initialize; close before returning.
            unsafe { os::close_library(handle) };
            return Err(VulkanError::SymbolNotFound {
                symbol: "vkGetInstanceProcAddr",
            });
        }

        // SAFETY: `raw_sym` is the non-null address of `vkGetInstanceProcAddr`.
        let get_instance_proc_addr: sys::PFN_vkGetInstanceProcAddr =
            unsafe { std::mem::transmute::<*const c_void, sys::PFN_vkGetInstanceProcAddr>(raw_sym) };

        let lib = Arc::new(VulkanLibrary {
            handle,
            get_instance_proc_addr,
        });

        let null_inst: sys::VkInstance = ptr::null_mut();

        // SAFETY: Each symbol name matches the exact Vulkan C signature of its target type.
        let enumerate_instance_version = unsafe {
            load_instance_fn_opt::<sys::PFN_vkEnumerateInstanceVersion>(
                get_instance_proc_addr,
                null_inst,
                b"vkEnumerateInstanceVersion\0",
            )
        };
        let enumerate_instance_layer_properties = unsafe {
            load_instance_fn::<sys::PFN_vkEnumerateInstanceLayerProperties>(
                get_instance_proc_addr,
                null_inst,
                b"vkEnumerateInstanceLayerProperties\0",
                "vkEnumerateInstanceLayerProperties",
            )?
        };
        let enumerate_instance_extension_properties = unsafe {
            load_instance_fn::<sys::PFN_vkEnumerateInstanceExtensionProperties>(
                get_instance_proc_addr,
                null_inst,
                b"vkEnumerateInstanceExtensionProperties\0",
                "vkEnumerateInstanceExtensionProperties",
            )?
        };
        let create_instance = unsafe {
            load_instance_fn::<sys::PFN_vkCreateInstance>(
                get_instance_proc_addr,
                null_inst,
                b"vkCreateInstance\0",
                "vkCreateInstance",
            )?
        };

        Ok(Self {
            lib,
            enumerate_instance_version,
            enumerate_instance_layer_properties,
            enumerate_instance_extension_properties,
            create_instance,
        })
    }

    /// Queries the highest Vulkan API version supported by the system loader.
    ///
    /// Returns [`ApiVersion::V1_0`] on Vulkan 1.0 loaders where `vkEnumerateInstanceVersion`
    /// is not exported.
    pub fn instance_version(&self) -> Result<ApiVersion> {
        let Some(f) = self.enumerate_instance_version else {
            return Ok(ApiVersion::V1_0);
        };
        let mut raw = 0u32;
        // SAFETY: `raw` is a valid mutable `u32` pointer for `vkEnumerateInstanceVersion`.
        let res = unsafe { f(&mut raw) };
        VulkanError::check_vk("vkEnumerateInstanceVersion", res)?;
        Ok(ApiVersion::from_raw(raw))
    }

    /// Enumerates all available Vulkan instance layers.
    pub fn enumerate_instance_layers(&self) -> Result<Vec<crate::instance::LayerInfo>> {
        let mut count = 0u32;
        // SAFETY: Passing null `pProperties` queries the layer count.
        let res = unsafe { (self.enumerate_instance_layer_properties)(&mut count, ptr::null_mut()) };
        VulkanError::check_vk("vkEnumerateInstanceLayerProperties", res)?;
        if count == 0 {
            return Ok(Vec::new());
        }

        let mut raw = vec![
            sys::VkLayerProperties {
                layerName: [0; sys::VK_MAX_EXTENSION_NAME_SIZE],
                specVersion: 0,
                implementationVersion: 0,
                description: [0; sys::VK_MAX_DESCRIPTION_SIZE],
            };
            count as usize
        ];
        // SAFETY: `raw` has capacity for `count` elements.
        let res = unsafe { (self.enumerate_instance_layer_properties)(&mut count, raw.as_mut_ptr()) };
        VulkanError::check_vk("vkEnumerateInstanceLayerProperties", res)?;
        raw.truncate(count as usize);

        Ok(raw
            .into_iter()
            .map(|p| crate::instance::LayerInfo {
                name: c_char_array_to_string(&p.layerName),
                spec_version: ApiVersion::from_raw(p.specVersion),
                implementation_version: p.implementationVersion,
                description: c_char_array_to_string(&p.description),
            })
            .collect())
    }

    /// Enumerates all available Vulkan instance extensions.
    pub fn enumerate_instance_extensions(&self) -> Result<Vec<crate::instance::ExtensionInfo>> {
        let mut count = 0u32;
        // SAFETY: Passing null layer name and null properties queries global extension count.
        let res = unsafe {
            (self.enumerate_instance_extension_properties)(ptr::null(), &mut count, ptr::null_mut())
        };
        VulkanError::check_vk("vkEnumerateInstanceExtensionProperties", res)?;
        if count == 0 {
            return Ok(Vec::new());
        }

        let mut raw = vec![
            sys::VkExtensionProperties {
                extensionName: [0; sys::VK_MAX_EXTENSION_NAME_SIZE],
                specVersion: 0,
            };
            count as usize
        ];
        // SAFETY: `raw` has capacity for `count` elements.
        let res = unsafe {
            (self.enumerate_instance_extension_properties)(
                ptr::null(),
                &mut count,
                raw.as_mut_ptr(),
            )
        };
        VulkanError::check_vk("vkEnumerateInstanceExtensionProperties", res)?;
        raw.truncate(count as usize);

        Ok(raw
            .into_iter()
            .map(|p| crate::instance::ExtensionInfo {
                name: c_char_array_to_string(&p.extensionName),
                spec_version: p.specVersion,
            })
            .collect())
    }
}

/// Instance-level Vulkan dispatch table.
pub(crate) struct InstanceFn {
    pub destroy_instance: sys::PFN_vkDestroyInstance,
    pub enumerate_physical_devices: sys::PFN_vkEnumeratePhysicalDevices,
    pub get_physical_device_properties: sys::PFN_vkGetPhysicalDeviceProperties,
    pub get_physical_device_features: sys::PFN_vkGetPhysicalDeviceFeatures,
    pub get_physical_device_queue_family_properties:
        sys::PFN_vkGetPhysicalDeviceQueueFamilyProperties,
    pub get_physical_device_memory_properties: sys::PFN_vkGetPhysicalDeviceMemoryProperties,
    pub enumerate_device_extension_properties: sys::PFN_vkEnumerateDeviceExtensionProperties,
    pub create_device: sys::PFN_vkCreateDevice,
    pub get_device_proc_addr: sys::PFN_vkGetDeviceProcAddr,
    // Optional KHR/EXT instance commands
    pub destroy_surface_khr: Option<sys::PFN_vkDestroySurfaceKHR>,
    pub get_physical_device_surface_support_khr:
        Option<sys::PFN_vkGetPhysicalDeviceSurfaceSupportKHR>,
    pub get_physical_device_surface_capabilities_khr:
        Option<sys::PFN_vkGetPhysicalDeviceSurfaceCapabilitiesKHR>,
    pub get_physical_device_surface_formats_khr:
        Option<sys::PFN_vkGetPhysicalDeviceSurfaceFormatsKHR>,
    pub get_physical_device_surface_present_modes_khr:
        Option<sys::PFN_vkGetPhysicalDeviceSurfacePresentModesKHR>,
    pub create_win32_surface_khr: Option<sys::PFN_vkCreateWin32SurfaceKHR>,
    pub create_debug_utils_messenger_ext: Option<sys::PFN_vkCreateDebugUtilsMessengerEXT>,
    pub destroy_debug_utils_messenger_ext: Option<sys::PFN_vkDestroyDebugUtilsMessengerEXT>,
}

impl InstanceFn {
    /// Loads all required and optional instance-level function pointers.
    ///
    /// # Safety
    /// `instance` must be a valid, live `VkInstance` created from the same loader as `get_proc`.
    pub(crate) unsafe fn load(
        get_proc: sys::PFN_vkGetInstanceProcAddr,
        instance: sys::VkInstance,
    ) -> Result<Self> {
        macro_rules! req {
            ($name:literal, $ty:ty) => {
                // SAFETY: Symbol matches the exact Vulkan C signature `$ty`.
                unsafe {
                    load_instance_fn::<$ty>(
                        get_proc,
                        instance,
                        concat!($name, "\0").as_bytes(),
                        $name,
                    )?
                }
            };
        }
        macro_rules! opt {
            ($name:literal, $ty:ty) => {
                // SAFETY: Symbol matches the exact Vulkan C signature `$ty`.
                unsafe {
                    load_instance_fn_opt::<$ty>(
                        get_proc,
                        instance,
                        concat!($name, "\0").as_bytes(),
                    )
                }
            };
        }

        Ok(Self {
            destroy_instance: req!("vkDestroyInstance", sys::PFN_vkDestroyInstance),
            enumerate_physical_devices: req!(
                "vkEnumeratePhysicalDevices",
                sys::PFN_vkEnumeratePhysicalDevices
            ),
            get_physical_device_properties: req!(
                "vkGetPhysicalDeviceProperties",
                sys::PFN_vkGetPhysicalDeviceProperties
            ),
            get_physical_device_features: req!(
                "vkGetPhysicalDeviceFeatures",
                sys::PFN_vkGetPhysicalDeviceFeatures
            ),
            get_physical_device_queue_family_properties: req!(
                "vkGetPhysicalDeviceQueueFamilyProperties",
                sys::PFN_vkGetPhysicalDeviceQueueFamilyProperties
            ),
            get_physical_device_memory_properties: req!(
                "vkGetPhysicalDeviceMemoryProperties",
                sys::PFN_vkGetPhysicalDeviceMemoryProperties
            ),
            enumerate_device_extension_properties: req!(
                "vkEnumerateDeviceExtensionProperties",
                sys::PFN_vkEnumerateDeviceExtensionProperties
            ),
            create_device: req!("vkCreateDevice", sys::PFN_vkCreateDevice),
            get_device_proc_addr: req!("vkGetDeviceProcAddr", sys::PFN_vkGetDeviceProcAddr),
            destroy_surface_khr: opt!("vkDestroySurfaceKHR", sys::PFN_vkDestroySurfaceKHR),
            get_physical_device_surface_support_khr: opt!(
                "vkGetPhysicalDeviceSurfaceSupportKHR",
                sys::PFN_vkGetPhysicalDeviceSurfaceSupportKHR
            ),
            get_physical_device_surface_capabilities_khr: opt!(
                "vkGetPhysicalDeviceSurfaceCapabilitiesKHR",
                sys::PFN_vkGetPhysicalDeviceSurfaceCapabilitiesKHR
            ),
            get_physical_device_surface_formats_khr: opt!(
                "vkGetPhysicalDeviceSurfaceFormatsKHR",
                sys::PFN_vkGetPhysicalDeviceSurfaceFormatsKHR
            ),
            get_physical_device_surface_present_modes_khr: opt!(
                "vkGetPhysicalDeviceSurfacePresentModesKHR",
                sys::PFN_vkGetPhysicalDeviceSurfacePresentModesKHR
            ),
            create_win32_surface_khr: opt!(
                "vkCreateWin32SurfaceKHR",
                sys::PFN_vkCreateWin32SurfaceKHR
            ),
            create_debug_utils_messenger_ext: opt!(
                "vkCreateDebugUtilsMessengerEXT",
                sys::PFN_vkCreateDebugUtilsMessengerEXT
            ),
            destroy_debug_utils_messenger_ext: opt!(
                "vkDestroyDebugUtilsMessengerEXT",
                sys::PFN_vkDestroyDebugUtilsMessengerEXT
            ),
        })
    }
}

/// Device-level Vulkan dispatch table.
pub(crate) struct DeviceFn {
    pub destroy_device: sys::PFN_vkDestroyDevice,
    pub device_wait_idle: sys::PFN_vkDeviceWaitIdle,
    pub get_device_queue: sys::PFN_vkGetDeviceQueue,
    pub queue_submit: sys::PFN_vkQueueSubmit,
    pub queue_wait_idle: sys::PFN_vkQueueWaitIdle,
    pub allocate_memory: sys::PFN_vkAllocateMemory,
    pub free_memory: sys::PFN_vkFreeMemory,
    pub map_memory: sys::PFN_vkMapMemory,
    pub unmap_memory: sys::PFN_vkUnmapMemory,
    pub flush_mapped_memory_ranges: sys::PFN_vkFlushMappedMemoryRanges,
    pub invalidate_mapped_memory_ranges: sys::PFN_vkInvalidateMappedMemoryRanges,
    pub create_buffer: sys::PFN_vkCreateBuffer,
    pub destroy_buffer: sys::PFN_vkDestroyBuffer,
    pub get_buffer_memory_requirements: sys::PFN_vkGetBufferMemoryRequirements,
    pub bind_buffer_memory: sys::PFN_vkBindBufferMemory,
    pub create_image: sys::PFN_vkCreateImage,
    pub destroy_image: sys::PFN_vkDestroyImage,
    pub get_image_memory_requirements: sys::PFN_vkGetImageMemoryRequirements,
    pub bind_image_memory: sys::PFN_vkBindImageMemory,
    pub create_image_view: sys::PFN_vkCreateImageView,
    pub destroy_image_view: sys::PFN_vkDestroyImageView,
    pub create_sampler: sys::PFN_vkCreateSampler,
    pub destroy_sampler: sys::PFN_vkDestroySampler,
    pub create_fence: sys::PFN_vkCreateFence,
    pub destroy_fence: sys::PFN_vkDestroyFence,
    pub reset_fences: sys::PFN_vkResetFences,
    pub get_fence_status: sys::PFN_vkGetFenceStatus,
    pub wait_for_fences: sys::PFN_vkWaitForFences,
    pub create_semaphore: sys::PFN_vkCreateSemaphore,
    pub destroy_semaphore: sys::PFN_vkDestroySemaphore,
    pub create_shader_module: sys::PFN_vkCreateShaderModule,
    pub destroy_shader_module: sys::PFN_vkDestroyShaderModule,
    pub create_render_pass: sys::PFN_vkCreateRenderPass,
    pub destroy_render_pass: sys::PFN_vkDestroyRenderPass,
    pub create_framebuffer: sys::PFN_vkCreateFramebuffer,
    pub destroy_framebuffer: sys::PFN_vkDestroyFramebuffer,
    pub create_descriptor_set_layout: sys::PFN_vkCreateDescriptorSetLayout,
    pub destroy_descriptor_set_layout: sys::PFN_vkDestroyDescriptorSetLayout,
    pub create_descriptor_pool: sys::PFN_vkCreateDescriptorPool,
    pub destroy_descriptor_pool: sys::PFN_vkDestroyDescriptorPool,
    pub reset_descriptor_pool: sys::PFN_vkResetDescriptorPool,
    pub allocate_descriptor_sets: sys::PFN_vkAllocateDescriptorSets,
    pub update_descriptor_sets: sys::PFN_vkUpdateDescriptorSets,
    pub create_pipeline_layout: sys::PFN_vkCreatePipelineLayout,
    pub destroy_pipeline_layout: sys::PFN_vkDestroyPipelineLayout,
    pub create_graphics_pipelines: sys::PFN_vkCreateGraphicsPipelines,
    pub create_compute_pipelines: sys::PFN_vkCreateComputePipelines,
    pub destroy_pipeline: sys::PFN_vkDestroyPipeline,
    pub create_command_pool: sys::PFN_vkCreateCommandPool,
    pub destroy_command_pool: sys::PFN_vkDestroyCommandPool,
    pub reset_command_pool: sys::PFN_vkResetCommandPool,
    pub allocate_command_buffers: sys::PFN_vkAllocateCommandBuffers,
    pub free_command_buffers: sys::PFN_vkFreeCommandBuffers,
    pub begin_command_buffer: sys::PFN_vkBeginCommandBuffer,
    pub end_command_buffer: sys::PFN_vkEndCommandBuffer,
    pub reset_command_buffer: sys::PFN_vkResetCommandBuffer,
    pub cmd_begin_render_pass: sys::PFN_vkCmdBeginRenderPass,
    pub cmd_end_render_pass: sys::PFN_vkCmdEndRenderPass,
    pub cmd_bind_pipeline: sys::PFN_vkCmdBindPipeline,
    pub cmd_set_viewport: sys::PFN_vkCmdSetViewport,
    pub cmd_set_scissor: sys::PFN_vkCmdSetScissor,
    pub cmd_bind_descriptor_sets: sys::PFN_vkCmdBindDescriptorSets,
    pub cmd_bind_vertex_buffers: sys::PFN_vkCmdBindVertexBuffers,
    pub cmd_bind_index_buffer: sys::PFN_vkCmdBindIndexBuffer,
    pub cmd_push_constants: sys::PFN_vkCmdPushConstants,
    pub cmd_draw: sys::PFN_vkCmdDraw,
    pub cmd_draw_indexed: sys::PFN_vkCmdDrawIndexed,
    pub cmd_dispatch: sys::PFN_vkCmdDispatch,
    pub cmd_copy_buffer: sys::PFN_vkCmdCopyBuffer,
    pub cmd_copy_buffer_to_image: sys::PFN_vkCmdCopyBufferToImage,
    pub cmd_pipeline_barrier: sys::PFN_vkCmdPipelineBarrier,
    // Optional KHR swapchain commands
    pub create_swapchain_khr: Option<sys::PFN_vkCreateSwapchainKHR>,
    pub destroy_swapchain_khr: Option<sys::PFN_vkDestroySwapchainKHR>,
    pub get_swapchain_images_khr: Option<sys::PFN_vkGetSwapchainImagesKHR>,
    pub acquire_next_image_khr: Option<sys::PFN_vkAcquireNextImageKHR>,
    pub queue_present_khr: Option<sys::PFN_vkQueuePresentKHR>,
}

impl DeviceFn {
    /// Loads all required core and optional KHR device-level function pointers.
    ///
    /// # Safety
    /// `device` must be a valid, live `VkDevice` associated with `get_proc`.
    pub(crate) unsafe fn load(
        get_proc: sys::PFN_vkGetDeviceProcAddr,
        device: sys::VkDevice,
    ) -> Result<Self> {
        macro_rules! req {
            ($name:literal, $ty:ty) => {
                // SAFETY: Symbol matches the exact Vulkan C signature `$ty`.
                unsafe {
                    load_device_fn::<$ty>(get_proc, device, concat!($name, "\0").as_bytes(), $name)?
                }
            };
        }
        macro_rules! opt {
            ($name:literal, $ty:ty) => {
                // SAFETY: Symbol matches the exact Vulkan C signature `$ty`.
                unsafe {
                    load_device_fn_opt::<$ty>(get_proc, device, concat!($name, "\0").as_bytes())
                }
            };
        }

        Ok(Self {
            destroy_device: req!("vkDestroyDevice", sys::PFN_vkDestroyDevice),
            device_wait_idle: req!("vkDeviceWaitIdle", sys::PFN_vkDeviceWaitIdle),
            get_device_queue: req!("vkGetDeviceQueue", sys::PFN_vkGetDeviceQueue),
            queue_submit: req!("vkQueueSubmit", sys::PFN_vkQueueSubmit),
            queue_wait_idle: req!("vkQueueWaitIdle", sys::PFN_vkQueueWaitIdle),
            allocate_memory: req!("vkAllocateMemory", sys::PFN_vkAllocateMemory),
            free_memory: req!("vkFreeMemory", sys::PFN_vkFreeMemory),
            map_memory: req!("vkMapMemory", sys::PFN_vkMapMemory),
            unmap_memory: req!("vkUnmapMemory", sys::PFN_vkUnmapMemory),
            flush_mapped_memory_ranges: req!(
                "vkFlushMappedMemoryRanges",
                sys::PFN_vkFlushMappedMemoryRanges
            ),
            invalidate_mapped_memory_ranges: req!(
                "vkInvalidateMappedMemoryRanges",
                sys::PFN_vkInvalidateMappedMemoryRanges
            ),
            create_buffer: req!("vkCreateBuffer", sys::PFN_vkCreateBuffer),
            destroy_buffer: req!("vkDestroyBuffer", sys::PFN_vkDestroyBuffer),
            get_buffer_memory_requirements: req!(
                "vkGetBufferMemoryRequirements",
                sys::PFN_vkGetBufferMemoryRequirements
            ),
            bind_buffer_memory: req!("vkBindBufferMemory", sys::PFN_vkBindBufferMemory),
            create_image: req!("vkCreateImage", sys::PFN_vkCreateImage),
            destroy_image: req!("vkDestroyImage", sys::PFN_vkDestroyImage),
            get_image_memory_requirements: req!(
                "vkGetImageMemoryRequirements",
                sys::PFN_vkGetImageMemoryRequirements
            ),
            bind_image_memory: req!("vkBindImageMemory", sys::PFN_vkBindImageMemory),
            create_image_view: req!("vkCreateImageView", sys::PFN_vkCreateImageView),
            destroy_image_view: req!("vkDestroyImageView", sys::PFN_vkDestroyImageView),
            create_sampler: req!("vkCreateSampler", sys::PFN_vkCreateSampler),
            destroy_sampler: req!("vkDestroySampler", sys::PFN_vkDestroySampler),
            create_fence: req!("vkCreateFence", sys::PFN_vkCreateFence),
            destroy_fence: req!("vkDestroyFence", sys::PFN_vkDestroyFence),
            reset_fences: req!("vkResetFences", sys::PFN_vkResetFences),
            get_fence_status: req!("vkGetFenceStatus", sys::PFN_vkGetFenceStatus),
            wait_for_fences: req!("vkWaitForFences", sys::PFN_vkWaitForFences),
            create_semaphore: req!("vkCreateSemaphore", sys::PFN_vkCreateSemaphore),
            destroy_semaphore: req!("vkDestroySemaphore", sys::PFN_vkDestroySemaphore),
            create_shader_module: req!("vkCreateShaderModule", sys::PFN_vkCreateShaderModule),
            destroy_shader_module: req!("vkDestroyShaderModule", sys::PFN_vkDestroyShaderModule),
            create_render_pass: req!("vkCreateRenderPass", sys::PFN_vkCreateRenderPass),
            destroy_render_pass: req!("vkDestroyRenderPass", sys::PFN_vkDestroyRenderPass),
            create_framebuffer: req!("vkCreateFramebuffer", sys::PFN_vkCreateFramebuffer),
            destroy_framebuffer: req!("vkDestroyFramebuffer", sys::PFN_vkDestroyFramebuffer),
            create_descriptor_set_layout: req!(
                "vkCreateDescriptorSetLayout",
                sys::PFN_vkCreateDescriptorSetLayout
            ),
            destroy_descriptor_set_layout: req!(
                "vkDestroyDescriptorSetLayout",
                sys::PFN_vkDestroyDescriptorSetLayout
            ),
            create_descriptor_pool: req!("vkCreateDescriptorPool", sys::PFN_vkCreateDescriptorPool),
            destroy_descriptor_pool: req!(
                "vkDestroyDescriptorPool",
                sys::PFN_vkDestroyDescriptorPool
            ),
            reset_descriptor_pool: req!("vkResetDescriptorPool", sys::PFN_vkResetDescriptorPool),
            allocate_descriptor_sets: req!(
                "vkAllocateDescriptorSets",
                sys::PFN_vkAllocateDescriptorSets
            ),
            update_descriptor_sets: req!("vkUpdateDescriptorSets", sys::PFN_vkUpdateDescriptorSets),
            create_pipeline_layout: req!("vkCreatePipelineLayout", sys::PFN_vkCreatePipelineLayout),
            destroy_pipeline_layout: req!(
                "vkDestroyPipelineLayout",
                sys::PFN_vkDestroyPipelineLayout
            ),
            create_graphics_pipelines: req!(
                "vkCreateGraphicsPipelines",
                sys::PFN_vkCreateGraphicsPipelines
            ),
            create_compute_pipelines: req!(
                "vkCreateComputePipelines",
                sys::PFN_vkCreateComputePipelines
            ),
            destroy_pipeline: req!("vkDestroyPipeline", sys::PFN_vkDestroyPipeline),
            create_command_pool: req!("vkCreateCommandPool", sys::PFN_vkCreateCommandPool),
            destroy_command_pool: req!("vkDestroyCommandPool", sys::PFN_vkDestroyCommandPool),
            reset_command_pool: req!("vkResetCommandPool", sys::PFN_vkResetCommandPool),
            allocate_command_buffers: req!(
                "vkAllocateCommandBuffers",
                sys::PFN_vkAllocateCommandBuffers
            ),
            free_command_buffers: req!("vkFreeCommandBuffers", sys::PFN_vkFreeCommandBuffers),
            begin_command_buffer: req!("vkBeginCommandBuffer", sys::PFN_vkBeginCommandBuffer),
            end_command_buffer: req!("vkEndCommandBuffer", sys::PFN_vkEndCommandBuffer),
            reset_command_buffer: req!("vkResetCommandBuffer", sys::PFN_vkResetCommandBuffer),
            cmd_begin_render_pass: req!("vkCmdBeginRenderPass", sys::PFN_vkCmdBeginRenderPass),
            cmd_end_render_pass: req!("vkCmdEndRenderPass", sys::PFN_vkCmdEndRenderPass),
            cmd_bind_pipeline: req!("vkCmdBindPipeline", sys::PFN_vkCmdBindPipeline),
            cmd_set_viewport: req!("vkCmdSetViewport", sys::PFN_vkCmdSetViewport),
            cmd_set_scissor: req!("vkCmdSetScissor", sys::PFN_vkCmdSetScissor),
            cmd_bind_descriptor_sets: req!(
                "vkCmdBindDescriptorSets",
                sys::PFN_vkCmdBindDescriptorSets
            ),
            cmd_bind_vertex_buffers: req!(
                "vkCmdBindVertexBuffers",
                sys::PFN_vkCmdBindVertexBuffers
            ),
            cmd_bind_index_buffer: req!("vkCmdBindIndexBuffer", sys::PFN_vkCmdBindIndexBuffer),
            cmd_push_constants: req!("vkCmdPushConstants", sys::PFN_vkCmdPushConstants),
            cmd_draw: req!("vkCmdDraw", sys::PFN_vkCmdDraw),
            cmd_draw_indexed: req!("vkCmdDrawIndexed", sys::PFN_vkCmdDrawIndexed),
            cmd_dispatch: req!("vkCmdDispatch", sys::PFN_vkCmdDispatch),
            cmd_copy_buffer: req!("vkCmdCopyBuffer", sys::PFN_vkCmdCopyBuffer),
            cmd_copy_buffer_to_image: req!(
                "vkCmdCopyBufferToImage",
                sys::PFN_vkCmdCopyBufferToImage
            ),
            cmd_pipeline_barrier: req!("vkCmdPipelineBarrier", sys::PFN_vkCmdPipelineBarrier),
            create_swapchain_khr: opt!("vkCreateSwapchainKHR", sys::PFN_vkCreateSwapchainKHR),
            destroy_swapchain_khr: opt!("vkDestroySwapchainKHR", sys::PFN_vkDestroySwapchainKHR),
            get_swapchain_images_khr: opt!(
                "vkGetSwapchainImagesKHR",
                sys::PFN_vkGetSwapchainImagesKHR
            ),
            acquire_next_image_khr: opt!(
                "vkAcquireNextImageKHR",
                sys::PFN_vkAcquireNextImageKHR
            ),
            queue_present_khr: opt!("vkQueuePresentKHR", sys::PFN_vkQueuePresentKHR),
        })
    }
}

/// Safely converts a fixed-size NUL-terminated `[c_char]` array into a UTF-8 `String`.
pub(crate) fn c_char_array_to_string(buf: &[c_char]) -> String {
    let bytes: Vec<u8> = buf
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}
