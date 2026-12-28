//! What `run` does on the platform, file dialogs, system fonts and user data directories. All
//! `#[cfg(target_os)]` lives here.

use std::env;
use std::path::PathBuf;

#[cfg(all(feature = "dialog", not(target_os = "linux")))]
mod no_dialog;
#[cfg(all(feature = "dialog", target_os = "linux"))]
mod portal;
#[cfg(target_family = "wasm")]
mod web;
#[cfg(any(target_family = "wasm", test))]
mod web_input;
#[cfg(not(target_family = "wasm"))]
mod window;

#[cfg(all(feature = "dialog", not(target_os = "linux")))]
pub(crate) use no_dialog::open_dialog;
#[cfg(all(feature = "dialog", target_os = "linux"))]
pub(crate) use portal::open_dialog;
#[cfg(target_family = "wasm")]
pub(crate) use web::run;
#[cfg(not(target_family = "wasm"))]
pub(crate) use window::run;

/// The file of the first of `families` that is installed.
pub(crate) fn find_system_font(families: &[&str], bold: bool, italic: bool) -> Option<PathBuf> {
    for &family in families {
        let key = family
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .to_ascii_lowercase();
        if let Some(path) = symbol_font(&key) {
            return Some(path);
        }
        for path in candidate_font_paths(&key, bold, italic) {
            let path = PathBuf::from(path);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

fn symbol_font(family: &str) -> Option<PathBuf> {
    let names: &[&str] = match family {
        "noto sans symbols 2" | "noto sans symbols2" => &["NotoSansSymbols2-Regular.ttf"],
        "noto sans symbols" => &["NotoSansSymbols-Regular.ttf", "NotoSansSymbols[wght].ttf"],
        "noto emoji" => &[
            "NotoEmoji-Regular.ttf",
            "NotoEmoji-VariableFont_wght.ttf",
            "NotoEmoji[wght].ttf",
            "NotoEmoji.ttf",
        ],
        "noto sans mono" => &["NotoSansMono-Regular.ttf", "NotoSansMono[wdth,wght].ttf"],
        "dejavu sans" => &["DejaVuSans.ttf"],
        "symbola" => &["Symbola.ttf", "Symbola_hint.ttf"],
        "segoe ui symbol" => &["seguisym.ttf"],
        "segoe ui emoji" => &["seguiemj.ttf"],
        "apple symbols" => &["Apple Symbols.ttf"],
        "arial unicode ms" => &["Arial Unicode.ttf"],
        _ => return None,
    };
    for dir in font_directories() {
        for name in names {
            let path = dir.join(name);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn font_directories() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from(r"C:\Windows\Fonts")];
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join(r"Microsoft\Windows\Fonts"));
    }
    dirs
}

#[cfg(target_os = "macos")]
fn font_directories() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/System/Library/Fonts"),
        PathBuf::from("/System/Library/Fonts/Supplemental"),
        PathBuf::from("/Library/Fonts"),
    ];
    if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join("Library/Fonts"));
    }
    dirs
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn font_directories() -> Vec<PathBuf> {
    let mut dirs = vec![user_data_dir().join("fonts")];
    if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".fonts"));
    }
    for root in ["/usr/share/fonts", "/usr/local/share/fonts"] {
        for dir in [
            "",
            "noto",
            "TTF",
            "dejavu",
            "truetype/noto",
            "truetype/dejavu",
            "truetype/ancient-scripts",
            "truetype/symbola",
        ] {
            dirs.push(PathBuf::from(root).join(dir));
        }
    }
    dirs
}

fn pick<'a>(bold: bool, italic: bool, r: &'a str, b: &'a str, i: &'a str, bi: &'a str) -> &'a str {
    match (bold, italic) {
        (true, true) => bi,
        (true, false) => b,
        (false, true) => i,
        (false, false) => r,
    }
}

#[cfg(target_os = "windows")]
fn candidate_font_paths(family: &str, bold: bool, italic: bool) -> Vec<&'static str> {
    let f = match family {
        "segoe ui" | "segoe ui variable" | "sans-serif" | "system-ui" => pick(
            bold,
            italic,
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\segoeuib.ttf",
            r"C:\Windows\Fonts\segoeuii.ttf",
            r"C:\Windows\Fonts\segoeuiz.ttf",
        ),
        "arial" | "liberation sans" => pick(
            bold,
            italic,
            r"C:\Windows\Fonts\arial.ttf",
            r"C:\Windows\Fonts\arialbd.ttf",
            r"C:\Windows\Fonts\ariali.ttf",
            r"C:\Windows\Fonts\arialbi.ttf",
        ),
        "trebuchet ms" => pick(
            bold,
            italic,
            r"C:\Windows\Fonts\trebuc.ttf",
            r"C:\Windows\Fonts\trebucbd.ttf",
            r"C:\Windows\Fonts\trebucit.ttf",
            r"C:\Windows\Fonts\trebucbi.ttf",
        ),
        "georgia" | "crimson" | "serif" | "liberation serif" => pick(
            bold,
            italic,
            r"C:\Windows\Fonts\georgia.ttf",
            r"C:\Windows\Fonts\georgiab.ttf",
            r"C:\Windows\Fonts\georgiai.ttf",
            r"C:\Windows\Fonts\georgiaz.ttf",
        ),
        "consolas" | "monospace" | "liberation mono" | "adwaita mono" => pick(
            bold,
            italic,
            r"C:\Windows\Fonts\consola.ttf",
            r"C:\Windows\Fonts\consolab.ttf",
            r"C:\Windows\Fonts\consolai.ttf",
            r"C:\Windows\Fonts\consolaz.ttf",
        ),
        _ => return Vec::new(),
    };
    vec![f]
}

#[cfg(target_os = "macos")]
fn candidate_font_paths(family: &str, bold: bool, italic: bool) -> Vec<&'static str> {
    let f = match family {
        "georgia" | "crimson" | "serif" | "liberation serif" => pick(
            bold,
            italic,
            "/System/Library/Fonts/Supplemental/Georgia.ttf",
            "/System/Library/Fonts/Supplemental/Georgia Bold.ttf",
            "/System/Library/Fonts/Supplemental/Georgia Italic.ttf",
            "/System/Library/Fonts/Supplemental/Georgia Bold Italic.ttf",
        ),
        "arial" | "liberation sans" => pick(
            bold,
            italic,
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
            "/System/Library/Fonts/Supplemental/Arial Italic.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold Italic.ttf",
        ),
        "monospace" | "liberation mono" | "adwaita mono" | "geistmono nerd font" => pick(
            bold,
            italic,
            "/System/Library/Fonts/Supplemental/Courier New.ttf",
            "/System/Library/Fonts/Supplemental/Courier New Bold.ttf",
            "/System/Library/Fonts/Supplemental/Courier New Italic.ttf",
            "/System/Library/Fonts/Supplemental/Courier New Bold Italic.ttf",
        ),
        _ => return Vec::new(),
    };
    vec![f]
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn candidate_font_paths(family: &str, bold: bool, italic: bool) -> Vec<&'static str> {
    match family {
        "adwaita mono" | "geistmono nerd font" => vec![pick(
            bold,
            italic,
            "/usr/share/fonts/Adwaita/AdwaitaMono-Regular.ttf",
            "/usr/share/fonts/Adwaita/AdwaitaMono-Bold.ttf",
            "/usr/share/fonts/Adwaita/AdwaitaMono-Italic.ttf",
            "/usr/share/fonts/Adwaita/AdwaitaMono-BoldItalic.ttf",
        )],
        "liberation mono" | "monospace" => vec![
            pick(
                bold,
                italic,
                "/usr/share/fonts/liberation/LiberationMono-Regular.ttf",
                "/usr/share/fonts/liberation/LiberationMono-Bold.ttf",
                "/usr/share/fonts/liberation/LiberationMono-Italic.ttf",
                "/usr/share/fonts/liberation/LiberationMono-BoldItalic.ttf",
            ),
            pick(
                bold,
                italic,
                "/usr/share/fonts/Adwaita/AdwaitaMono-Regular.ttf",
                "/usr/share/fonts/Adwaita/AdwaitaMono-Bold.ttf",
                "/usr/share/fonts/Adwaita/AdwaitaMono-Italic.ttf",
                "/usr/share/fonts/Adwaita/AdwaitaMono-BoldItalic.ttf",
            ),
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        ],
        "adwaita sans" | "cantarell" => vec![pick(
            bold,
            italic,
            "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
            "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
            "/usr/share/fonts/Adwaita/AdwaitaSans-Italic.ttf",
            "/usr/share/fonts/Adwaita/AdwaitaSans-Italic.ttf",
        )],
        "liberation sans" | "arial" => vec![
            pick(
                bold,
                italic,
                "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
                "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
                "/usr/share/fonts/liberation/LiberationSans-Italic.ttf",
                "/usr/share/fonts/liberation/LiberationSans-BoldItalic.ttf",
            ),
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ],
        "crimson" | "georgia" | "serif" | "noto serif" | "liberation serif" => vec![
            pick(
                bold,
                italic,
                "/usr/share/fonts/noto/NotoSerif-Regular.ttf",
                "/usr/share/fonts/noto/NotoSerif-SemiBold.ttf",
                "/usr/share/fonts/noto/NotoSerif-Italic.ttf",
                "/usr/share/fonts/noto/NotoSerif-MediumItalic.ttf",
            ),
            pick(
                bold,
                italic,
                "/usr/share/fonts/liberation/LiberationSerif-Regular.ttf",
                "/usr/share/fonts/liberation/LiberationSerif-Bold.ttf",
                "/usr/share/fonts/liberation/LiberationSerif-Italic.ttf",
                "/usr/share/fonts/liberation/LiberationSerif-BoldItalic.ttf",
            ),
        ],
        "noto sans" | "roboto" | "segoe ui" | "segoe ui variable" => vec![
            pick(
                bold,
                italic,
                "/usr/share/fonts/noto/NotoSans-Regular.ttf",
                "/usr/share/fonts/noto/NotoSans-SemiBold.ttf",
                "/usr/share/fonts/noto/NotoSans-Italic.ttf",
                "/usr/share/fonts/noto/NotoSans-BoldItalic.ttf",
            ),
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        ],
        _ => Vec::new(),
    }
}

pub(crate) fn user_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(dir) = env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            return PathBuf::from(dir);
        }
        if let Some(home) = env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            return PathBuf::from(home).join("AppData").join("Roaming");
        }
        PathBuf::from(".")
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support");
        }
        PathBuf::from(".")
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(dir) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(dir);
        }
        if let Some(home) = env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home).join(".local").join("share");
        }
        PathBuf::from(".")
    }
}
