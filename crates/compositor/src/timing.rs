//! How a monitor is driven in modes it doesn't list itself.

use drm_ffi::drm_mode_modeinfo as Raw;

const POSITIVE_H: u32 = 1;
const NEGATIVE_H: u32 = 2;
const POSITIVE_V: u32 = 4;
const NEGATIVE_V: u32 = 8;
const INTERLACED: u32 = 16;
/// The kernel's word for a mode the owner made.
const OWN: u32 = 32;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Timing {
    /// In kHz.
    clock: u32,
    /// The picture, the start and end of the sync pulse, and everything.
    across: [u16; 4],
    down: [u16; 4],
    flags: u32,
}

impl Timing {
    /// By VESA's rules for screens without a cathode ray (CVT with reduced blanking).
    pub(crate) fn reduced(w: i32, h: i32, rate: f64) -> Option<Timing> {
        let (width, height) = (u16::try_from(w).ok()?, u16::try_from(h).ok()?);
        let rate = if rate > 0. { rate } else { 60. };
        if width < 64 || height < 64 || !(10. ..=1000.).contains(&rate) {
            return None;
        }
        let pulse = match (w * 3 == h * 4, w * 9 == h * 16, w * 10 == h * 16) {
            (true, _, _) => 4,
            (_, true, _) => 5,
            (_, _, true) => 6,
            _ => 10,
        };
        // The blank lines take 460 µs at least.
        let line = (1e6 / rate - 460.) / f64::from(h);
        if line <= 0. {
            return None;
        }
        let blank = ((460. / line) as u16 + 1).max(3 + pulse + 6);
        let all = (width.checked_add(160)?, height.checked_add(blank)?);
        let clock = rate * f64::from(all.0) * f64::from(all.1) / 1000.;
        Some(Timing {
            clock: (clock / 250.) as u32 * 250,
            across: [width, width + 48, width + 80, all.0],
            down: [height, height + 3, height + 3 + pulse, all.1],
            flags: POSITIVE_H | NEGATIVE_V,
        })
    }

    /// Reads what follows `modeline`: the clock in MHz, eight numbers and the polarities.
    pub(crate) fn read(text: &str) -> Option<Timing> {
        let mut words = text.split_whitespace();
        let clock: f64 = words.next()?.parse().ok()?;
        let mut sides = [0u16; 8];
        for side in &mut sides {
            *side = words.next()?.parse().ok()?;
        }
        let [a, b, c, d, e, f, g, h] = sides;
        let mut flags = 0;
        for word in words {
            flags |= match word.to_ascii_lowercase().as_str() {
                "+hsync" => POSITIVE_H,
                "-hsync" => NEGATIVE_H,
                "+vsync" => POSITIVE_V,
                "-vsync" => NEGATIVE_V,
                "interlace" => INTERLACED,
                _ => return None,
            };
        }
        let (across, down) = ([a, b, c, d], [e, f, g, h]);
        let grows = |sides: [u16; 4]| sides[0] > 0 && sides.is_sorted() && sides[3] > sides[0];
        (clock > 0. && clock < 1e7 && grows(across) && grows(down)).then_some(Timing {
            clock: (clock * 1000.).round() as u32,
            across,
            down,
            flags,
        })
    }

    pub(crate) fn raw(&self) -> Raw {
        let ([w, x1, x2, x3], [h, y1, y2, y3]) = (self.across, self.down);
        let rate = f64::from(self.clock) * 1000. / f64::from(x3) / f64::from(y3);
        let mut raw = Raw {
            clock: self.clock,
            hdisplay: w,
            hsync_start: x1,
            hsync_end: x2,
            htotal: x3,
            vdisplay: h,
            vsync_start: y1,
            vsync_end: y2,
            vtotal: y3,
            vrefresh: rate.round() as u32,
            flags: self.flags,
            type_: OWN,
            ..Raw::default()
        };
        let name = format!("{w}x{h}");
        for (to, from) in raw.name.iter_mut().zip(name.bytes()) {
            *to = from as _;
        }
        raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn made_modes_are_those_of_cvt() {
        // As `cvt -r 1920 1080 60` prints it, and `cvt -r 2560 1440 60`.
        let full = Timing::read("138.50 1920 1968 2000 2080 1080 1083 1088 1111 +hsync -vsync");
        assert_eq!(Timing::reduced(1920, 1080, 60.), full);
        let large = Timing::read("241.50 2560 2608 2640 2720 1440 1443 1448 1481 +hsync -vsync");
        assert_eq!(Timing::reduced(2560, 1440, 0.), large);
        assert_eq!(Timing::reduced(70_000, 1080, 60.), None);
        assert_eq!(Timing::reduced(1920, 1080, 5000.), None);
        assert_eq!(Timing::read("138.50 1920 1968 2000 2080 1080"), None);
        assert_eq!(full.map(|t| t.raw().vrefresh), Some(60));
    }
}
