//! `Device`: the connection to a GPU. Everything else is created from it.

use std::sync::Arc;
use std::time::Duration;

use crate::backend::Backend;
use crate::commands::CommandList;
use crate::error::{Error, Result};
use crate::vulkan::Target;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackendKind {
    /// The best backend the platform offers.
    #[default]
    Auto,
    Vulkan,
    /// OpenGL 4.3 core with compute and rasterization.
    OpenGl,
    /// OpenGL 3.3 core for rasterization on older drivers and virtual machines.
    OpenGlCompat,
    /// A backend that keeps resources in host memory and runs copies only. For tests without a GPU;
    /// `Auto` never picks it.
    Null,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PowerPreference {
    #[default]
    HighPerformance,
    LowPower,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdapterKind {
    DiscreteGpu,
    IntegratedGpu,
    VirtualGpu,
    Cpu,
    #[default]
    Other,
}

#[derive(Clone, Debug)]
pub struct AdapterInfo {
    pub index: usize,
    pub name: String,
    pub kind: AdapterKind,
    pub backend: BackendKind,
}

#[derive(Clone, Debug, Default)]
pub struct DeviceOptions {
    pub backend: BackendKind,
    pub power: PowerPreference,
    /// An index from `Device::adapters`; overrides `power`.
    pub adapter: Option<usize>,
    /// The device draws to windows. On a Wayland desktop it is then opened on the GPU the
    /// compositor draws on, and `Auto` uses OpenGL when Vulkan can't; `adapter` overrides that.
    pub present: bool,
    /// Turns on ray tracing and ray queries where the GPU has them. Drivers can take tens of
    /// megabytes of memory for them, so without this the `Capabilities` say there are none.
    pub ray_tracing: bool,
    /// Asks the driver for API validation (Vulkan: the Khronos validation layer, when installed).
    pub validation: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Capabilities {
    pub backend: BackendKind,
    pub device_name: String,
    pub adapter_kind: AdapterKind,
    pub max_push_constant_size: u32,
    pub max_texture_size: u32,
    pub max_workgroup_size: [u32; 3],
    /// Zero on OpenGL compatibility devices, which only support rasterization.
    pub max_workgroup_invocations: u32,
    /// `Blas`, `Tlas` and acceleration structure bindings (needs `DeviceOptions::ray_tracing`).
    pub acceleration_structures: bool,
    /// `ray_query` intrinsics in any shader stage (needs `acceleration_structures`).
    pub ray_query: bool,
    /// Ray tracing pipelines: `trace_rays` with raygen, miss and hit shaders.
    pub ray_tracing_pipeline: bool,
}

pub(crate) struct DeviceInner {
    pub(crate) backend: Box<dyn Backend>,
}

#[derive(Clone)]
pub struct Device {
    pub(crate) inner: Arc<DeviceInner>,
}

/// A handle to submitted work.
pub struct Submission {
    device: Device,
    ticket: u64,
}

impl Submission {
    pub fn wait(&self) -> Result<()> {
        self.device
            .backend()
            .wait(self.ticket, u64::MAX)
            .map(|_| ())
    }

    /// `Ok(false)` when the time ran out before the GPU finished.
    pub fn wait_timeout(&self, timeout: Duration) -> Result<bool> {
        let nanos = u64::try_from(timeout.as_nanos()).unwrap_or(u64::MAX);
        self.device.backend().wait(self.ticket, nanos)
    }

    pub fn is_done(&self) -> Result<bool> {
        self.device.backend().wait(self.ticket, 0)
    }
}

impl Device {
    pub fn open(options: DeviceOptions) -> Result<Device> {
        // The compositor may reject what another GPU draws, which ends the program.
        let compositor = (options.present
            && options.adapter.is_none()
            && matches!(options.backend, BackendKind::Auto | BackendKind::Vulkan))
        .then(crate::window::compositor_device)
        .flatten();
        let vulkan = |strict| {
            let target = compositor.map(|compositor| Target { compositor, strict });
            crate::vulkan::open(&options, target)
                .map(|backend| Box::new(backend) as Box<dyn Backend>)
        };
        let backend: Box<dyn Backend> = match options.backend {
            BackendKind::Null => Box::new(crate::null::NullBackend::new()),
            BackendKind::Vulkan => vulkan(false)?,
            BackendKind::OpenGl | BackendKind::OpenGlCompat => {
                Box::new(crate::opengl::open(&options)?)
            }
            BackendKind::Auto => {
                let opened = first_working(
                    || vulkan(true),
                    || Ok(Box::new(crate::opengl::open(&options)?) as Box<dyn Backend>),
                );
                // Without OpenGL, a Vulkan device off the compositor's GPU is still worth a try.
                match opened {
                    Err(error) if compositor.is_some() => vulkan(false).map_err(|_| error)?,
                    opened => opened?,
                }
            }
        };
        Ok(Device {
            inner: Arc::new(DeviceInner { backend }),
        })
    }

    /// The GPUs a backend can see, by the index `DeviceOptions::adapter` takes.
    pub fn adapters(backend: BackendKind) -> Result<Vec<AdapterInfo>> {
        match backend {
            BackendKind::Vulkan => crate::vulkan::adapters(),
            BackendKind::OpenGl | BackendKind::OpenGlCompat => crate::opengl::adapters(backend),
            BackendKind::Auto => match crate::vulkan::adapters() {
                Ok(adapters) if !adapters.is_empty() => Ok(adapters),
                _ => crate::opengl::adapters(backend),
            },
            BackendKind::Null => Ok(Vec::new()),
        }
    }

    pub fn capabilities(&self) -> &Capabilities {
        self.backend().capabilities()
    }

    pub fn submit(&self, list: &CommandList) -> Result<Submission> {
        self.submit_all(&[list])
    }

    /// Runs the lists in order.
    pub fn submit_all(&self, lists: &[&CommandList]) -> Result<Submission> {
        for list in lists {
            list.validate()?;
        }
        let ticket = self.backend().submit(lists)?;
        Ok(Submission {
            device: self.clone(),
            ticket,
        })
    }

    /// What the validation layer reported since the last call; empty unless the device was opened
    /// with `DeviceOptions::validation` and the layer is installed. Messages are shared by every
    /// device of the process.
    pub fn validation_messages(&self) -> Vec<String> {
        self.backend().validation_messages()
    }

    pub fn wait_idle(&self) -> Result<()> {
        self.backend().wait_idle()
    }

    pub(crate) fn backend(&self) -> &dyn Backend {
        &*self.inner.backend
    }
}

/// What `vulkan` opens, or when it fails in any way, what `opengl` does. A Vulkan loader can be
/// installed and still fail anywhere, as with drivers that don't work in a virtual machine.
fn first_working<T>(
    vulkan: impl FnOnce() -> Result<T>,
    opengl: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let reason = |error: Error| match error {
        Error::NoBackend { reason } => reason,
        other => other.to_string(),
    };
    vulkan().or_else(|first| {
        opengl().map_err(|second| Error::NoBackend {
            reason: format!("Vulkan: {}; OpenGL: {}", reason(first), reason(second)),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed_call() -> Result<u32> {
        Err(Error::Backend {
            call: "vkEnumeratePhysicalDevices",
            code: -3,
        })
    }

    #[test]
    fn any_vulkan_failure_falls_back_to_opengl() {
        assert!(matches!(first_working(failed_call, || Ok(2)), Ok(2)));
        assert!(matches!(first_working(|| Ok(1), || Ok(2)), Ok(1)));
    }

    #[test]
    fn two_failures_name_both() {
        let none = || {
            Err(Error::NoBackend {
                reason: "no OpenGL device".into(),
            })
        };
        let Err(Error::NoBackend { reason }) = first_working(failed_call, none) else {
            panic!("expected no backend");
        };
        assert_eq!(
            reason,
            "Vulkan: vkEnumeratePhysicalDevices failed with code -3; OpenGL: no OpenGL device"
        );
    }
}
