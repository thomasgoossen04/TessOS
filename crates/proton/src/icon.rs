//! The icon inside a Windows program, as a picture.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use g1::ui::Image;

const SHOWN: u32 = 64;

fn run(program: &str, arguments: &[&str], input: &Path, dir: &Path) {
    // Both tools complain about parts of a file they skip, so only what they wrote counts.
    let _ = Command::new(program)
        .args(arguments)
        .arg("-o")
        .arg(dir)
        .arg(input)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn written(dir: &Path, ending: &str) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == ending))
        .collect()
}

/// The width and the color depth in a name icotool gives, such as `app_1_256x256x32.png`.
fn quality(picture: &Path) -> (u32, u32) {
    let name = picture.file_stem().unwrap_or_default().to_string_lossy();
    let mut sizes = name
        .rsplit('_')
        .next()
        .unwrap_or_default()
        .split('x')
        .map(|n| n.parse().unwrap_or(0));
    (sizes.next().unwrap_or(0), sizes.nth(1).unwrap_or(0))
}

/// Writes the best picture of the icon of `exe` to `icon`. A program without one leaves none.
pub(crate) fn extract(exe: &Path, icon: &Path) {
    let dir = icon.with_extension("parts");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    run("/usr/bin/wrestool", &["-x", "-t14"], exe, &dir);
    // The icon of the program itself is the one in the most sizes.
    let size = |path: &PathBuf| std::fs::metadata(path).map_or(0, |meta| meta.len());
    if let Some(best) = written(&dir, "ico").into_iter().max_by_key(size) {
        run("/usr/bin/icotool", &["-x"], &best, &dir);
        let pictures = written(&dir, "png");
        if let Some(picture) = pictures.into_iter().max_by_key(|path| quality(path)) {
            let _ = std::fs::rename(picture, icon);
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The picture, ready to be drawn.
pub(crate) fn load(icon: &Path) -> Option<Image> {
    if !icon.is_file() {
        return None;
    }
    let size = format!("{SHOWN}x{SHOWN}!");
    let out = Command::new("magick")
        .args(["-background", "none"])
        .arg(icon)
        .args(["-resize", &size, "-depth", "8", "rgba:-"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let whole = out.stdout.len() == (SHOWN * SHOWN * 4) as usize;
    (out.status.success() && whole).then(|| Image::from_rgba(SHOWN, SHOWN, out.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_largest_picture_wins() {
        let best = [
            "a_2_48x48x32.png",
            "a_b_1_256x256x32.png",
            "a_3_256x256x8.png",
        ]
        .into_iter()
        .max_by_key(|name| quality(Path::new(name)));
        assert_eq!(best, Some("a_b_1_256x256x32.png"));
        assert_eq!(quality(Path::new("odd.png")), (0, 0));
    }
}
