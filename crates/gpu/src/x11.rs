//! The scale of X11 programs, which `tess-shell` finds out and launchers pass on to the programs
//! that read it from their environment. See `docs/desktop/x11.md`.

use std::io;
use std::path::PathBuf;

/// Kept for the session, since a launcher's own environment is as old as the launcher.
fn file() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(PathBuf::from(runtime).join("tess-x11-scale"))
}

fn parse(text: &str) -> Option<f32> {
    let scale = text.trim().parse().ok()?;
    (0.5..=8.0).contains(&scale).then_some(scale)
}

/// What X11 programs multiply their sizes by, or nothing where `tess-shell` hasn't said.
pub fn x11_scale() -> Option<f32> {
    parse(&std::fs::read_to_string(file()?).ok()?)
}

/// Tells launchers the scale.
pub fn set_x11_scale(scale: f32) -> io::Result<()> {
    let file = file().ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR is not set"))?;
    g1::fs::write_atomic(&file, scale.to_string().as_bytes()).map_err(io::Error::other)
}

/// The dots per inch that stand for `scale` on X11 and in Windows, where 96 is unscaled.
pub fn dpi(scale: f32) -> u32 {
    (96.0 * scale).round() as u32
}

/// The scale in whole steps, for programs that know no others. Rounded down, since their text
/// follows [`dpi`] and grows them the rest of the way.
pub fn whole_scale(scale: f32) -> u32 {
    (scale as u32).max(1)
}

/// The variables of programs that take the scale from nowhere else: Steam and Java.
pub fn x11_environment(scale: f32) -> [(&'static str, String); 2] {
    [
        ("STEAM_FORCE_DESKTOPUI_SCALING", scale.to_string()),
        ("J2D_UISCALE", whole_scale(scale).to_string()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_becomes_what_each_program_reads() {
        assert_eq!((dpi(1.0), dpi(1.25), dpi(2.0)), (96, 120, 192));
        assert_eq!([0.5, 1.75, 2.0, 3.5].map(whole_scale), [1, 1, 2, 3]);
        let [steam, java] = x11_environment(1.25);
        assert_eq!(steam, ("STEAM_FORCE_DESKTOPUI_SCALING", "1.25".into()));
        assert_eq!(java, ("J2D_UISCALE", "1".into()));
    }

    #[test]
    fn a_broken_file_gives_no_scale() {
        assert_eq!(parse("1.25\n"), Some(1.25));
        for text in ["", "big", "NaN", "0", "-1", "100"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
