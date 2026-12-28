//! The Vulkan backend: Vulkan 1.3 loaded at runtime from the system's loader. Dynamic rendering,
//! synchronization2, timeline semaphores, buffer device addresses and push descriptors are
//! required; ray tracing and presentation extensions are used when the device has them.

use std::ffi::{CStr, c_char, c_void};
use std::sync::Arc;

use crate::backend::{Acquired, Backend, Native, cast};
use crate::commands::CommandList;
use crate::device::{AdapterInfo, AdapterKind, BackendKind, Capabilities, DeviceOptions};
use crate::error::{Error, Result};
use crate::resource::{
    AccelDesc, BufferOptions, PipelineDesc, SamplerOptions, SurfaceOptions, TextureOptions,
};
use crate::sys::{Library, vulkan_library_names};
use crate::types::Format;
use crate::window::{DrmNode, NativeWindow};

mod accel;
mod instances;
mod pipelines;
mod record;
mod resources;
mod select;
mod shared;
mod surface;
mod sync;
mod vk;

use select::Reach;
pub(crate) use select::Target;
use shared::{Parts, RayTracingProps, Shared, SurfaceExtensions, check};
use vk::*;

pub(crate) struct VulkanBackend {
    shared: Arc<Shared>,
}

type GetProcAddr =
    unsafe extern "system" fn(*mut c_void, *const c_char) -> Option<unsafe extern "system" fn()>;

fn extensions_of(list: &[VkExtensionProperties]) -> Vec<String> {
    list.iter()
        .map(|e| {
            // SAFETY: the driver fills `extension_name` with a NUL-terminated string.
            unsafe { CStr::from_ptr(e.extension_name.as_ptr()) }
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

struct Loaded {
    library: Library,
    get_instance_proc_addr: GetProcAddr,
    global: GlobalFns,
}

fn load_library() -> Result<Loaded> {
    let library = Library::open(vulkan_library_names()).ok_or_else(|| Error::NoBackend {
        reason: "the Vulkan loader is not installed".into(),
    })?;
    // SAFETY: `vkGetInstanceProcAddr` has exactly the signature of `GetProcAddr`.
    let get_instance_proc_addr: GetProcAddr = unsafe { library.function(c"vkGetInstanceProcAddr") }
        .ok_or_else(|| Error::NoBackend {
            reason: "the Vulkan loader has no vkGetInstanceProcAddr".into(),
        })?;
    // SAFETY: the function loads global entry points with a null instance, as the spec allows.
    let global = unsafe { GlobalFns::load(get_instance_proc_addr, std::ptr::null_mut()) };
    Ok(Loaded {
        library,
        get_instance_proc_addr,
        global,
    })
}

fn enumerate<T: Clone>(
    mut call: impl FnMut(&mut u32, *mut T) -> i32,
    zero: T,
    name: &'static str,
) -> Result<Vec<T>> {
    let mut count = 0;
    check(name, call(&mut count, std::ptr::null_mut()))?;
    let mut items = vec![zero; count as usize];
    let code = call(&mut count, items.as_mut_ptr());
    if code != VK_INCOMPLETE {
        check(name, code)?;
    }
    items.truncate(count as usize);
    Ok(items)
}

struct InstanceInfo {
    instance: VkInstance,
    surfaces: SurfaceExtensions,
    debug_utils: bool,
}

static VALIDATION_LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

unsafe extern "system" fn validation_callback(
    _severity: u32,
    _kind: u32,
    data: *const VkDebugUtilsMessengerCallbackDataEXT,
    _user: *mut c_void,
) -> u32 {
    // SAFETY: the layer passes a valid callback data struct with a NUL-terminated message.
    let message = unsafe { CStr::from_ptr((*data).p_message) }
        .to_string_lossy()
        .into_owned();
    if let Ok(mut log) = VALIDATION_LOG.lock()
        && log.len() < 1000
    {
        log.push(message);
    }
    0
}

pub(crate) fn take_validation_messages() -> Vec<String> {
    VALIDATION_LOG
        .lock()
        .map(|mut log| std::mem::take(&mut *log))
        .unwrap_or_default()
}

fn load_direct_drivers(node: DrmNode) -> Vec<(Library, PFN_vkGetInstanceProcAddrLUNARG)> {
    let mut drivers = Vec::new();
    for path in crate::sys::vulkan_icd_libraries(node) {
        let Some(library) = Library::open(&[path.as_str()]) else {
            continue;
        };
        // SAFETY: `vk_icdGetInstanceProcAddr` / `vkGetInstanceProcAddr` have this signature.
        let get_proc: Option<PFN_vkGetInstanceProcAddrLUNARG> = unsafe {
            library
                .function(c"vk_icdGetInstanceProcAddr")
                .or_else(|| library.function(c"vkGetInstanceProcAddr"))
        };
        if let Some(get_proc) = get_proc {
            drivers.push((library, get_proc));
        }
    }
    drivers
}

fn direct_instance_extensions(drivers: &[PFN_vkGetInstanceProcAddrLUNARG]) -> Vec<String> {
    type EnumerateExts =
        unsafe extern "system" fn(*const c_char, *mut u32, *mut VkExtensionProperties) -> i32;
    let mut names = Vec::new();
    for &get_proc in drivers {
        // SAFETY: querying a global ICD entry point with a null instance is defined by the ICD spec.
        let symbol = unsafe {
            get_proc(
                std::ptr::null_mut(),
                c"vkEnumerateInstanceExtensionProperties".as_ptr(),
            )
        };
        if symbol.is_null() {
            continue;
        }
        // SAFETY: `symbol` is `vkEnumerateInstanceExtensionProperties` from the ICD.
        let enumerate_exts: EnumerateExts = unsafe { std::mem::transmute(symbol) };
        let Ok(list) = enumerate(
            |count, data| unsafe { enumerate_exts(std::ptr::null(), count, data) },
            VkExtensionProperties::zeroed(),
            "vkEnumerateInstanceExtensionProperties",
        ) else {
            continue;
        };
        for name in extensions_of(&list) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// Calls the loader's global functions, so it runs only inside `instances::create`.
fn create_instance(
    loaded: &Loaded,
    validation: bool,
    direct: &[PFN_vkGetInstanceProcAddrLUNARG],
) -> Result<InstanceInfo> {
    let global = &loaded.global;
    let names = if direct.is_empty() {
        // SAFETY: the standard two-call enumerations with matching buffers.
        let available = enumerate(
            |count, data| unsafe {
                global.enumerate_instance_extension_properties(std::ptr::null(), count, data)
            },
            VkExtensionProperties::zeroed(),
            "vkEnumerateInstanceExtensionProperties",
        )?;
        extensions_of(&available)
    } else {
        direct_instance_extensions(direct)
    };
    let has = |name: &str| names.iter().any(|n| n == name);
    let mut extensions: Vec<&CStr> = Vec::new();
    if !direct.is_empty() {
        extensions.push(c"VK_LUNARG_direct_driver_loading");
    }
    let mut surfaces = SurfaceExtensions::default();
    if has("VK_KHR_surface") {
        extensions.push(c"VK_KHR_surface");
        if has("VK_KHR_wayland_surface") {
            extensions.push(c"VK_KHR_wayland_surface");
            surfaces.wayland = true;
        }
        if has("VK_KHR_xlib_surface") {
            extensions.push(c"VK_KHR_xlib_surface");
            surfaces.xlib = true;
        }
    }
    let mut layers: Vec<&CStr> = Vec::new();
    let mut debug_utils = false;
    let mut sync_validation = false;
    if validation {
        // SAFETY: the standard two-call enumeration with a matching buffer.
        let available = enumerate(
            |count, data| unsafe { global.enumerate_instance_layer_properties(count, data) },
            VkLayerProperties::zeroed(),
            "vkEnumerateInstanceLayerProperties",
        )?;
        let found = available.iter().any(|l| {
            // SAFETY: the driver fills `layer_name` with a NUL-terminated string.
            unsafe { CStr::from_ptr(l.layer_name.as_ptr()) }.to_bytes()
                == b"VK_LAYER_KHRONOS_validation"
        });
        if found {
            layers.push(c"VK_LAYER_KHRONOS_validation");
            // SAFETY: the standard two-call enumeration of the layer's extensions.
            let layer_extensions = enumerate(
                |count, data| unsafe {
                    global.enumerate_instance_extension_properties(
                        c"VK_LAYER_KHRONOS_validation".as_ptr(),
                        count,
                        data,
                    )
                },
                VkExtensionProperties::zeroed(),
                "vkEnumerateInstanceExtensionProperties",
            )
            .unwrap_or_default();
            let layer_names = extensions_of(&layer_extensions);
            let layer_has = |name: &str| layer_names.iter().any(|n| n == name) || has(name);
            if layer_has("VK_EXT_debug_utils") {
                extensions.push(c"VK_EXT_debug_utils");
                debug_utils = true;
            }
            if layer_has("VK_EXT_validation_features") {
                extensions.push(c"VK_EXT_validation_features");
                sync_validation = true;
            }
        }
    }
    let extension_ptrs: Vec<*const c_char> = extensions.iter().map(|e| e.as_ptr()).collect();
    let layer_ptrs: Vec<*const c_char> = layers.iter().map(|l| l.as_ptr()).collect();
    let mut app = VkApplicationInfo::new();
    app.p_application_name = c"g1".as_ptr();
    app.p_engine_name = c"g1-gpu".as_ptr();
    app.api_version = VK_API_VERSION_1_3_VALUE;
    let enabled_features = [VK_VALIDATION_FEATURE_ENABLE_SYNCHRONIZATION_VALIDATION_EXT];
    let mut features = VkValidationFeaturesEXT::new();
    features.enabled_validation_feature_count = enabled_features.len() as u32;
    features.p_enabled_validation_features = enabled_features.as_ptr();
    let direct_infos: Vec<VkDirectDriverLoadingInfoLUNARG> = direct
        .iter()
        .map(|&get_proc| {
            let mut info = VkDirectDriverLoadingInfoLUNARG::new();
            info.pfn_get_instance_proc_addr = Some(get_proc);
            info
        })
        .collect();
    let mut loading_list = VkDirectDriverLoadingListLUNARG::new();
    loading_list.mode = VK_DIRECT_DRIVER_LOADING_MODE_EXCLUSIVE_LUNARG;
    loading_list.driver_count = direct_infos.len() as u32;
    loading_list.p_drivers = direct_infos.as_ptr();
    let mut info = VkInstanceCreateInfo::new();
    if sync_validation {
        info.p_next = (&features as *const VkValidationFeaturesEXT).cast();
    }
    if !direct_infos.is_empty() {
        loading_list.p_next = info.p_next;
        info.p_next = (&loading_list as *const VkDirectDriverLoadingListLUNARG).cast();
    }
    info.p_application_info = &app;
    info.enabled_layer_count = layer_ptrs.len() as u32;
    info.pp_enabled_layer_names = layer_ptrs.as_ptr();
    info.enabled_extension_count = extension_ptrs.len() as u32;
    info.pp_enabled_extension_names = extension_ptrs.as_ptr();
    let mut instance: VkInstance = std::ptr::null_mut();
    // SAFETY: `info` and the arrays it points to outlive the call.
    let code = unsafe { global.create_instance(&info, std::ptr::null(), &mut instance) };
    if code == VK_ERROR_INCOMPATIBLE_DRIVER {
        return Err(Error::NoBackend {
            reason: "no Vulkan driver is installed".into(),
        });
    }
    check("vkCreateInstance", code)?;
    Ok(InstanceInfo {
        instance,
        surfaces,
        debug_utils,
    })
}

fn device_kind(device_type: u32) -> AdapterKind {
    match device_type {
        VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU => AdapterKind::DiscreteGpu,
        VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU => AdapterKind::IntegratedGpu,
        VK_PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU => AdapterKind::VirtualGpu,
        VK_PHYSICAL_DEVICE_TYPE_CPU => AdapterKind::Cpu,
        _ => AdapterKind::Other,
    }
}

fn device_name(properties: &VkPhysicalDeviceProperties) -> String {
    // SAFETY: the driver fills `device_name` with a NUL-terminated string.
    unsafe { CStr::from_ptr(properties.device_name.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

fn physical_devices(ifns: &InstanceFns, instance: VkInstance) -> Result<Vec<VkPhysicalDevice>> {
    // SAFETY: the standard two-call enumeration with a matching buffer.
    enumerate(
        |count, data| unsafe { ifns.enumerate_physical_devices(instance, count, data) },
        std::ptr::null_mut(),
        "vkEnumeratePhysicalDevices",
    )
}

pub(crate) fn adapters() -> Result<Vec<AdapterInfo>> {
    let loaded = load_library()?;
    let info = instances::create(|| create_instance(&loaded, false, &[]))?;
    // SAFETY: the instance was just created.
    let ifns = unsafe { InstanceFns::load(instance_proc(&loaded), info.instance) };
    let result = physical_devices(&ifns, info.instance).map(|devices| {
        devices
            .iter()
            .enumerate()
            .map(|(index, device)| {
                let mut properties = VkPhysicalDeviceProperties2::new();
                // SAFETY: valid physical device and output struct.
                unsafe { ifns.get_physical_device_properties2(*device, &mut properties) };
                AdapterInfo {
                    index,
                    name: device_name(&properties.properties),
                    kind: device_kind(properties.properties.device_type),
                    backend: BackendKind::Vulkan,
                }
            })
            .collect()
    });
    let destroy_instance = ifns_destroy(&loaded, info.instance);
    instances::retire(destroy_instance, info.instance, Vec::new());
    result
}

fn instance_proc(
    loaded: &Loaded,
) -> unsafe extern "system" fn(VkInstance, *const c_char) -> Option<unsafe extern "system" fn()> {
    loaded.get_instance_proc_addr
}

fn ifns_destroy(loaded: &Loaded, instance: VkInstance) -> PFN_vkDestroyInstance {
    // SAFETY: `vkDestroyInstance` has this signature, and the instance is valid.
    let pointer =
        unsafe { (loaded.get_instance_proc_addr)(instance, c"vkDestroyInstance".as_ptr()) };
    // SAFETY: a valid instance always exports vkDestroyInstance.
    unsafe {
        std::mem::transmute::<Option<unsafe extern "system" fn()>, PFN_vkDestroyInstance>(pointer)
    }
}

struct Candidate {
    physical: VkPhysicalDevice,
    properties: VkPhysicalDeviceProperties,
    queue_family: u32,
    extensions: Vec<String>,
    score: (Reach, u32),
}

const REQUIRED_EXTENSIONS: &[&str] = &["VK_KHR_push_descriptor"];

fn queue_family(ifns: &InstanceFns, device: VkPhysicalDevice) -> Option<u32> {
    let mut count = 0;
    // SAFETY: the standard two-call enumeration.
    unsafe {
        ifns.get_physical_device_queue_family_properties(device, &mut count, std::ptr::null_mut())
    };
    let mut families = vec![VkQueueFamilyProperties::zeroed(); count as usize];
    // SAFETY: `families` has `count` entries.
    unsafe {
        ifns.get_physical_device_queue_family_properties(device, &mut count, families.as_mut_ptr())
    };
    let wanted = VK_QUEUE_GRAPHICS_BIT | VK_QUEUE_COMPUTE_BIT | VK_QUEUE_TRANSFER_BIT;
    families
        .iter()
        .position(|f| f.queue_flags & wanted == wanted)
        .map(|i| i as u32)
}

struct FeatureChain {
    f12: Box<VkPhysicalDeviceVulkan12Features>,
    f13: Box<VkPhysicalDeviceVulkan13Features>,
    accel: Box<VkPhysicalDeviceAccelerationStructureFeaturesKHR>,
    rt: Box<VkPhysicalDeviceRayTracingPipelineFeaturesKHR>,
    query: Box<VkPhysicalDeviceRayQueryFeaturesKHR>,
    base: Box<VkPhysicalDeviceFeatures2>,
}

impl FeatureChain {
    fn new() -> FeatureChain {
        let mut chain = FeatureChain {
            f12: Box::new(VkPhysicalDeviceVulkan12Features::new()),
            f13: Box::new(VkPhysicalDeviceVulkan13Features::new()),
            accel: Box::new(VkPhysicalDeviceAccelerationStructureFeaturesKHR::new()),
            rt: Box::new(VkPhysicalDeviceRayTracingPipelineFeaturesKHR::new()),
            query: Box::new(VkPhysicalDeviceRayQueryFeaturesKHR::new()),
            base: Box::new(VkPhysicalDeviceFeatures2::new()),
        };
        chain.base.p_next = (&mut *chain.f12 as *mut VkPhysicalDeviceVulkan12Features).cast();
        chain.f12.p_next = (&mut *chain.f13 as *mut VkPhysicalDeviceVulkan13Features).cast();
        chain.f13.p_next =
            (&mut *chain.accel as *mut VkPhysicalDeviceAccelerationStructureFeaturesKHR).cast();
        chain.accel.p_next =
            (&mut *chain.rt as *mut VkPhysicalDeviceRayTracingPipelineFeaturesKHR).cast();
        chain.rt.p_next = (&mut *chain.query as *mut VkPhysicalDeviceRayQueryFeaturesKHR).cast();
        chain
    }

    fn core_ok(&self) -> bool {
        self.f12.timeline_semaphore != 0
            && self.f12.buffer_device_address != 0
            && self.f12.uniform_buffer_standard_layout != 0
            && self.f13.synchronization2 != 0
            && self.f13.dynamic_rendering != 0
    }
}

pub(crate) fn open(options: &DeviceOptions, target: Option<Target>) -> Result<VulkanBackend> {
    if let Some(target) = target {
        let direct = load_direct_drivers(target.compositor);
        if !direct.is_empty()
            && let Ok(backend) = open_with_drivers(options, Some(target), direct)
        {
            return Ok(backend);
        }
    }
    open_with_drivers(options, target, Vec::new())
}

fn open_with_drivers(
    options: &DeviceOptions,
    target: Option<Target>,
    direct: Vec<(Library, PFN_vkGetInstanceProcAddrLUNARG)>,
) -> Result<VulkanBackend> {
    let loaded = load_library()?;
    let (drivers, get_procs): (Vec<Library>, Vec<PFN_vkGetInstanceProcAddrLUNARG>) =
        direct.into_iter().unzip();
    let InstanceInfo {
        instance,
        surfaces,
        debug_utils,
    } = instances::create(|| create_instance(&loaded, options.validation, &get_procs))?;
    // SAFETY: the instance was just created.
    let ifns = unsafe { InstanceFns::load(instance_proc(&loaded), instance) };
    let destroy_instance = ifns_destroy(&loaded, instance);
    let messenger = if debug_utils {
        create_messenger(&ifns, instance)
    } else {
        0
    };
    let opened = open_device(
        &loaded,
        instance,
        ifns,
        surfaces,
        options,
        target,
        destroy_instance,
    );
    match opened {
        Ok(mut parts) => {
            parts.drivers = drivers;
            parts.library = Some(loaded.library);
            parts.messenger = messenger;
            Ok(VulkanBackend {
                shared: Arc::new(Shared::new(parts)?),
            })
        }
        Err(error) => {
            instances::retire(destroy_instance, instance, drivers);
            Err(error)
        }
    }
}

fn create_messenger(ifns: &InstanceFns, instance: VkInstance) -> VkDebugUtilsMessengerEXT {
    let mut info = VkDebugUtilsMessengerCreateInfoEXT::new();
    info.message_severity = VK_DEBUG_UTILS_MESSAGE_SEVERITY_WARNING_BIT_EXT
        | VK_DEBUG_UTILS_MESSAGE_SEVERITY_ERROR_BIT_EXT;
    info.message_type = VK_DEBUG_UTILS_MESSAGE_TYPE_VALIDATION_BIT_EXT;
    info.pfn_user_callback = Some(validation_callback);
    let mut messenger = 0;
    // SAFETY: valid create info; the callback is a plain function.
    let code = unsafe {
        ifns.create_debug_utils_messenger_ext(instance, &info, std::ptr::null(), &mut messenger)
    };
    if code == VK_SUCCESS { messenger } else { 0 }
}

fn open_device(
    loaded: &Loaded,
    instance: VkInstance,
    ifns: InstanceFns,
    surfaces: SurfaceExtensions,
    options: &DeviceOptions,
    target: Option<Target>,
    destroy_instance_fn: PFN_vkDestroyInstance,
) -> Result<Parts> {
    let devices = physical_devices(&ifns, instance)?;
    let mut candidates = Vec::new();
    for (index, physical) in devices.iter().copied().enumerate() {
        if options.adapter.is_some_and(|wanted| wanted != index) {
            continue;
        }
        let mut properties = VkPhysicalDeviceProperties2::new();
        // SAFETY: valid physical device and output struct.
        unsafe { ifns.get_physical_device_properties2(physical, &mut properties) };
        let properties = properties.properties;
        if properties.api_version < VK_API_VERSION_1_3_VALUE {
            continue;
        }
        let Some(family) = queue_family(&ifns, physical) else {
            continue;
        };
        // SAFETY: the standard two-call enumeration.
        let Ok(list) = enumerate(
            |count, data| unsafe {
                ifns.enumerate_device_extension_properties(physical, std::ptr::null(), count, data)
            },
            VkExtensionProperties::zeroed(),
            "vkEnumerateDeviceExtensionProperties",
        ) else {
            continue;
        };
        let extensions = extensions_of(&list);
        if !REQUIRED_EXTENSIONS
            .iter()
            .all(|r| extensions.iter().any(|e| e == r))
        {
            continue;
        }
        let mut chain = FeatureChain::new();
        // SAFETY: the chain is a valid, correctly typed pNext chain.
        unsafe { ifns.get_physical_device_features2(physical, &mut *chain.base) };
        if !chain.core_ok() {
            continue;
        }
        let kind = device_kind(properties.device_type);
        let reach = match target {
            Some(target) => {
                let drm = extensions
                    .iter()
                    .any(|e| e == "VK_EXT_physical_device_drm")
                    .then(|| drm_nodes(&ifns, physical));
                let reach = select::reach(target.compositor, kind, drm);
                if target.strict && reach < Reach::Unknown {
                    continue;
                }
                reach
            }
            None => Reach::Compositor,
        };
        let score = select::score(reach, options.power, kind);
        candidates.push(Candidate {
            physical,
            properties,
            queue_family: family,
            extensions,
            score,
        });
    }
    let best = candidates
        .iter()
        .max_by_key(|c| c.score)
        .ok_or_else(|| Error::NoBackend {
            reason: match target {
                Some(target) if target.strict => "no Vulkan 1.3 device on the compositor's GPU with the features g1 needs".into(),
                _ => "no Vulkan 1.3 device with dynamic rendering, synchronization2, timeline semaphores and push descriptors".into(),
            },
        })?;
    create_device(
        loaded,
        instance,
        ifns,
        surfaces,
        best,
        options.ray_tracing,
        destroy_instance_fn,
    )
}

/// The primary and render nodes of a device that has `VK_EXT_physical_device_drm`.
fn drm_nodes(ifns: &InstanceFns, physical: VkPhysicalDevice) -> [Option<DrmNode>; 2] {
    let mut drm = VkPhysicalDeviceDrmPropertiesEXT::new();
    let mut properties = VkPhysicalDeviceProperties2::new();
    properties.p_next = (&mut drm as *mut VkPhysicalDeviceDrmPropertiesEXT).cast();
    // SAFETY: valid physical device and a correctly typed pNext chain.
    unsafe { ifns.get_physical_device_properties2(physical, &mut properties) };
    let node = |has: u32, major: i64, minor: i64| {
        (has != 0).then_some(DrmNode {
            major: major as u64,
            minor: minor as u64,
        })
    };
    [
        node(drm.has_primary, drm.primary_major, drm.primary_minor),
        node(drm.has_render, drm.render_major, drm.render_minor),
    ]
}

fn create_device(
    loaded: &Loaded,
    instance: VkInstance,
    ifns: InstanceFns,
    surfaces: SurfaceExtensions,
    candidate: &Candidate,
    ray_tracing: bool,
    destroy_instance_fn: PFN_vkDestroyInstance,
) -> Result<Parts> {
    let physical = candidate.physical;
    let mut supported = FeatureChain::new();
    // SAFETY: the chain is a valid, correctly typed pNext chain.
    unsafe { ifns.get_physical_device_features2(physical, &mut *supported.base) };
    let has = |name: &str| candidate.extensions.iter().any(|e| e == name);
    let accel = ray_tracing
        && has("VK_KHR_acceleration_structure")
        && has("VK_KHR_deferred_host_operations")
        && supported.accel.acceleration_structure != 0
        && supported.f12.buffer_device_address != 0;
    let rt_pipeline =
        accel && has("VK_KHR_ray_tracing_pipeline") && supported.rt.ray_tracing_pipeline != 0;
    let ray_query = accel && has("VK_KHR_ray_query") && supported.query.ray_query != 0;
    let swapchain = has("VK_KHR_swapchain");

    let mut enable = FeatureChain::new();
    enable.f12.timeline_semaphore = 1;
    enable.f12.buffer_device_address = 1;
    enable.f12.uniform_buffer_standard_layout = 1;
    enable.f13.synchronization2 = 1;
    enable.f13.dynamic_rendering = 1;
    enable.accel.acceleration_structure = u32::from(accel);
    enable.rt.ray_tracing_pipeline = u32::from(rt_pipeline);
    enable.query.ray_query = u32::from(ray_query);
    enable.base.features.sampler_anisotropy = supported.base.features.sampler_anisotropy;
    // Entries the device lacks are cut from the chain, so the driver never sees them.
    if !accel {
        enable.f13.p_next = std::ptr::null_mut();
    } else if !rt_pipeline {
        enable.accel.p_next = if ray_query {
            (&mut *enable.query as *mut VkPhysicalDeviceRayQueryFeaturesKHR).cast()
        } else {
            std::ptr::null_mut()
        };
    } else if !ray_query {
        enable.rt.p_next = std::ptr::null_mut();
    }

    let mut extensions: Vec<&CStr> = vec![c"VK_KHR_push_descriptor"];
    if swapchain {
        extensions.push(c"VK_KHR_swapchain");
    }
    if accel {
        extensions.push(c"VK_KHR_acceleration_structure");
        extensions.push(c"VK_KHR_deferred_host_operations");
    }
    if rt_pipeline {
        extensions.push(c"VK_KHR_ray_tracing_pipeline");
    }
    if ray_query {
        extensions.push(c"VK_KHR_ray_query");
    }
    let extension_ptrs: Vec<*const c_char> = extensions.iter().map(|e| e.as_ptr()).collect();
    let priority = 1.0f32;
    let mut queue_info = VkDeviceQueueCreateInfo::new();
    queue_info.queue_family_index = candidate.queue_family;
    queue_info.queue_count = 1;
    queue_info.p_queue_priorities = &priority;
    let mut info = VkDeviceCreateInfo::new();
    info.p_next = (&*enable.base as *const VkPhysicalDeviceFeatures2).cast();
    info.queue_create_info_count = 1;
    info.p_queue_create_infos = &queue_info;
    info.enabled_extension_count = extension_ptrs.len() as u32;
    info.pp_enabled_extension_names = extension_ptrs.as_ptr();
    let mut device: VkDevice = std::ptr::null_mut();
    // SAFETY: `info`, the feature chain, queue info and extension names outlive the call.
    let code = unsafe { ifns.create_device(physical, &info, std::ptr::null(), &mut device) };
    check("vkCreateDevice", code)?;

    // SAFETY: `vkGetDeviceProcAddr` has this signature.
    let get_device_proc: PFN_vkGetDeviceProcAddr = unsafe {
        std::mem::transmute::<Option<unsafe extern "system" fn()>, PFN_vkGetDeviceProcAddr>(
            (loaded.get_instance_proc_addr)(instance, c"vkGetDeviceProcAddr".as_ptr()),
        )
    };
    // SAFETY: the device was just created.
    let dfns = unsafe { DeviceFns::load(get_device_proc, device) };
    let mut queue: VkQueue = std::ptr::null_mut();
    // SAFETY: the family and index were requested in `queue_info`.
    unsafe { dfns.get_device_queue(device, candidate.queue_family, 0, &mut queue) };

    let mut memory = VkPhysicalDeviceMemoryProperties::zeroed();
    // SAFETY: valid physical device and output struct.
    unsafe { ifns.get_physical_device_memory_properties(physical, &mut memory) };

    let mut rt_props = VkPhysicalDeviceRayTracingPipelinePropertiesKHR::new();
    let mut accel_props = VkPhysicalDeviceAccelerationStructurePropertiesKHR::new();
    rt_props.p_next =
        (&mut accel_props as *mut VkPhysicalDeviceAccelerationStructurePropertiesKHR).cast();
    let mut properties = VkPhysicalDeviceProperties2::new();
    properties.p_next =
        (&mut rt_props as *mut VkPhysicalDeviceRayTracingPipelinePropertiesKHR).cast();
    // SAFETY: valid physical device and a correctly typed pNext chain.
    unsafe { ifns.get_physical_device_properties2(physical, &mut properties) };
    let limits = &candidate.properties.limits;
    let caps = Capabilities {
        backend: BackendKind::Vulkan,
        device_name: device_name(&candidate.properties),
        adapter_kind: device_kind(candidate.properties.device_type),
        max_push_constant_size: limits.max_push_constants_size,
        max_texture_size: limits.max_image_dimension2_d,
        max_workgroup_size: limits.max_compute_work_group_size,
        max_workgroup_invocations: limits.max_compute_work_group_invocations,
        acceleration_structures: accel,
        ray_query,
        ray_tracing_pipeline: rt_pipeline,
    };
    let rt = RayTracingProps {
        handle_size: rt_props.shader_group_handle_size,
        handle_alignment: rt_props.shader_group_handle_alignment.max(1),
        base_alignment: rt_props.shader_group_base_alignment.max(1),
        max_recursion_depth: rt_props.max_ray_recursion_depth,
        scratch_alignment: accel_props.min_acceleration_structure_scratch_offset_alignment,
    };
    Ok(Parts {
        instance,
        physical,
        device,
        queue,
        queue_family: candidate.queue_family,
        ifns,
        dfns,
        memory,
        caps,
        rt,
        has_swapchain: swapchain,
        surface_extensions: surfaces,
        destroy_instance_fn,
        drivers: Vec::new(),
        library: None,
        messenger: 0,
    })
}

impl Backend for VulkanBackend {
    fn capabilities(&self) -> &Capabilities {
        &self.shared.caps
    }

    fn create_buffer(&self, desc: &BufferOptions) -> Result<Box<dyn Native>> {
        Ok(Box::new(resources::create_buffer(&self.shared, desc)?))
    }

    fn write_buffer(&self, buffer: &dyn Native, offset: u64, data: &[u8]) -> Result<()> {
        resources::write_buffer(&self.shared, cast(buffer), offset, data)
    }

    fn read_buffer(&self, buffer: &dyn Native, offset: u64, out: &mut [u8]) -> Result<()> {
        resources::read_buffer(&self.shared, cast(buffer), offset, out)
    }

    fn create_texture(&self, desc: &TextureOptions) -> Result<Box<dyn Native>> {
        Ok(Box::new(resources::NativeTexture::new(&self.shared, desc)?))
    }

    fn write_texture(&self, texture: &dyn Native, mip: u32, data: &[u8]) -> Result<()> {
        resources::write_texture(&self.shared, cast(texture), mip, data)
    }

    fn read_texture(&self, texture: &dyn Native, mip: u32, out: &mut [u8]) -> Result<()> {
        resources::read_texture(&self.shared, cast(texture), mip, out)
    }

    fn create_sampler(&self, desc: &SamplerOptions) -> Result<Box<dyn Native>> {
        Ok(Box::new(resources::create_sampler(&self.shared, desc)?))
    }

    fn create_pipeline(&self, desc: &PipelineDesc) -> Result<Box<dyn Native>> {
        Ok(Box::new(pipelines::create_pipeline(&self.shared, desc)?))
    }

    fn create_acceleration_structure(&self, desc: &AccelDesc) -> Result<Box<dyn Native>> {
        Ok(Box::new(accel::create(&self.shared, desc)?))
    }

    fn create_surface(
        &self,
        window: &NativeWindow,
        desc: &SurfaceOptions,
    ) -> Result<Box<dyn Native>> {
        Ok(Box::new(surface::create(&self.shared, window, desc)?))
    }

    fn resize_surface(&self, surface: &dyn Native, width: u32, height: u32) -> Result<()> {
        cast::<surface::NativeSurface>(surface).resize(width, height);
        Ok(())
    }

    fn surface_format(&self, surface: &dyn Native) -> Result<Format> {
        cast::<surface::NativeSurface>(surface).format()
    }

    fn acquire(&self, surface: &dyn Native) -> Result<Acquired> {
        cast::<surface::NativeSurface>(surface).acquire()
    }

    fn present(&self, surface: &dyn Native, frame: &dyn Native) -> Result<()> {
        cast::<surface::NativeSurface>(surface).present(cast(frame))
    }

    fn validation_messages(&self) -> Vec<String> {
        take_validation_messages()
    }

    fn submit(&self, lists: &[&CommandList]) -> Result<u64> {
        record::submit(&self.shared, lists)
    }

    fn wait(&self, ticket: u64, timeout_ns: u64) -> Result<bool> {
        self.shared.collect();
        self.shared.wait(ticket, timeout_ns)
    }

    fn wait_idle(&self) -> Result<()> {
        self.shared.wait_idle()?;
        self.shared.collect();
        Ok(())
    }
}
