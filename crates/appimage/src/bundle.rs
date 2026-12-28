//! What an AppImage says about itself, read without running it: a program followed by a squashfs
//! file system that holds a `.desktop` file and icons.

use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use g1::ui::Image;
use g1::uic::tr;

use crate::library::{id_of, settings};

const SHOWN: u32 = 64;
/// No single file taken out of a bundle is larger.
const LARGEST: &str = "--fsize=33554432";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Bundle {
    /// Names the app in every version of it.
    pub id: String,
    pub name: String,
    pub version: String,
    pub size: u64,
    /// The `.desktop` file inside, or nothing.
    pub desktop: String,
    /// The name of that file without its ending, which its windows often use too.
    pub stem: String,
    /// The icon as a PNG, or nothing.
    pub icon: Vec<u8>,
}

fn number(bytes: &[u8]) -> u64 {
    bytes.iter().rev().fold(0, |n, b| n << 8 | u64::from(*b))
}

/// Where the file system starts, behind the program. Nothing for an older AppImage, which has none
/// this can read.
fn offset(head: &[u8; 64]) -> Result<Option<u64>, String> {
    if !head.starts_with(b"\x7fELF") {
        return Err(tr!(
            "This is no AppImage. The download may have gone wrong."
        ));
    }
    let machine = number(&head[18..20]);
    // x86, 32 and 64 bits.
    if ![3, 62].contains(&machine) {
        return Err(tr!(
            "This AppImage is for another kind of processor. Look for one that says \
             x86_64 or amd64."
        ));
    }
    if head[8..11] != *b"AI\x02" {
        return Ok(None);
    }
    let (start, size, count) = if head[4] == 1 {
        (&head[32..36], &head[46..48], &head[48..50])
    } else {
        (&head[40..48], &head[58..60], &head[60..62])
    };
    Ok(number(start).checked_add(number(size) * number(count)))
}

/// The name in a file's name: `Krita-5.2-x86_64.AppImage` is Krita.
fn name_of(file: &Path) -> String {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let version = |part: &str| {
        let part = part.strip_prefix('v').unwrap_or(part);
        part.starts_with(|c: char| c.is_ascii_digit())
    };
    let name: Vec<&str> = stem
        .split(['-', '_', ' '])
        .take_while(|part| {
            let part = part.to_lowercase();
            !version(&part) && !["x86", "amd64", "linux", "x64"].contains(&&*part)
        })
        .filter(|part| !part.is_empty())
        .collect();
    if name.is_empty() {
        stem.into_owned()
    } else {
        name.join(" ")
    }
}

/// Reads the AppImage at `file`. `scratch` is a folder this makes and deletes.
pub(crate) fn read(file: &Path, scratch: &Path) -> Result<Bundle, String> {
    let failed = |e: std::io::Error| {
        tr!(
            "can't read {path}: {error}",
            path = file.display(),
            error = e
        )
    };
    let image = File::open(file).map_err(failed)?;
    let size = image.metadata().map_err(failed)?.len();
    let mut head = [0; 64];
    image
        .read_exact_at(&mut head, 0)
        .map_err(|_| tr!("This is no AppImage. The download may have gone wrong."))?;
    let name = name_of(file);
    let mut bundle = Bundle {
        id: id_of(&name),
        stem: name.clone(),
        name,
        size,
        ..Bundle::default()
    };
    let Some(at) = offset(&head)? else {
        return Ok(bundle);
    };
    let mut disk = [0; 48];
    if image.read_exact_at(&mut disk, at).is_err() {
        return Err(tr!("This AppImage is incomplete. Download it again."));
    }
    if !disk.starts_with(b"hsqs") {
        return Ok(bundle);
    }
    if at
        .checked_add(number(&disk[40..48]))
        .is_none_or(|end| end > size)
    {
        return Err(tr!("This AppImage is incomplete. Download it again."));
    }
    let _ = fs::remove_dir_all(scratch);
    if let Some(parent) = scratch.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            tr!(
                "can't write {path}: {error}",
                path = parent.display(),
                error = e
            )
        })?;
    }
    // Its exit code says nothing: files that aren't there count as errors too.
    let _ = Command::new("timeout")
        .args(["20", "prlimit", LARGEST, "unsquashfs", "-n", "-no-xattrs"])
        .args(["-o", &at.to_string(), "-d"])
        .args([scratch, file])
        .args(["*.desktop", ".DirIcon", "*.png", "*.svg"])
        .args(["usr/share/applications", "usr/share/pixmaps"])
        .arg("usr/share/icons/hicolor/*/apps")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    look(scratch, &mut bundle);
    let _ = fs::remove_dir_all(scratch);
    Ok(bundle)
}

/// A file in `root`, also through links, but none that lead out of it.
fn inside(root: &Path, path: &Path) -> Option<PathBuf> {
    let root = fs::canonicalize(root).ok()?;
    let path = fs::canonicalize(path).ok()?;
    (path.starts_with(root) && path.is_file()).then_some(path)
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    files.sort();
    files
}

/// Takes what the unpacked files in `root` say.
fn look(root: &Path, bundle: &mut Bundle) {
    let desktop = files(root).into_iter().find_map(|path| {
        path.extension().filter(|e| *e == "desktop")?;
        let text = fs::read(inside(root, &path)?).ok()?;
        Some((path, String::from_utf8_lossy(&text).into_owned()))
    });
    let mut icon = String::new();
    if let Some((path, text)) = desktop {
        for (key, value) in settings(&text).filter(|(_, value)| !value.is_empty()) {
            match key {
                "Name" => bundle.name = value.into(),
                "Icon" => icon = value.into(),
                "X-AppImage-Version" => bundle.version = value.into(),
                _ => {}
            }
        }
        bundle.stem = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into();
        bundle.id = id_of(&bundle.stem);
        bundle.desktop = text;
    }
    let mut icons = vec![root.join(".DirIcon")];
    if !icon.is_empty() && !icon.contains('/') {
        let mut dirs = vec![root.to_owned(), root.join("usr/share/pixmaps")];
        let sizes = files(&root.join("usr/share/icons/hicolor"));
        dirs.extend(sizes.into_iter().map(|size| size.join("apps")));
        for dir in dirs {
            icons.extend(["svg", "png"].map(|end| dir.join(format!("{icon}.{end}"))));
        }
    }
    let best = icons
        .iter()
        .filter_map(|path| inside(root, path))
        .filter_map(|path| Some((quality(&path)?, path)))
        .max_by_key(|((width, _), _)| *width);
    if let Some(((_, format), path)) = best {
        bundle.icon = draw(&path, format).unwrap_or_default();
    }
}

/// The width of a picture and its format. A drawing is as good as a very large one.
fn quality(path: &Path) -> Option<(u64, &'static str)> {
    let mut head = Vec::new();
    File::open(path)
        .ok()?
        .take(1024)
        .read_to_end(&mut head)
        .ok()?;
    if head.starts_with(b"\x89PNG") && head.len() > 24 {
        let width = head[16..20].iter().fold(0, |n, b| n << 8 | u64::from(*b));
        return Some((width, "png"));
    }
    let text = String::from_utf8_lossy(&head);
    (text.contains("<svg") || text.contains("<?xml")).then_some((1024, "svg"))
}

/// Runs ImageMagick on the picture that `input` holds.
fn magick(input: Stdio, format: &str, arguments: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("timeout")
        .args(["20", "magick", "-limit", "memory", "512MiB"])
        .args(["-background", "none", "-density", "384"])
        .arg(format!("{format}:-[0]"))
        .args(arguments)
        .stdin(input)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (out.status.success() && !out.stdout.is_empty()).then_some(out.stdout)
}

fn draw(path: &Path, format: &str) -> Option<Vec<u8>> {
    let size = ["-thumbnail", "256x256", "-gravity", "center"];
    let square = ["-extent", "256x256", "png:-"];
    let input = File::open(path).ok()?;
    magick(input.into(), format, &[size.as_slice(), &square].concat())
}

/// The picture in the PNG at `path`, ready to be drawn.
pub(crate) fn load(path: &Path) -> Option<Image> {
    let size = format!("{SHOWN}x{SHOWN}!");
    let arguments = ["-resize", &size, "-depth", "8", "rgba:-"];
    let pixels = magick(File::open(path).ok()?.into(), "png", &arguments)?;
    let whole = pixels.len() == (SHOWN * SHOWN * 4) as usize;
    whole.then(|| Image::from_rgba(SHOWN, SHOWN, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(machine: u8, kind: u8) -> [u8; 64] {
        let mut head = [0; 64];
        head[..4].copy_from_slice(b"\x7fELF");
        head[4] = 2;
        head[8..11].copy_from_slice(&[b'A', b'I', kind]);
        head[18] = machine;
        // The table of sections: at 256, with 2 of 64 bytes.
        head[41] = 1;
        head[58] = 64;
        head[60] = 2;
        head
    }

    #[test]
    fn the_file_system_is_behind_the_program() {
        assert_eq!(offset(&head(62, 2)), Ok(Some(384)));
        assert_eq!(offset(&head(62, 1)), Ok(None));
        assert!(offset(&head(183, 2)).is_err_and(|e| e.contains("processor")));
        assert!(offset(&[b'<'; 64]).is_err());
    }

    #[test]
    fn names_come_without_versions() {
        for (file, name) in [
            ("Krita-5.2.3-x86_64.AppImage", "Krita"),
            ("Hazard Tool_v2_amd64.AppImage", "Hazard Tool"),
            ("nvim-linux-x86_64.appimage", "nvim"),
            ("7zip.AppImage", "7zip"),
        ] {
            assert_eq!(name_of(Path::new(file)), name);
        }
    }

    /// Makes a real AppImage, but for the program, which nothing runs.
    #[test]
    fn a_bundle_is_read_and_can_not_reach_out() {
        let dir = std::env::temp_dir().join(format!("tess-appimage-read-{}", std::process::id()));
        let root = dir.join("root");
        let icons = root.join("usr/share/icons/hicolor/128x128/apps");
        fs::create_dir_all(&icons).expect("scratch");
        let made = Command::new("magick")
            .args(["-size", "128x128", "xc:red"])
            .arg(format!("png:{}", icons.join("tool.png").display()))
            .status();
        let desktop = "[Desktop Entry]\nName=My Tool\nIcon=tool\nExec=tool %F\n\
                       X-AppImage-Version=1.4\n[Desktop Action x]\nName=Other\n";
        fs::write(root.join("org.my.Tool.desktop"), desktop).expect("desktop");
        fs::write(dir.join("secret.png"), "\x7f").expect("secret");
        std::os::unix::fs::symlink(dir.join("secret.png"), root.join(".DirIcon")).expect("link");
        assert!(inside(&root, &root.join(".DirIcon")).is_none());
        let disk = dir.join("disk");
        let packed = Command::new("mksquashfs")
            .args([&root, &disk])
            .args(["-quiet", "-no-progress", "-all-root"])
            .stdout(Stdio::null())
            .status();
        if !made.is_ok_and(|s| s.success()) || !packed.is_ok_and(|s| s.success()) {
            // Without the tools there is nothing to read.
            fs::remove_dir_all(dir).expect("remove scratch");
            return;
        }
        let mut bytes = head(62, 2).to_vec();
        bytes.resize(384, 0);
        bytes.extend(fs::read(&disk).expect("disk"));
        let file = dir.join("tool.AppImage");
        fs::write(&file, &bytes).expect("file");
        let bundle = read(&file, &dir.join("scratch")).expect("a bundle");
        assert_eq!((&*bundle.name, &*bundle.version), ("My Tool", "1.4"));
        assert_eq!((&*bundle.id, &*bundle.stem), ("org.my.tool", "org.my.Tool"));
        assert!(bundle.icon.starts_with(b"\x89PNG"));
        assert!(!dir.join("scratch").exists());

        fs::write(&file, &bytes[..500]).expect("half");
        let error = read(&file, &dir.join("scratch")).expect_err("half a file");
        assert!(error.contains("incomplete"), "{error}");
        fs::remove_dir_all(dir).expect("remove scratch");
    }
}
