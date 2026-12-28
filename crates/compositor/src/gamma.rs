//! Gamma control: programs that make the colors of monitors warmer or darker, such as night lights.

use std::io::Read;
use std::os::fd::OwnedFd;

use smithay::output::Output;
use smithay::reexports::rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use smithay::reexports::wayland_protocols_wlr::gamma_control::v1::server::zwlr_gamma_control_manager_v1::{
    self, ZwlrGammaControlManagerV1,
};
use smithay::reexports::wayland_protocols_wlr::gamma_control::v1::server::zwlr_gamma_control_v1::{
    self, ZwlrGammaControlV1,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle, Resource};

use crate::state::State;
use crate::wayland::Trusted;

/// The colors of one monitor, which belong to one program.
pub(crate) struct Gamma {
    control: ZwlrGammaControlV1,
    output: String,
    size: usize,
    /// Red, green and blue after each other. Empty until the program sends them.
    ramps: Vec<u16>,
}

pub(crate) fn offer(dh: &DisplayHandle) {
    dh.create_global::<State, ZwlrGammaControlManagerV1, _>(1, Trusted);
}
crate::offer_trusted!(ZwlrGammaControlManagerV1, |_, _, _| {});

/// The three ramps in a file, if it has exactly as much as it should.
fn read_ramps(file: OwnedFd, size: usize) -> Option<Vec<u16>> {
    // A pipe that nobody writes to would stop the desktop.
    let flags = fcntl_getfl(&file).ok()?;
    fcntl_setfl(&file, flags | OFlags::NONBLOCK).ok()?;
    let mut bytes = Vec::new();
    let most = size as u64 * 6 + 1;
    std::fs::File::from(file)
        .take(most)
        .read_to_end(&mut bytes)
        .ok()?;
    let (values, _) = bytes.as_chunks::<2>();
    let fits = bytes.len() == size * 6;
    fits.then(|| values.iter().map(|b| u16::from_ne_bytes(*b)).collect())
}

/// Ramps that change nothing.
fn plain(size: usize) -> Vec<u16> {
    let last = size.max(2) - 1;
    let ramp = (0..size).map(|n| (n * 65535 / last) as u16);
    ramp.clone().chain(ramp.clone()).chain(ramp).collect()
}

/// Ramps that show only a part of each color.
fn tinted(ramps: &[u16], tint: [f64; 3]) -> Vec<u16> {
    let size = (ramps.len() / 3).max(1);
    let of = |(ramp, part): (&[u16], f64)| {
        let last = (size - 1) as f64;
        let own = ramp.to_vec();
        let at = move |n: usize| (n as f64 * part).clamp(0., last);
        (0..size).map(move |n| {
            let (low, rest) = (at(n) as usize, at(n).fract());
            let (a, b) = (f64::from(own[low]), f64::from(own[(low + 1).min(size - 1)]));
            (a + (b - a) * rest).round() as u16
        })
    };
    ramps.chunks_exact(size).zip(tint).flat_map(of).collect()
}

impl State {
    /// Gives a monitor the colors that programs want it to have.
    pub(crate) fn show_colors(&mut self, output: &str) -> bool {
        let own = self
            .gammas
            .iter()
            .find(|g| g.output == output && !g.ramps.is_empty());
        let Some(size) = self.backend.gamma_size(output) else {
            return false;
        };
        let ramps = own.map_or_else(|| plain(size), |own| own.ramps.clone());
        let ramps = tinted(&ramps, self.tint_of(output));
        let (r, rest) = ramps.split_at(ramps.len() / 3);
        let (g, b) = rest.split_at(rest.len() / 2);
        self.backend.set_gamma(output, [r, g, b])
    }

    /// Gives monitors their colors again after they were set up.
    pub(crate) fn keep_gamma(&mut self) {
        let names: Vec<String> = self.screens.iter().map(|s| s.output.name()).collect();
        for name in names {
            let own = self
                .gammas
                .iter()
                .any(|g| g.output == name && !g.ramps.is_empty());
            if own || self.tint_of(&name) != [1.; 3] {
                self.show_colors(&name);
            }
        }
    }

    fn end_gamma(&mut self, control: &ZwlrGammaControlV1) {
        if let Some(at) = self.gammas.iter().position(|g| g.control == *control) {
            let gamma = self.gammas.remove(at);
            self.show_colors(&gamma.output);
        }
    }
}

impl Dispatch<ZwlrGammaControlManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwlrGammaControlManagerV1,
        request: zwlr_gamma_control_manager_v1::Request,
        (): &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        let zwlr_gamma_control_manager_v1::Request::GetGammaControl { id, output } = request else {
            return;
        };
        let control = init.init(id, ());
        let name = Output::from_resource(&output)
            .map(|output| output.name())
            .unwrap_or_default();
        let taken = state.gammas.iter().any(|g| g.output == name);
        match state.backend.gamma_size(&name).filter(|_| !taken) {
            Some(size) => {
                control.gamma_size(size as u32);
                state.gammas.push(Gamma {
                    control,
                    output: name,
                    size,
                    ramps: Vec::new(),
                });
            }
            None => control.failed(),
        }
    }
}

impl Dispatch<ZwlrGammaControlV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        control: &ZwlrGammaControlV1,
        request: zwlr_gamma_control_v1::Request,
        (): &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let zwlr_gamma_control_v1::Request::SetGamma { fd } = request else {
            return;
        };
        let Some(gamma) = state.gammas.iter_mut().find(|g| g.control == *control) else {
            return;
        };
        let Some(ramps) = read_ramps(fd, gamma.size) else {
            control.post_error(
                zwlr_gamma_control_v1::Error::InvalidGamma,
                "the ramps don't have the size of the monitor",
            );
            return;
        };
        gamma.ramps = ramps;
        let output = gamma.output.clone();
        if !state.show_colors(&output) {
            control.failed();
            state.end_gamma(control);
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, control: &ZwlrGammaControlV1, (): &()) {
        state.end_gamma(control);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Seek, Write};

    use super::*;

    #[test]
    fn ramps_need_the_size_of_the_monitor() {
        let file = |bytes: usize| {
            let path =
                std::env::temp_dir().join(format!("tess-gamma-{}-{bytes}", std::process::id()));
            let mut file = std::fs::File::options()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)
                .expect("file");
            let _ = std::fs::remove_file(path);
            file.write_all(&vec![1; bytes]).expect("bytes");
            file.rewind().expect("start");
            OwnedFd::from(file)
        };
        assert_eq!(read_ramps(file(24), 4), Some(vec![0x0101; 12]));
        assert_eq!(read_ramps(file(22), 4), None);
        assert_eq!(read_ramps(file(26), 4), None);
        assert_eq!(
            plain(3),
            [0, 32767, 65535, 0, 32767, 65535, 0, 32767, 65535]
        );
    }
}
