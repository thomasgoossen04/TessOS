//! Finding the program: the shortcuts an installer leaves in the Start menu, the programs in a
//! folder, and what the names say.

use std::path::{Component, Path, PathBuf};

use g1::fs::{EntryKind, WalkOptions, walk_with};

/// A program an app could be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub name: String,
    pub exe: PathBuf,
    pub arguments: String,
}

/// The most programs offered to choose from.
const MOST: usize = 12;
/// Shortcuts are small. A larger file is something else.
const LARGEST_SHORTCUT: u64 = 1 << 20;

/// Parts of names that tell a helper from the program itself.
const HELPERS: [&str; 17] = [
    "unins",
    "uninstall",
    "setup",
    "install",
    "redist",
    "crash",
    "report",
    "update",
    "helper",
    "dxweb",
    "dotnet",
    "vc_red",
    "vcred",
    "service",
    "elevate",
    "website",
    "readme",
];

/// The folders of programs that Proton itself brings.
const OF_PROTON: [&str; 5] = [
    "Internet Explorer",
    "Windows Media Player",
    "Windows NT",
    "Common Files",
    "Steam",
];

fn is_helper(name: &str) -> bool {
    let name = name.to_lowercase();
    HELPERS.iter().any(|part| name.contains(part))
}

fn has_ending(path: &Path, ending: &str) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ending))
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Whether the file's name says that it installs something.
pub(crate) fn is_installer(file: &Path) -> bool {
    let name = stem(file).to_lowercase();
    has_ending(file, "msi") || name.contains("setup") || name.contains("install")
}

/// A name for the app from the name of its file: `Some-App_Setup-x64_1.2.exe` is `Some App`.
pub(crate) fn name_of(file: &Path) -> String {
    let stem = stem(file);
    let words: Vec<&str> = stem
        .split(|c: char| c.is_whitespace() || "-_()[]".contains(c))
        .filter(|word| {
            let word = word.to_lowercase();
            let version = word.trim_start_matches('v');
            !(word.is_empty()
                || ["setup", "installer", "install", "x64", "x86", "win64"].contains(&&*word)
                || ["win32", "win", "windows", "64bit", "32bit"].contains(&&*word)
                || version.contains('.')
                    && version.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
        })
        .collect();
    let name = words.join(" ");
    let short = ["setup", "installer"].iter().find_map(|end| {
        let at = name.len().checked_sub(end.len())?;
        (at > 0 && name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(end))
            .then(|| name[..at].trim().to_owned())
    });
    match short.unwrap_or(name) {
        name if name.is_empty() => stem,
        name => name,
    }
}

/// The parts of a game that lie beside its program.
pub(crate) fn is_game(exe: &Path) -> bool {
    if stem(exe).to_lowercase().ends_with("-shipping") {
        return true;
    }
    let Some(dir) = exe.parent() else {
        return false;
    };
    [
        "UnityPlayer.dll",
        "steam_api.dll",
        "steam_api64.dll",
        "Galaxy.dll",
        "Galaxy64.dll",
        "Engine/Binaries",
        "EOSSDK-Win64-Shipping.dll",
    ]
    .iter()
    .any(|part| dir.join(part).exists())
}

/// The file a Windows path means in `prefix`. Windows doesn't tell capitals apart, so each part is
/// looked up.
fn unix_path(prefix: &Path, windows: &str) -> Option<PathBuf> {
    let (drive, rest) = windows.split_once(':')?;
    let mut path = match drive.to_ascii_lowercase().as_str() {
        "c" => prefix.join("drive_c"),
        "z" => PathBuf::from("/"),
        _ => return None,
    };
    for part in rest.split(['\\', '/']).filter(|part| !part.is_empty()) {
        if !matches!(
            Path::new(part).components().next(),
            Some(Component::Normal(_))
        ) {
            return None;
        }
        let exact = path.join(part);
        path = if exact.exists() {
            exact
        } else {
            let wanted = part.to_lowercase();
            std::fs::read_dir(&path)
                .ok()?
                .flatten()
                .find(|entry| entry.file_name().to_string_lossy().to_lowercase() == wanted)?
                .path()
        };
    }
    Some(path)
}

/// The bytes of a `.lnk` file. Everything in it was written by an installer, so every read can
/// miss.
struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn u16(&self, at: usize) -> Option<usize> {
        let bytes = self.0.get(at..at.checked_add(2)?)?;
        Some(u16::from_le_bytes(bytes.try_into().ok()?).into())
    }

    fn u32(&self, at: usize) -> Option<usize> {
        let bytes = self.0.get(at..at.checked_add(4)?)?;
        usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
    }

    /// The text at `at` up to its zero.
    fn ansi(&self, at: usize) -> Option<String> {
        let bytes = self.0.get(at..)?;
        let end = bytes.iter().position(|&b| b == 0)?;
        Some(bytes[..end].iter().map(|&b| char::from(b)).collect())
    }

    fn wide(&self, at: usize) -> Option<String> {
        let units: Vec<u16> = self
            .0
            .get(at..)?
            .as_chunks()
            .0
            .iter()
            .map(|&unit| u16::from_le_bytes(unit))
            .take_while(|&unit| unit != 0)
            .collect();
        Some(String::from_utf16_lossy(&units))
    }
}

/// The Windows path and the arguments a shortcut starts, as in Microsoft's MS-SHLLINK.
fn read_shortcut(file: &[u8]) -> Option<(String, String)> {
    let file = Bytes(file);
    if file.u32(0)? != 0x4c {
        return None;
    }
    let flags = file.u32(0x14)?;
    let mut at = 0x4c;
    if flags & 1 != 0 {
        at += 2 + file.u16(at)?;
    }
    if flags & 2 == 0 {
        return None;
    }
    let info = Bytes(file.0.get(at..at.checked_add(file.u32(at)?)?)?);
    if info.u32(8)? & 1 == 0 {
        return None;
    }
    let text = |wide_at: usize, ansi_at: usize| {
        let wide = (info.u32(4)? >= 0x24)
            .then(|| info.wide(info.u32(wide_at)?))
            .flatten();
        wide.or_else(|| info.ansi(info.u32(ansi_at)?))
    };
    let target = text(28, 16)? + &text(32, 24).unwrap_or_default();
    at += info.0.len();
    let wide = flags & 0x80 != 0;
    // Its description, relative path and working folder come before the arguments.
    let mut arguments = String::new();
    for part in [0x4, 0x8, 0x10, 0x20] {
        if flags & part == 0 {
            continue;
        }
        let Some(length) = file.u16(at) else { break };
        let size = if wide { length * 2 } else { length };
        let Some(bytes) = file.0.get(at + 2..at + 2 + size) else {
            break;
        };
        if part == 0x20 {
            arguments = if wide {
                let units: Vec<u16> = bytes
                    .as_chunks()
                    .0
                    .iter()
                    .map(|&unit| u16::from_le_bytes(unit))
                    .collect();
                String::from_utf16_lossy(&units)
            } else {
                bytes.iter().map(|&b| char::from(b)).collect()
            };
        }
        at += 2 + size;
    }
    let arguments = arguments.trim_matches(['\0', ' ']).to_owned();
    Some((target, arguments))
}

/// The files below `dir` with `ending`, the nearest first.
fn files(dir: &Path, depth: usize, ending: &str) -> Vec<PathBuf> {
    let options = WalkOptions {
        max_depth: Some(depth),
        ..WalkOptions::default()
    };
    let mut found: Vec<(usize, PathBuf)> = walk_with(dir, options)
        .flatten()
        .filter(|entry| entry.kind == EntryKind::File && has_ending(&entry.path, ending))
        .map(|entry| (entry.depth, entry.path))
        .collect();
    found.sort();
    found.into_iter().map(|(_, path)| path).collect()
}

/// The programs that shortcuts in the Start menu and on the desktop of `prefix` start.
fn shortcuts(prefix: &Path) -> Vec<Found> {
    let drive = prefix.join("drive_c");
    let menu = "Microsoft/Windows/Start Menu";
    let mut dirs = vec![drive.join("ProgramData").join(menu)];
    for user in ["steamuser", "Public"] {
        let user = drive.join("users").join(user);
        dirs.push(user.join("AppData/Roaming").join(menu));
        dirs.push(user.join("Desktop"));
    }
    let mut found: Vec<Found> = Vec::new();
    for path in dirs.iter().flat_map(|dir| files(dir, 5, "lnk")) {
        let name = stem(&path);
        let small = std::fs::metadata(&path).is_ok_and(|meta| meta.len() <= LARGEST_SHORTCUT);
        if is_helper(&name) || !small {
            continue;
        }
        let Some((target, arguments)) = std::fs::read(&path)
            .ok()
            .and_then(|bytes| read_shortcut(&bytes))
        else {
            continue;
        };
        let Some(exe) = unix_path(prefix, &target) else {
            continue;
        };
        let known = found
            .iter()
            .any(|other| other.exe == exe && other.arguments == arguments);
        if has_ending(&exe, "exe") && exe.is_file() && !known {
            found.push(Found {
                name,
                exe,
                arguments,
            });
        }
    }
    found
}

/// The programs in `dirs`, without helpers. The nearest ones come first and the largest of them
/// before the others.
fn programs(dirs: &[PathBuf]) -> Vec<Found> {
    let mut found: Vec<(usize, u64, PathBuf)> = dirs
        .iter()
        .flat_map(|dir| files(dir, 6, "exe"))
        .filter(|exe| !is_helper(&stem(exe)))
        .map(|exe| {
            let size = std::fs::metadata(&exe).map_or(0, |meta| meta.len());
            (exe.components().count(), u64::MAX - size, exe)
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .map(|(_, _, exe)| Found {
            name: stem(&exe),
            exe,
            arguments: String::new(),
        })
        .collect()
}

/// What an app could start, the likeliest first: the programs of the `folder` the owner added, or
/// else what was installed in `prefix`.
pub(crate) fn candidates(prefix: &Path, folder: Option<&Path>) -> Vec<Found> {
    let mut found = match folder {
        Some(folder) => programs(&[folder.to_owned()]),
        None => shortcuts(prefix),
    };
    if found.is_empty() && folder.is_none() {
        let drive = prefix.join("drive_c");
        let mut dirs: Vec<PathBuf> = ["Program Files", "Program Files (x86)"]
            .iter()
            .filter_map(|dir| std::fs::read_dir(drive.join(dir)).ok())
            .flatten()
            .flatten()
            .filter(|entry| !OF_PROTON.iter().any(|name| entry.file_name() == *name))
            .map(|entry| entry.path())
            .collect();
        dirs.push(drive.join("users/steamuser/AppData/Local"));
        found = programs(&dirs);
    }
    found.truncate(MOST);
    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A shortcut as Wine writes one.
    fn shortcut(target: &str, arguments: &str) -> Vec<u8> {
        let mut file = vec![0; 0x4c];
        file[0] = 0x4c;
        file[0x14] = 0x1 | 0x2 | 0x10 | 0x20 | 0x80;
        file.extend([4, 0, 9, 9, 9, 9]);
        let mut info = vec![0; 0x1c];
        info[4] = 0x1c;
        info[8] = 1;
        info[16] = 0x1c;
        info.extend(target.bytes());
        info.push(0);
        info[24] = u8::try_from(info.len()).expect("short");
        info.push(0);
        info[0] = u8::try_from(info.len()).expect("short");
        file.extend(info);
        for text in ["C:\\", arguments] {
            file.extend(u16::try_from(text.len()).expect("short").to_le_bytes());
            file.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        }
        file
    }

    #[test]
    fn a_shortcut_names_its_program() {
        let file = shortcut("C:\\Program Files\\App\\App.exe", "--play now");
        let read = read_shortcut(&file).expect("readable");
        assert_eq!(read.0, "C:\\Program Files\\App\\App.exe");
        assert_eq!(read.1, "--play now");
        for end in 0..file.len() {
            // A damaged one is unreadable or cut short, and never more than that.
            let _ = read_shortcut(&file[..end]);
        }
        let mut huge = file.clone();
        huge[0x4c + 6..0x4c + 10].copy_from_slice(&[0xff; 4]);
        assert_eq!(read_shortcut(&huge), None);
    }

    #[test]
    fn an_installed_program_is_found() {
        let prefix = std::env::temp_dir().join(format!("tess-proton-find-{}", std::process::id()));
        let drive = prefix.join("drive_c");
        let menu = drive.join("ProgramData/Microsoft/Windows/Start Menu/Programs/App");
        let program = drive.join("Program Files/App");
        for dir in [&menu, &program] {
            std::fs::create_dir_all(dir).expect("scratch");
        }
        let wine = drive.join("Program Files/Internet Explorer");
        std::fs::create_dir_all(&wine).expect("scratch");
        std::fs::write(wine.join("iexplore.exe"), "MZ").expect("exe");
        std::fs::write(program.join("App.exe"), "MZ").expect("exe");
        std::fs::write(program.join("uninstall.exe"), "MZ bigger").expect("exe");

        let scanned = candidates(&prefix, None);
        assert_eq!(scanned.len(), 1);
        assert_eq!(scanned[0].exe, program.join("App.exe"));

        let write = |name: &str, target: &str| {
            std::fs::write(menu.join(name), shortcut(target, "-x")).expect("lnk");
        };
        write("My App.lnk", "c:\\program files\\APP\\app.exe");
        write("Uninstall App.lnk", "C:\\Program Files\\App\\uninstall.exe");
        write("Gone.lnk", "C:\\Program Files\\App\\gone.exe");
        write("Out.lnk", "C:\\..\\..\\app.exe");
        let found = candidates(&prefix, None);
        assert_eq!(
            found,
            [Found {
                name: "My App".into(),
                exe: program.join("App.exe"),
                arguments: "-x".into(),
            }]
        );
        assert_eq!(candidates(&prefix, Some(&program)).len(), 1);
        std::fs::write(program.join("UnityPlayer.dll"), "").expect("dll");
        assert!(is_game(&program.join("App.exe")));
        assert!(!is_game(&wine.join("iexplore.exe")));
        std::fs::remove_dir_all(prefix).expect("remove scratch");
    }

    #[test]
    fn file_names_tell_the_app() {
        for (file, name, installer) in [
            ("Some-App_Setup-x64_1.2.exe", "Some App", true),
            ("FooSetup.exe", "Foo", true),
            ("setup.exe", "setup", true),
            ("Tool.msi", "Tool", true),
            ("notepad++.exe", "notepad++", false),
            ("7z2409-x64.exe", "7z2409", false),
        ] {
            assert_eq!(name_of(Path::new(file)), name);
            assert_eq!(is_installer(Path::new(file)), installer, "{file}");
        }
    }
}
