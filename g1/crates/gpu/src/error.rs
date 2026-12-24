//! The error type shared by every part of `g1-gpu`.

g1_core::error! {
    /// What can go wrong while using the GPU.
    pub enum Error {
        /// No graphics backend could be started on this machine.
        NoBackend { reason: String } => "no GPU backend is available: {reason}",
        /// The device lacks a feature the call needs; `Capabilities` tells which are present.
        Unsupported { what: &'static str } => "{what} is not supported by this device",
        /// The GPU or the host ran out of memory.
        OutOfMemory => "out of GPU memory",
        /// The device was removed or reset by the driver.
        DeviceLost => "the GPU device was lost",
        /// The window surface can't be used any more.
        SurfaceLost => "the window surface was lost",
        /// An argument breaks a documented rule (size, range, usage flags, ...).
        InvalidArgument { message: String } => "invalid argument: {message}",
        /// A shader or entry point doesn't fit the call it was given to.
        Shader { message: String } => "shader error: {message}",
        /// The graphics API reported a failure.
        Backend { call: &'static str, code: i32 } => "{call} failed with code {code}",
        /// A window could not be created or used.
        Window { message: String } => "window error: {message}",
        /// A wait ran out of time.
        Timeout => "timed out waiting for the GPU",
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn invalid(message: impl Into<String>) -> Error {
    Error::InvalidArgument {
        message: message.into(),
    }
}
