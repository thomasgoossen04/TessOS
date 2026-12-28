//! Files and folders as the lists show them: reading a folder, sorting, kinds and sizes.

use g1::uic::tr;
use std::cmp::Ordering;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use g1::uic::UiIcon;

use crate::{apps, paths, places, sys};

pub(crate) use tess_disks::size_text;

/// What a file is, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Folder,
    Document,
    Sheet,
    Text,
    Code,
    Image,
    Video,
    Audio,
    Model,
    Archive,
    Program,
    Other,
}

const KINDS: [(Kind, &[&str]); 10] = [
    (
        Kind::Document,
        &[
            "pdf", "doc", "docx", "odt", "rtf", "epub", "ppt", "pptx", "odp", "djvu", "mobi",
        ],
    ),
    (Kind::Sheet, &["xls", "xlsx", "ods", "csv", "tsv"]),
    (
        Kind::Text,
        &[
            "txt", "md", "markdown", "log", "rst", "tex", "org", "adoc", "srt", "nfo",
        ],
    ),
    (
        Kind::Code,
        &[
            "rs", "c", "h", "cpp", "hpp", "cc", "py", "js", "ts", "tsx", "jsx", "java", "kt", "go",
            "rb", "php", "lua", "sh", "bash", "zsh", "fish", "html", "htm", "css", "scss", "json",
            "toml", "yaml", "yml", "xml", "ini", "conf", "cfg", "sql", "swift", "cs", "zig", "nix",
            "vim", "diff", "patch", "desktop", "service",
        ],
    ),
    (
        Kind::Image,
        &[
            "png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "tif", "tiff", "avif", "heic",
            "heif", "jxl", "ico", "qoi",
        ],
    ),
    (
        Kind::Video,
        &[
            "mp4", "mkv", "webm", "mov", "avi", "m4v", "mpg", "mpeg", "wmv", "flv", "ogv",
        ],
    ),
    (
        Kind::Audio,
        &[
            "mp3", "flac", "ogg", "opus", "wav", "m4a", "aac", "wma", "mid",
        ],
    ),
    (
        Kind::Model,
        &["glb", "gltf", "obj", "stl", "ply", "fbx", "blend", "3mf"],
    ),
    (
        Kind::Archive,
        &[
            "zip", "tar", "gz", "tgz", "bz2", "xz", "txz", "zst", "7z", "rar", "iso", "cpio",
            "jar", "deb", "rpm",
        ],
    ),
    (Kind::Program, &["appimage", "exe", "msi", "bin", "run"]),
];

impl Kind {
    pub(crate) fn of(name: &str) -> Kind {
        let Some((stem, ext)) = name.rsplit_once('.') else {
            return Kind::Other;
        };
        if stem.is_empty() {
            return Kind::Other;
        }
        let ext = ext.to_ascii_lowercase();
        KINDS
            .iter()
            .find(|(_, list)| list.contains(&ext.as_str()))
            .map_or(Kind::Other, |(kind, _)| *kind)
    }

    pub(crate) fn icon(self) -> UiIcon {
        match self {
            Kind::Folder => UiIcon::Folder,
            Kind::Document => UiIcon::FileText,
            Kind::Sheet => UiIcon::FileSpreadsheet,
            Kind::Text => UiIcon::FileText,
            Kind::Code => UiIcon::FileCode,
            Kind::Image => UiIcon::Image,
            Kind::Video => UiIcon::FileVideo,
            Kind::Audio => UiIcon::FileAudio,
            Kind::Model => UiIcon::Box,
            Kind::Archive => UiIcon::FileArchive,
            Kind::Program => UiIcon::Package,
            Kind::Other => UiIcon::File,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Kind::Folder => "Folder",
            Kind::Document => "Document",
            Kind::Sheet => "Spreadsheet",
            Kind::Text => "Text",
            Kind::Code => "Code",
            Kind::Image => "Image",
            Kind::Video => "Video",
            Kind::Audio => "Audio",
            Kind::Model => "3D model",
            Kind::Archive => "Archive",
            Kind::Program => "Program",
            Kind::Other => "File",
        }
    }

    /// [`Self::label`] in the interface's language.
    pub(crate) fn title(self) -> String {
        match self {
            Kind::Folder => tr!("Folder"),
            Kind::Document => tr!("Document"),
            Kind::Sheet => tr!("Spreadsheet"),
            Kind::Text => tr!("Text"),
            Kind::Code => tr!("Code"),
            Kind::Image => tr!("Image"),
            Kind::Video => tr!("Video"),
            Kind::Audio => tr!("Audio"),
            Kind::Model => tr!("3D model"),
            Kind::Archive => tr!("Archive"),
            Kind::Program => tr!("Program"),
            Kind::Other => tr!("File"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry {
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    pub(crate) lower: String,
    pub(crate) kind: Kind,
    /// Whether it is a folder, also through a link.
    pub(crate) dir: bool,
    pub(crate) link: bool,
    pub(crate) size: u64,
    /// Seconds since 1970.
    pub(crate) modified: i64,
    pub(crate) mode: u32,
    /// Shown under the name in search results and the trash: where it is, or was.
    pub(crate) note: String,
    /// On the desktop, the name of the installed program a shortcut stands for.
    pub(crate) title: String,
}

impl Entry {
    pub(crate) fn read(path: &Path) -> io::Result<Entry> {
        let own = fs::symlink_metadata(path)?;
        let link = own.is_symlink();
        let data = if link {
            fs::metadata(path).unwrap_or(own)
        } else {
            own
        };
        let name = path
            .file_name()
            .map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy())
            .into_owned();
        let kind = if data.is_dir() {
            Kind::Folder
        } else {
            Kind::of(&name)
        };
        Ok(Entry {
            path: path.to_owned(),
            lower: name.to_lowercase(),
            name,
            kind,
            dir: data.is_dir(),
            link,
            size: if data.is_dir() { 0 } else { data.len() },
            modified: data.mtime(),
            mode: data.mode(),
            note: String::new(),
            title: String::new(),
        })
    }

    pub(crate) fn hidden(&self) -> bool {
        self.name.starts_with('.')
    }

    /// A `.desktop` file, which stands for a program.
    pub(crate) fn shortcut(&self) -> bool {
        !self.dir && apps::is_shortcut(&self.name)
    }

    pub(crate) fn icon(&self) -> UiIcon {
        if self.shortcut() {
            UiIcon::AppWindow
        } else {
            self.kind.icon()
        }
    }

    /// The name under an icon on the desktop: a program's own, or the file's without its
    /// extension. A name such as `photo.jpg.exe` stays whole, as it would pass for a picture.
    pub(crate) fn desk_name(&self, extensions: bool) -> &str {
        if extensions || self.dir {
            return &self.name;
        }
        if !self.title.is_empty() {
            return &self.title;
        }
        let (stem, ext) = paths::split_name(&self.name);
        let known = Kind::of(&self.name) != Kind::Other;
        // The end of `Notes 1.5` or `Dr. Who` is no extension.
        let looks = ext[ext.len().min(1)..].starts_with(|c: char| c.is_ascii_alphabetic())
            && ext.len() <= 12
            && !ext.contains(' ');
        if (known || looks) && Kind::of(stem) == Kind::Other {
            stem
        } else {
            &self.name
        }
    }

    /// The name up to its extension, which renaming selects.
    pub(crate) fn stem_len(&self) -> usize {
        if self.dir {
            return self.name.len();
        }
        paths::split_name(&self.name).0.len()
    }
}

/// Everything in `dir`. An entry that goes away meanwhile is left out.
pub(crate) fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut list: Vec<Entry> = fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| Entry::read(&e.path()).ok())
        .collect();
    if dir == places::desktop() {
        let dirs = paths::data_dirs();
        for entry in list.iter_mut().filter(|e| e.shortcut()) {
            entry.title = apps::installed_name(&entry.name, &dirs).unwrap_or_default();
        }
    }
    Ok(list)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SortBy {
    Name,
    Size,
    Kind,
    Modified,
}

impl SortBy {
    pub(crate) const ALL: [SortBy; 4] =
        [SortBy::Name, SortBy::Size, SortBy::Kind, SortBy::Modified];

    pub(crate) fn label(self) -> &'static str {
        match self {
            SortBy::Name => "Name",
            SortBy::Size => "Size",
            SortBy::Kind => "Type",
            SortBy::Modified => "Modified",
        }
    }

    /// [`Self::label`] in the interface's language.
    pub(crate) fn title(self) -> String {
        match self {
            SortBy::Name => tr!("Name"),
            SortBy::Size => tr!("Size"),
            SortBy::Kind => tr!("Type"),
            SortBy::Modified => tr!("Modified"),
        }
    }
}

/// Sorts folders first, then by `by`, with the name deciding between equals.
pub(crate) fn sort(entries: &mut [Entry], by: SortBy, descending: bool) {
    entries.sort_by(|a, b| {
        let order = match by {
            SortBy::Name => natural(&a.lower, &b.lower),
            SortBy::Size => a.size.cmp(&b.size),
            SortBy::Kind => a.kind.cmp(&b.kind),
            SortBy::Modified => a.modified.cmp(&b.modified),
        };
        let order = if descending { order.reverse() } else { order };
        b.dir
            .cmp(&a.dir)
            .then(order)
            .then_with(|| natural(&a.lower, &b.lower))
            .then_with(|| a.path.cmp(&b.path))
    });
}

/// Compares names with the numbers in them as numbers, so `9.jpg` comes before `10.jpg`.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        let (Some(x), Some(y)) = (a.chars().next(), b.chars().next()) else {
            return a.len().cmp(&b.len());
        };
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let digits = |s: &str| s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
            let (left, rest_a) = a.split_at(digits(a));
            let (right, rest_b) = b.split_at(digits(b));
            let (left, right) = (left.trim_start_matches('0'), right.trim_start_matches('0'));
            let order = left.len().cmp(&right.len()).then_with(|| left.cmp(right));
            if order != Ordering::Equal {
                return order;
            }
            (a, b) = (rest_a, rest_b);
        } else {
            if x != y {
                return x.cmp(&y);
            }
            (a, b) = (&a[x.len_utf8()..], &b[y.len_utf8()..]);
        }
    }
}

fn month_name(index: usize) -> String {
    match index {
        0 => tr!("Jan"),
        1 => tr!("Feb"),
        2 => tr!("Mar"),
        3 => tr!("Apr"),
        4 => tr!("May"),
        5 => tr!("Jun"),
        6 => tr!("Jul"),
        7 => tr!("Aug"),
        8 => tr!("Sep"),
        9 => tr!("Oct"),
        10 => tr!("Nov"),
        _ => tr!("Dec"),
    }
}

pub(crate) fn date_text(seconds: i64, now: i64) -> String {
    let then = sys::local(seconds);
    let today = sys::local(now);
    let time = format!("{:02}:{:02}", then.hour, then.minute);
    let day = |l: sys::Local| (l.year, l.month, l.day);
    if day(then) == day(today) {
        return tr!("Today {time}", time = time);
    }
    if day(then) == day(sys::local(now - 86_400)) {
        return tr!("Yesterday {time}", time = time);
    }
    let month = month_name((then.month - 1).clamp(0, 11) as usize);
    if then.year == today.year {
        format!("{} {month} {time}", then.day)
    } else {
        format!("{} {month} {}", then.day, then.year)
    }
}

/// `rwxr-xr-x`.
pub(crate) fn mode_text(mode: u32) -> String {
    (0..9)
        .map(|bit| {
            if mode & (0o400 >> bit) != 0 {
                ['r', 'w', 'x'][bit % 3]
            } else {
                '-'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_names_sort_as_numbers() {
        let mut names = ["img10.png", "img9.png", "img009b.png", "a", "Ünal", "img"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(
            names,
            ["a", "img", "img9.png", "img009b.png", "img10.png", "Ünal"]
        );
        assert_eq!(natural("a1", "a01"), Ordering::Equal);
    }

    #[test]
    fn sizes_and_permissions_read_well() {
        assert_eq!(mode_text(0o100754), "rwxr-xr--");
        assert_eq!(Kind::of("Photo.JPG"), Kind::Image);
        assert_eq!(Kind::of(".zip"), Kind::Other);
    }

    #[test]
    fn the_desktop_leaves_extensions_out() {
        let shown = |name: &str| {
            let entry = Entry {
                path: name.into(),
                name: name.into(),
                lower: name.to_lowercase(),
                kind: Kind::of(name),
                dir: false,
                link: false,
                size: 1,
                modified: 0,
                mode: 0,
                note: String::new(),
                title: String::new(),
            };
            assert_eq!(entry.desk_name(true), name);
            entry.desk_name(false).to_owned()
        };
        assert_eq!(shown("Half-Life 2.desktop"), "Half-Life 2");
        assert_eq!(shown("backup.tar.gz"), "backup");
        assert_eq!(shown("old.7z"), "old");
        for whole in [
            "photo.jpg.exe",
            "Notes 1.5",
            "Dr. Who",
            "Makefile",
            ".secret",
        ] {
            assert_eq!(shown(whole), whole);
        }
    }

    #[test]
    fn folders_come_first_either_way() {
        let entry = |name: &str, dir: bool, size: u64| Entry {
            path: name.into(),
            name: name.into(),
            lower: name.into(),
            kind: if dir { Kind::Folder } else { Kind::of(name) },
            dir,
            link: false,
            size,
            modified: 0,
            mode: 0,
            note: String::new(),
            title: String::new(),
        };
        let mut all = [
            entry("a", false, 1),
            entry("z", true, 0),
            entry("b", false, 2),
        ];
        sort(&mut all, SortBy::Size, true);
        let names: Vec<&str> = all.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["z", "b", "a"]);
    }
}
