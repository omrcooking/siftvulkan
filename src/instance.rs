//! Vulkan instance, physical device enumeration, and `VK_EXT_debug_utils` messenger.

use std::ffi::{c_char, c_void, CStr, CString};
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::sync::Arc;

use crate::error::{Result, VulkanError};
use crate::flags::{
    DebugMessageTypeFlags, DebugSeverityFlags, MemoryHeapFlags, MemoryPropertyFlags, QueueFlags,
};
use crate::loader::{c_char_array_to_string, Entry, InstanceFn, VulkanLibrary};
use crate::sys;
use crate::types::{ApiVersion, Extent3D, PhysicalDeviceType};

/// Metadata describing an available Vulkan layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerInfo {
    /// Layer name (e.g. `"VK_LAYER_KHRONOS_validation"`).
    pub name: String,
    /// Specification version implemented by this layer.
    pub spec_version: ApiVersion,
    /// Layer implementation version number.
    pub implementation_version: u32,
    /// Human-readable description of the layer.
    pub description: String,
}

/// Metadata describing an available Vulkan instance or device extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionInfo {
    /// Extension name (e.g. `"VK_KHR_swapchain"`).
    pub name: String,
    /// Extension specification revision.
    pub spec_version: u32,
}

/// Configuration descriptor for creating a Vulkan [`Instance`].
#[derive(Debug, Clone)]
pub struct InstanceDesc {
    /// Application name reported to the Vulkan driver.
    pub app_name: String,
    /// Application version.
    pub app_version: ApiVersion,
    /// Engine name reported to the Vulkan driver.
    pub engine_name: String,
    /// Engine version.
    pub engine_version: ApiVersion,
    /// Target Vulkan API version (defaults to [`ApiVersion::V1_2`]).
    pub api_version: ApiVersion,
    /// Instance layers to enable.
    pub enabled_layers: Vec<String>,
    /// Instance extensions to enable.
    pub enabled_extensions: Vec<String>,
}

impl Default for InstanceDesc {
    fn default() -> Self {
        Self {
            app_name: "siftvulkan-app".to_string(),
            app_version: ApiVersion::new(0, 1, 0),
            engine_name: "siftvulkan".to_string(),
            engine_version: ApiVersion::new(0, 1, 0),
            api_version: ApiVersion::V1_2,
            enabled_layers: Vec::new(),
            enabled_extensions: Vec::new(),
        }
    }
}

impl InstanceDesc {
    /// Creates a new [`InstanceDesc`] with the specified application name.
    pub fn new(app_name: impl Into<String>) -> Self {
        Self {
            app_name: app_name.into(),
            ..Self::default()
        }
    }

    /// Sets the target Vulkan API version.
    pub fn with_api_version(mut self, version: ApiVersion) -> Self {
        self.api_version = version;
        self
    }

    /// Enables the Khronos validation layer (`VK_LAYER_KHRONOS_validation`)
    /// and the `VK_EXT_debug_utils` extension.
    pub fn with_validation(mut self) -> Self {
        let layer = "VK_LAYER_KHRONOS_validation".to_string();
        if !self.enabled_layers.contains(&layer) {
            self.enabled_layers.push(layer);
        }
        let ext = "VK_EXT_debug_utils".to_string();
        if !self.enabled_extensions.contains(&ext) {
            self.enabled_extensions.push(ext);
        }
        self
    }

    /// Adds an instance extension to enable.
    pub fn with_extension(mut self, extension: impl Into<String>) -> Self {
        let ext = extension.into();
        if !self.enabled_extensions.contains(&ext) {
            self.enabled_extensions.push(ext);
        }
        self
    }

    /// Adds an instance layer to enable.
    pub fn with_layer(mut self, layer: impl Into<String>) -> Self {
        let l = layer.into();
        if !self.enabled_layers.contains(&l) {
            self.enabled_layers.push(l);
        }
        self
    }
}

/// Shared inner ownership for `VkInstance` so child objects keep the instance and loader alive.
pub(crate) struct InstanceInner {
    pub(crate) _lib: Arc<VulkanLibrary>,
    pub(crate) handle: sys::VkInstance,
    pub(crate) fns: InstanceFn,
}

// SAFETY: `VkInstance` and its immutable dispatch table are safe to share across threads;
// destruction occurs exactly once when the final `Arc<InstanceInner>` drops.
unsafe impl Send for InstanceInner {}
unsafe impl Sync for InstanceInner {}

impl Drop for InstanceInner {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: All child objects (`Device`, `Surface`, `DebugMessenger`) hold an
            // `Arc<InstanceInner>`, guaranteeing they are destroyed before `vkDestroyInstance`.
            unsafe { (self.fns.destroy_instance)(self.handle, ptr::null()) };
        }
    }
}

/// Safe, RAII-managed Vulkan instance (`VkInstance`).
#[derive(Clone)]
pub struct Instance {
    pub(crate) inner: Arc<InstanceInner>,
}

impl fmt::Debug for Instance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Instance")
            .field("handle", &self.inner.handle)
            .finish()
    }
}

impl Instance {
    /// Creates a new Vulkan [`Instance`] from an [`Entry`] and [`InstanceDesc`].
    pub fn new(entry: &Entry, desc: &InstanceDesc) -> Result<Self> {
        let app_name = CString::new(desc.app_name.as_str()).map_err(|_| {
            VulkanError::InvalidString {
                context: "InstanceDesc::app_name",
            }
        })?;
        let engine_name = CString::new(desc.engine_name.as_str()).map_err(|_| {
            VulkanError::InvalidString {
                context: "InstanceDesc::engine_name",
            }
        })?;

        let layer_cstrings: Vec<CString> = desc
            .enabled_layers
            .iter()
            .map(|s| {
                CString::new(s.as_str()).map_err(|_| VulkanError::InvalidString {
                    context: "InstanceDesc::enabled_layers",
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let layer_ptrs: Vec<*const c_char> = layer_cstrings.iter().map(|s| s.as_ptr()).collect();

        let ext_cstrings: Vec<CString> = desc
            .enabled_extensions
            .iter()
            .map(|s| {
                CString::new(s.as_str()).map_err(|_| VulkanError::InvalidString {
                    context: "InstanceDesc::enabled_extensions",
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let ext_ptrs: Vec<*const c_char> = ext_cstrings.iter().map(|s| s.as_ptr()).collect();

        let enabled_layer_count = u32::try_from(layer_ptrs.len()).map_err(|_| {
            VulkanError::IntegerOverflow {
                context: "InstanceDesc::enabled_layers",
            }
        })?;
        let enabled_extension_count = u32::try_from(ext_ptrs.len()).map_err(|_| {
            VulkanError::IntegerOverflow {
                context: "InstanceDesc::enabled_extensions",
            }
        })?;

        let app_info = sys::VkApplicationInfo {
            sType: sys::VK_STRUCTURE_TYPE_APPLICATION_INFO,
            pNext: ptr::null(),
            pApplicationName: app_name.as_ptr(),
            applicationVersion: desc.app_version.raw(),
            pEngineName: engine_name.as_ptr(),
            engineVersion: desc.engine_version.raw(),
            apiVersion: desc.api_version.raw(),
        };

        let create_info = sys::VkInstanceCreateInfo {
            sType: sys::VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,
            pNext: ptr::null(),
            flags: 0,
            pApplicationInfo: &app_info,
            enabledLayerCount: enabled_layer_count,
            ppEnabledLayerNames: if layer_ptrs.is_empty() {
                ptr::null()
            } else {
                layer_ptrs.as_ptr()
            },
            enabledExtensionCount: enabled_extension_count,
            ppEnabledExtensionNames: if ext_ptrs.is_empty() {
                ptr::null()
            } else {
                ext_ptrs.as_ptr()
            },
        };

        let mut handle: sys::VkInstance = ptr::null_mut();
        // SAFETY: All pointers in `create_info` remain valid for the duration of `vkCreateInstance`.
        let res = unsafe { (entry.create_instance)(&create_info, ptr::null(), &mut handle) };
        VulkanError::check_vk("vkCreateInstance", res)?;
        if handle.is_null() {
            return Err(VulkanError::NullHandle {
                context: "vkCreateInstance",
            });
        }

        // SAFETY: `handle` is a valid newly created `VkInstance`.
        let fns = match unsafe { InstanceFn::load(entry.lib.get_instance_proc_addr, handle) } {
            Ok(f) => f,
            Err(e) => {
                // Best-effort cleanup if dispatch loading failed
                if let Some(destroy) = unsafe {
                    crate::loader::load_instance_fn_opt::<sys::PFN_vkDestroyInstance>(
                        entry.lib.get_instance_proc_addr,
                        handle,
                        b"vkDestroyInstance\0",
                    )
                } {
                    // SAFETY: `handle` is valid and has no live children.
                    unsafe { destroy(handle, ptr::null()) };
                }
                return Err(e);
            }
        };

        Ok(Self {
            inner: Arc::new(InstanceInner {
                _lib: Arc::clone(&entry.lib),
                handle,
                fns,
            }),
        })
    }

    /// Enumerates all Vulkan physical devices (GPUs / software renderers) on the system.
    pub fn enumerate_physical_devices(&self) -> Result<Vec<PhysicalDevice>> {
        let mut count = 0u32;
        // SAFETY: Querying physical device count with null output array.
        let res = unsafe {
            (self.inner.fns.enumerate_physical_devices)(
                self.inner.handle,
                &mut count,
                ptr::null_mut(),
            )
        };
        VulkanError::check_vk("vkEnumeratePhysicalDevices", res)?;
        if count == 0 {
            return Ok(Vec::new());
        }

        let mut raw = vec![ptr::null_mut(); count as usize];
        // SAFETY: `raw` has capacity for `count` `VkPhysicalDevice` handles.
        let res = unsafe {
            (self.inner.fns.enumerate_physical_devices)(
                self.inner.handle,
                &mut count,
                raw.as_mut_ptr(),
            )
        };
        VulkanError::check_vk("vkEnumeratePhysicalDevices", res)?;
        raw.truncate(count as usize);

        let mut devices = Vec::with_capacity(raw.len());
        for handle in raw {
            if !handle.is_null() {
                devices.push(PhysicalDevice::from_handle(Arc::clone(&self.inner), handle));
            }
        }
        Ok(devices)
    }

    /// Selects the highest-priority available physical device
    /// (Discrete GPU > Integrated GPU > Virtual GPU > CPU > Other).
    pub fn select_best_physical_device(&self) -> Result<PhysicalDevice> {
        let mut devices = self.enumerate_physical_devices()?;
        if devices.is_empty() {
            return Err(VulkanError::NoSuitablePhysicalDevice);
        }
        devices.sort_by_key(|d| match d.info().device_type {
            PhysicalDeviceType::DiscreteGpu => 0u8,
            PhysicalDeviceType::IntegratedGpu => 1,
            PhysicalDeviceType::VirtualGpu => 2,
            PhysicalDeviceType::Cpu => 3,
            PhysicalDeviceType::Other => 4,
        });
        // `devices` is guaranteed non-empty by the check above.
        devices
            .into_iter()
            .next()
            .ok_or(VulkanError::NoSuitablePhysicalDevice)
    }

    /// Creates a `VK_EXT_debug_utils` messenger that invokes `callback` on validation/debug events.
    ///
    /// Requires the `VK_EXT_debug_utils` instance extension to be enabled.
    pub fn create_debug_messenger<F>(
        &self,
        severity: DebugSeverityFlags,
        message_type: DebugMessageTypeFlags,
        callback: F,
    ) -> Result<DebugMessenger>
    where
        F: Fn(DebugSeverityFlags, DebugMessageTypeFlags, &str) + Send + Sync + 'static,
    {
        let create_fn = self.inner.fns.create_debug_utils_messenger_ext.ok_or(
            VulkanError::UnsupportedFeature {
                feature: "VK_EXT_debug_utils (vkCreateDebugUtilsMessengerEXT)",
            },
        )?;
        let destroy_fn = self.inner.fns.destroy_debug_utils_messenger_ext.ok_or(
            VulkanError::UnsupportedFeature {
                feature: "VK_EXT_debug_utils (vkDestroyDebugUtilsMessengerEXT)",
            },
        )?;

        let boxed: Box<DebugCallbackBox> = Box::new(DebugCallbackBox {
            func: Box::new(callback),
        });
        let user_data = Box::into_raw(boxed).cast::<c_void>();

        let create_info = sys::VkDebugUtilsMessengerCreateInfoEXT {
            sType: sys::VK_STRUCTURE_TYPE_DEBUG_UTILS_MESSENGER_CREATE_INFO_EXT,
            pNext: ptr::null(),
            flags: 0,
            messageSeverity: severity.bits(),
            messageType: message_type.bits(),
            pfnUserCallback: Some(debug_utils_trampoline),
            pUserData: user_data,
        };

        let mut handle: sys::VkDebugUtilsMessengerEXT = sys::VK_NULL_HANDLE;
        // SAFETY: `create_info` and `user_data` are valid; `user_data` is reclaimed on error or Drop.
        let res = unsafe { create_fn(self.inner.handle, &create_info, ptr::null(), &mut handle) };
        if let Err(e) = VulkanError::check_vk("vkCreateDebugUtilsMessengerEXT", res) {
            // SAFETY: Vulkan did not register the messenger, so we reclaim `user_data` immediately.
            unsafe { drop(Box::from_raw(user_data.cast::<DebugCallbackBox>())) };
            return Err(e);
        }

        Ok(DebugMessenger {
            instance: Arc::clone(&self.inner),
            handle,
            destroy_fn,
            user_data: user_data.cast::<DebugCallbackBox>(),
        })
    }

    /// Returns the raw `VkInstance` handle for interoperability.
    #[inline]
    pub fn raw_handle(&self) -> *mut c_void {
        self.inner.handle
    }
}

type DebugCallbackFn = Box<dyn Fn(DebugSeverityFlags, DebugMessageTypeFlags, &str) + Send + Sync>;

struct DebugCallbackBox {
    func: DebugCallbackFn,
}

unsafe extern "system" fn debug_utils_trampoline(
    message_severity: sys::VkFlags,
    message_types: sys::VkFlags,
    p_callback_data: *const sys::VkDebugUtilsMessengerCallbackDataEXT,
    p_user_data: *mut c_void,
) -> sys::VkBool32 {
    if p_user_data.is_null() || p_callback_data.is_null() {
        return sys::VK_FALSE;
    }
    // Catch any Rust panic so it never unwinds across the C FFI boundary.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `p_user_data` points to a live `DebugCallbackBox` owned by `DebugMessenger`.
        let cb = unsafe { &*(p_user_data.cast::<DebugCallbackBox>()) };
        // SAFETY: `p_callback_data` is guaranteed non-null above and provided by the Vulkan loader.
        let data = unsafe { &*p_callback_data };
        let msg = if data.pMessage.is_null() {
            ""
        } else {
            // SAFETY: Vulkan guarantees `pMessage` is a valid NUL-terminated C string when non-null.
            unsafe { CStr::from_ptr(data.pMessage) }
                .to_str()
                .unwrap_or("<non-utf8 debug message>")
        };
        (cb.func)(
            DebugSeverityFlags::from_bits_raw(message_severity),
            DebugMessageTypeFlags::from_bits_raw(message_types),
            msg,
        );
    }));
    sys::VK_FALSE
}

/// RAII wrapper for a `VK_EXT_debug_utils` messenger (`VkDebugUtilsMessengerEXT`).
pub struct DebugMessenger {
    instance: Arc<InstanceInner>,
    handle: sys::VkDebugUtilsMessengerEXT,
    destroy_fn: sys::PFN_vkDestroyDebugUtilsMessengerEXT,
    user_data: *mut DebugCallbackBox,
}

// SAFETY: The callback is `Send + Sync` and `user_data` is only freed after unregistering the messenger.
unsafe impl Send for DebugMessenger {}
unsafe impl Sync for DebugMessenger {}

impl fmt::Debug for DebugMessenger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DebugMessenger")
            .field("handle", &self.handle)
            .finish()
    }
}

impl Drop for DebugMessenger {
    fn drop(&mut self) {
        if self.handle != sys::VK_NULL_HANDLE {
            // SAFETY: `self.instance.handle` is alive and `self.handle` is valid.
            unsafe { (self.destroy_fn)(self.instance.handle, self.handle, ptr::null()) };
        }
        if !self.user_data.is_null() {
            // SAFETY: Messenger has been destroyed above, so Vulkan will never invoke the callback again.
            unsafe { drop(Box::from_raw(self.user_data)) };
        }
    }
}

/// Properties of a physical device queue family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueFamilyInfo {
    /// Zero-based queue family index.
    pub index: u32,
    /// Supported queue operations.
    pub flags: QueueFlags,
    /// Number of queues available in this family.
    pub queue_count: u32,
    /// Number of meaningful timestamp bits.
    pub timestamp_valid_bits: u32,
    /// Minimum granularity for image transfer operations.
    pub min_image_transfer_granularity: Extent3D,
}

/// Properties of a physical device memory type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryTypeInfo {
    /// Zero-based memory type index.
    pub index: u32,
    /// Memory property flags (`DEVICE_LOCAL`, `HOST_VISIBLE`, etc.).
    pub properties: MemoryPropertyFlags,
    /// Index into `PhysicalDeviceInfo::memory_heaps`.
    pub heap_index: u32,
}

/// Properties of a physical device memory heap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryHeapInfo {
    /// Heap size in bytes.
    pub size: u64,
    /// Heap flags (`DEVICE_LOCAL`, etc.).
    pub flags: MemoryHeapFlags,
}

/// High-level metadata and key hardware limits of a [`PhysicalDevice`].
#[derive(Debug, Clone)]
pub struct PhysicalDeviceInfo {
    /// Human-readable GPU/device name.
    pub name: String,
    /// PCI vendor ID (e.g. `0x10DE` NVIDIA, `0x1002` AMD, `0x8086` Intel).
    pub vendor_id: u32,
    /// PCI device ID.
    pub device_id: u32,
    /// Highest Vulkan API version supported by this device.
    pub api_version: ApiVersion,
    /// Driver-specific version number.
    pub driver_version: u32,
    /// Hardware classification.
    pub device_type: PhysicalDeviceType,
    /// Maximum 2D image dimension supported.
    pub max_image_dimension_2d: u32,
    /// Maximum push constant block size in bytes.
    pub max_push_constants_size: u32,
    /// Maximum sampler anisotropy factor.
    pub max_sampler_anisotropy: f32,
    /// Whether hardware anisotropic texture filtering is supported.
    pub sampler_anisotropy_supported: bool,
    /// Whether non-solid polygon fill modes (wireframe/point) are supported.
    pub fill_mode_non_solid_supported: bool,
    /// Whether wide lines are supported.
    pub wide_lines_supported: bool,
    /// Alignment granularity for non-coherent host memory flush/invalidate.
    pub non_coherent_atom_size: u64,
    /// Minimum uniform buffer offset alignment.
    pub min_uniform_buffer_offset_alignment: u64,
    /// Available queue families.
    pub queue_families: Vec<QueueFamilyInfo>,
    /// Available memory types.
    pub memory_types: Vec<MemoryTypeInfo>,
    /// Available memory heaps.
    pub memory_heaps: Vec<MemoryHeapInfo>,
}

/// Handle to a Vulkan physical device (`VkPhysicalDevice`) with cached properties.
#[derive(Clone)]
pub struct PhysicalDevice {
    pub(crate) instance: Arc<InstanceInner>,
    pub(crate) handle: sys::VkPhysicalDevice,
    info: PhysicalDeviceInfo,
    pub(crate) raw_memory_properties: sys::VkPhysicalDeviceMemoryProperties,
}

// SAFETY: `VkPhysicalDevice` is an immutable child of `VkInstance` safe to query from any thread.
unsafe impl Send for PhysicalDevice {}
unsafe impl Sync for PhysicalDevice {}

impl fmt::Debug for PhysicalDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhysicalDevice")
            .field("name", &self.info.name)
            .field("device_type", &self.info.device_type)
            .field("api_version", &self.info.api_version)
            .finish()
    }
}

impl PhysicalDevice {
    fn from_handle(instance: Arc<InstanceInner>, handle: sys::VkPhysicalDevice) -> Self {
        let mut props = std::mem::MaybeUninit::<sys::VkPhysicalDeviceProperties>::zeroed();
        // SAFETY: `handle` is valid and `props` is properly sized for `VkPhysicalDeviceProperties`.
        let props = unsafe {
            (instance.fns.get_physical_device_properties)(handle, props.as_mut_ptr());
            props.assume_init()
        };

        let mut features = sys::VkPhysicalDeviceFeatures::default();
        // SAFETY: `handle` is valid and `features` is properly sized for `VkPhysicalDeviceFeatures`.
        unsafe {
            (instance.fns.get_physical_device_features)(handle, &mut features);
        }

        let mut mem_props =
            std::mem::MaybeUninit::<sys::VkPhysicalDeviceMemoryProperties>::zeroed();
        // SAFETY: `handle` is valid and `mem_props` is properly sized.
        let mem_props = unsafe {
            (instance.fns.get_physical_device_memory_properties)(handle, mem_props.as_mut_ptr());
            mem_props.assume_init()
        };

        let mut qf_count = 0u32;
        // SAFETY: Querying queue family count with null output pointer.
        unsafe {
            (instance.fns.get_physical_device_queue_family_properties)(
                handle,
                &mut qf_count,
                ptr::null_mut(),
            );
        }
        let mut raw_qfs = vec![sys::VkQueueFamilyProperties::default(); qf_count as usize];
        if qf_count > 0 {
            // SAFETY: `raw_qfs` has capacity for `qf_count` entries.
            unsafe {
                (instance.fns.get_physical_device_queue_family_properties)(
                    handle,
                    &mut qf_count,
                    raw_qfs.as_mut_ptr(),
                );
            }
            raw_qfs.truncate(qf_count as usize);
        }

        let queue_families: Vec<QueueFamilyInfo> = raw_qfs
            .into_iter()
            .enumerate()
            .map(|(idx, qf)| QueueFamilyInfo {
                index: idx as u32,
                flags: QueueFlags::from_bits_raw(qf.queueFlags),
                queue_count: qf.queueCount,
                timestamp_valid_bits: qf.timestampValidBits,
                min_image_transfer_granularity: qf.minImageTransferGranularity,
            })
            .collect();

        let mem_type_count = (mem_props.memoryTypeCount as usize).min(sys::VK_MAX_MEMORY_TYPES);
        let memory_types = (0..mem_type_count)
            .map(|i| MemoryTypeInfo {
                index: i as u32,
                properties: MemoryPropertyFlags::from_bits_raw(
                    mem_props.memoryTypes[i].propertyFlags,
                ),
                heap_index: mem_props.memoryTypes[i].heapIndex,
            })
            .collect();

        let mem_heap_count = (mem_props.memoryHeapCount as usize).min(sys::VK_MAX_MEMORY_HEAPS);
        let memory_heaps = (0..mem_heap_count)
            .map(|i| MemoryHeapInfo {
                size: mem_props.memoryHeaps[i].size,
                flags: MemoryHeapFlags::from_bits_raw(mem_props.memoryHeaps[i].flags),
            })
            .collect();

        let info = PhysicalDeviceInfo {
            name: c_char_array_to_string(&props.deviceName),
            vendor_id: props.vendorID,
            device_id: props.deviceID,
            api_version: ApiVersion::from_raw(props.apiVersion),
            driver_version: props.driverVersion,
            device_type: PhysicalDeviceType::from_raw(props.deviceType),
            max_image_dimension_2d: props.limits.maxImageDimension2D,
            max_push_constants_size: props.limits.maxPushConstantsSize,
            max_sampler_anisotropy: props.limits.maxSamplerAnisotropy,
            sampler_anisotropy_supported: features.samplerAnisotropy == sys::VK_TRUE,
            fill_mode_non_solid_supported: features.fillModeNonSolid == sys::VK_TRUE,
            wide_lines_supported: features.wideLines == sys::VK_TRUE,
            non_coherent_atom_size: props.limits.nonCoherentAtomSize.max(1),
            min_uniform_buffer_offset_alignment: props.limits.minUniformBufferOffsetAlignment.max(1),
            queue_families,
            memory_types,
            memory_heaps,
        };

        Self {
            instance,
            handle,
            info,
            raw_memory_properties: mem_props,
        }
    }

    /// Returns cached hardware properties, limits, queue families, and memory layout.
    #[inline]
    pub fn info(&self) -> &PhysicalDeviceInfo {
        &self.info
    }

    /// Finds the first queue family index whose flags contain `required`.
    pub fn find_queue_family(&self, required: QueueFlags) -> Option<u32> {
        self.info
            .queue_families
            .iter()
            .find(|qf| qf.queue_count > 0 && qf.flags.contains(required))
            .map(|qf| qf.index)
    }

    /// Finds a memory type index satisfying both `type_bits` and `required_flags`.
    pub fn find_memory_type(
        &self,
        type_bits: u32,
        required_flags: MemoryPropertyFlags,
    ) -> Result<u32> {
        for mt in &self.info.memory_types {
            let bit = 1u32.checked_shl(mt.index).unwrap_or(0);
            if (type_bits & bit) != 0 && mt.properties.contains(required_flags) {
                return Ok(mt.index);
            }
        }
        Err(VulkanError::NoSuitableMemoryType {
            type_bits,
            required_flags: required_flags.bits(),
        })
    }

    /// Enumerates all device extensions supported by this physical device.
    pub fn enumerate_extensions(&self) -> Result<Vec<ExtensionInfo>> {
        let mut count = 0u32;
        // SAFETY: Querying device extension count with null layer name and null output array.
        let res = unsafe {
            (self.instance.fns.enumerate_device_extension_properties)(
                self.handle,
                ptr::null(),
                &mut count,
                ptr::null_mut(),
            )
        };
        VulkanError::check_vk("vkEnumerateDeviceExtensionProperties", res)?;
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
        // SAFETY: `raw` has capacity for `count` entries.
        let res = unsafe {
            (self.instance.fns.enumerate_device_extension_properties)(
                self.handle,
                ptr::null(),
                &mut count,
                raw.as_mut_ptr(),
            )
        };
        VulkanError::check_vk("vkEnumerateDeviceExtensionProperties", res)?;
        raw.truncate(count as usize);

        Ok(raw
            .into_iter()
            .map(|p| ExtensionInfo {
                name: c_char_array_to_string(&p.extensionName),
                spec_version: p.specVersion,
            })
            .collect())
    }

    /// Returns the raw `VkPhysicalDevice` handle for interoperability.
    #[inline]
    pub fn raw_handle(&self) -> *mut c_void {
        self.handle
    }
}
