//! The fans and temperatures of NVIDIA cards, through the driver's library NVML. It is loaded when
//! the driver is, so computers without such a card don't need it.

use g1::uic::tr;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

const DRIVER: &str = "/proc/driver/nvidia/version";
const LIBRARY: &CStr = c"libnvidia-ml.so.1";
const RTLD_NOW: c_int = 2;
/// `NVML_TEMPERATURE_GPU`.
const CORE: c_uint = 0;
const NOT_SUPPORTED: c_int = 3;
const NO_PERMISSION: c_int = 4;

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

type Device = *mut c_void;

/// `nvmlPciInfo_t`.
#[repr(C)]
struct PciInfo {
    bus_id_legacy: [c_char; 16],
    domain: c_uint,
    bus: c_uint,
    device: c_uint,
    device_id: c_uint,
    subsystem_id: c_uint,
    bus_id: [c_char; 32],
}

/// `nvmlFanSpeedInfo_t`.
#[repr(C)]
struct FanSpeedInfo {
    version: c_uint,
    fan: c_uint,
    speed: c_uint,
}

/// The library's functions. Those that older drivers lack are optional.
struct Nvml {
    count: unsafe extern "C" fn(*mut c_uint) -> c_int,
    by_index: unsafe extern "C" fn(c_uint, *mut Device) -> c_int,
    pci: unsafe extern "C" fn(Device, *mut PciInfo) -> c_int,
    name: unsafe extern "C" fn(Device, *mut c_char, c_uint) -> c_int,
    temperature: unsafe extern "C" fn(Device, c_uint, *mut c_uint) -> c_int,
    fans: Option<unsafe extern "C" fn(Device, *mut c_uint) -> c_int>,
    fan_speed: Option<unsafe extern "C" fn(Device, c_uint, *mut c_uint) -> c_int>,
    fan_rpm: Option<unsafe extern "C" fn(Device, *mut FanSpeedInfo) -> c_int>,
    range: Option<unsafe extern "C" fn(Device, *mut c_uint, *mut c_uint) -> c_int>,
    set: Option<unsafe extern "C" fn(Device, c_uint, c_uint) -> c_int>,
    set_default: Option<unsafe extern "C" fn(Device, c_uint) -> c_int>,
}

static NVML: Mutex<Option<Nvml>> = Mutex::new(None);

/// A card with its place on the PCI bus as sysfs writes it.
#[derive(Debug, Clone)]
pub(super) struct Card {
    pub(super) slot: String,
    pub(super) name: String,
    pub(super) temperature: Option<u32>,
    pub(super) fans: Vec<CardFan>,
}

#[derive(Debug, Clone)]
pub(super) struct CardFan {
    pub(super) percent: Option<u32>,
    pub(super) rpm: Option<u32>,
    pub(super) slowest: u32,
}

/// The function at `symbol`.
///
/// # Safety
///
/// `F` is the type of a pointer to that function.
unsafe fn function<F: Copy>(symbol: *mut c_void) -> F {
    const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
    // SAFETY: both are pointers of one size, and the caller vouches for the type.
    unsafe { std::mem::transmute_copy(&symbol) }
}

impl Nvml {
    fn load() -> Option<Nvml> {
        // SAFETY: the name is a C string. The library stays loaded.
        let library = unsafe { dlopen(LIBRARY.as_ptr(), RTLD_NOW) };
        if library.is_null() {
            return None;
        }
        let find = |name: &str| {
            let name = CString::new(name).ok()?;
            // SAFETY: the handle is of a loaded library and the name is a C string.
            let symbol = unsafe { dlsym(library, name.as_ptr()) };
            (!symbol.is_null()).then_some(symbol)
        };
        // SAFETY: every type is that of the function in nvml.h.
        unsafe {
            let init: unsafe extern "C" fn() -> c_int = function(find("nvmlInit_v2")?);
            let nvml = Nvml {
                count: function(find("nvmlDeviceGetCount_v2")?),
                by_index: function(find("nvmlDeviceGetHandleByIndex_v2")?),
                pci: function(find("nvmlDeviceGetPciInfo_v3")?),
                name: function(find("nvmlDeviceGetName")?),
                temperature: function(find("nvmlDeviceGetTemperature")?),
                fans: find("nvmlDeviceGetNumFans").map(|f| function(f)),
                fan_speed: find("nvmlDeviceGetFanSpeed_v2").map(|f| function(f)),
                fan_rpm: find("nvmlDeviceGetFanSpeedRPM").map(|f| function(f)),
                range: find("nvmlDeviceGetMinMaxFanSpeed").map(|f| function(f)),
                set: find("nvmlDeviceSetFanSpeed_v2").map(|f| function(f)),
                set_default: find("nvmlDeviceSetDefaultFanSpeed_v2").map(|f| function(f)),
            };
            (init() == 0).then_some(nvml)
        }
    }

    fn devices(&self) -> Vec<(String, Device)> {
        let mut count = 0;
        // SAFETY: `count` outlives the call.
        if unsafe { (self.count)(&mut count) } != 0 {
            return Vec::new();
        }
        let mut found = Vec::new();
        for index in 0..count {
            let mut device: Device = std::ptr::null_mut();
            let mut pci = PciInfo {
                bus_id_legacy: [0; 16],
                domain: 0,
                bus: 0,
                device: 0,
                device_id: 0,
                subsystem_id: 0,
                bus_id: [0; 32],
            };
            // SAFETY: both places outlive the calls, and `device` is one the library gave.
            let known = unsafe {
                (self.by_index)(index, &mut device) == 0 && (self.pci)(device, &mut pci) == 0
            };
            if known {
                let slot = format!("{:04x}:{:02x}:{:02x}.0", pci.domain, pci.bus, pci.device);
                found.push((slot, device));
            }
        }
        found
    }

    fn card(&self, slot: String, device: Device) -> Card {
        let mut name = [0 as c_char; 96];
        let mut temperature = 0;
        let mut count = 0;
        let (mut slowest, mut fastest) = (0, 100);
        // SAFETY: `device` is from this library, the places outlive the calls, and the library ends
        // the name with a zero within the length it is given.
        let (name, temperature) = unsafe {
            let named = (self.name)(device, name.as_mut_ptr(), name.len() as c_uint) == 0;
            let read = (self.temperature)(device, CORE, &mut temperature) == 0;
            if let Some(fans) = self.fans
                && fans(device, &mut count) != 0
            {
                count = 0;
            }
            if let Some(range) = self.range
                && range(device, &mut slowest, &mut fastest) != 0
            {
                slowest = 0;
            }
            let name = named.then(|| CStr::from_ptr(name.as_ptr()).to_string_lossy().into_owned());
            (name, read.then_some(temperature))
        };
        let fans = (0..count)
            .map(|fan| {
                let mut percent = 0;
                let mut info = FanSpeedInfo {
                    version: size_of::<FanSpeedInfo>() as c_uint | 1 << 24,
                    fan,
                    speed: 0,
                };
                // SAFETY: as above, and `info` carries its version.
                let (percent_read, rpm_read) = unsafe {
                    (
                        self.fan_speed
                            .is_some_and(|read| read(device, fan, &mut percent) == 0),
                        self.fan_rpm
                            .is_some_and(|read| read(device, &mut info) == 0),
                    )
                };
                CardFan {
                    percent: percent_read.then_some(percent),
                    rpm: rpm_read.then_some(info.speed),
                    slowest: slowest.min(100),
                }
            })
            .collect();
        Card {
            slot,
            name: name.unwrap_or_else(|| tr!("NVIDIA graphics card")),
            temperature,
            fans,
        }
    }
}

/// Runs `job` with the library, if the driver and the library are there.
fn with<T>(job: impl FnOnce(&Nvml) -> T) -> Option<T> {
    let mut nvml = NVML.lock().unwrap_or_else(PoisonError::into_inner);
    if nvml.is_none() && Path::new(DRIVER).exists() {
        *nvml = Nvml::load();
    }
    nvml.as_ref().map(job)
}

/// Reading them wakes a card that sleeps.
pub(super) fn cards() -> Vec<Card> {
    with(|nvml| {
        nvml.devices()
            .into_iter()
            .map(|(slot, device)| nvml.card(slot, device))
            .collect()
    })
    .unwrap_or_default()
}

/// Sets the speed of a fan in percent, or has the card decide with `None`. Needs root.
pub(super) fn set(slot: &str, fan: u32, percent: Option<u32>) -> Result<(), String> {
    let code = with(|nvml| {
        let (_, device) = nvml.devices().into_iter().find(|(at, _)| at == slot)?;
        // SAFETY: `device` is from this library.
        unsafe {
            match percent {
                Some(percent) => nvml.set.map(|set| set(device, fan, percent)),
                None => nvml.set_default.map(|set| set(device, fan)),
            }
        }
    })
    .ok_or(tr!("NVIDIA's driver isn't loaded"))?;
    match code {
        Some(0) => Ok(()),
        Some(NO_PERMISSION) => Err("the driver refuses it without root".into()),
        Some(NOT_SUPPORTED) => Err("this graphics card doesn't let its fans be set".into()),
        Some(code) => Err(tr!(
            "NVIDIA's driver answered with error {code}",
            code = code
        )),
        None => Err("this NVIDIA driver can't set fans".into()),
    }
}
