//! Systems without DRM and evdev.

use g1_ui::View;

use crate::{BootOptions, Error, Outcome};

pub(crate) fn run(_: &mut dyn View, _: BootOptions) -> Result<Outcome, Error> {
    Err(Error::Unsupported)
}

pub(crate) fn restore_console() {}
