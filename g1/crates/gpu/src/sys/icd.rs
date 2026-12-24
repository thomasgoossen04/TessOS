//! Finding the Vulkan ICD libraries that belong to a Linux DRM device, so `VK_LUNARG_direct_driver_loading`
//! can open the compositor's GPU without loading drivers for other GPUs (which would open their
//! device nodes and block passthrough or power-down).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::window::DrmNode;

/// Environment variables through which the user or a test overrides Vulkan driver discovery.
const OVERRIDES: [&str; 4] = [
    "VK_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "VK_LOADER_DRIVERS_SELECT",
    "VK_LOADER_DRIVERS_DISABLE",
];

/// Paths or library names of the Vulkan ICDs that drive `node`, or empty when none can be
/// identified or the user overrode driver discovery through the environment.
pub(crate) fn vulkan_icd_libraries(node: DrmNode) -> Vec<String> {
    if OVERRIDES.iter().any(|name| env::var_os(name).is_some()) {
        return Vec::new();
    }
    let Some(driver) = kernel_driver(node) else {
        return Vec::new();
    };
    let prefixes = icd_prefixes(&driver);
    if prefixes.is_empty() {
        return Vec::new();
    }
    libraries_in_dirs(&icd_dirs(), prefixes)
}

fn kernel_driver(node: DrmNode) -> Option<String> {
    let link = format!("/sys/dev/char/{}:{}/device/driver", node.major, node.minor);
    let target = fs::read_link(link).ok()?;
    Some(target.file_name()?.to_str()?.to_owned())
}

fn icd_prefixes(driver: &str) -> &'static [&'static str] {
    match driver {
        "amdgpu" | "radeon" => &["radeon_icd", "amd_icd"],
        "i915" | "xe" => &["intel_icd", "intel_hasvk_icd"],
        "nvidia" => &["nvidia_icd"],
        "nouveau" => &["nouveau_icd"],
        "virtio-pci" | "virtio_gpu" => &["virtio_icd"],
        "msm" => &["freedreno_icd"],
        "panfrost" | "panthor" => &["panfrost_icd"],
        "vc4" | "v3d" => &["broadcom_icd"],
        "asahi" => &["asahi_icd"],
        _ => &[],
    }
}

fn icd_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(config) = env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(config).join("vulkan/icd.d"));
    } else if let Some(home) = env::var_os("HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(home).join(".config/vulkan/icd.d"));
    }
    dirs.push(PathBuf::from("/etc/vulkan/icd.d"));
    if let Some(data) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(data).join("vulkan/icd.d"));
    } else if let Some(home) = env::var_os("HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(home).join(".local/share/vulkan/icd.d"));
    }
    let data_dirs = env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    for dir in data_dirs.split(':').filter(|d| !d.is_empty()) {
        dirs.push(PathBuf::from(dir).join("vulkan/icd.d"));
    }
    dirs
}

fn libraries_in_dirs(dirs: &[PathBuf], prefixes: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    return false;
                };
                name.ends_with(".json") && prefixes.iter().any(|prefix| name.starts_with(prefix))
            })
            .collect();
        files.sort();
        for file in files {
            let Ok(text) = fs::read_to_string(&file) else {
                continue;
            };
            let Some(raw) = parse_library_path(&text) else {
                continue;
            };
            let resolved = resolve_library_path(dir, &raw);
            if !out.contains(&resolved) {
                out.push(resolved);
            }
        }
    }
    out
}

fn resolve_library_path(dir: &Path, raw: &str) -> String {
    if raw.contains('/') && !Path::new(raw).is_absolute() {
        dir.join(raw).to_string_lossy().into_owned()
    } else {
        raw.to_owned()
    }
}

/// Extracts the string value of `"library_path"` from a Vulkan ICD manifest JSON.
fn parse_library_path(json: &str) -> Option<String> {
    let bytes = json.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'"' {
            i += 1;
            continue;
        }
        let (key, next) = parse_json_string(json, i)?;
        i = next;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b':' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if key == "library_path" && i < bytes.len() && bytes[i] == b'"' {
            let (value, _) = parse_json_string(json, i)?;
            return (!value.is_empty()).then_some(value);
        }
    }
    None
}

fn parse_json_string(s: &str, start: usize) -> Option<(String, usize)> {
    let bytes = s.as_bytes();
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut out = String::new();
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Some((out, i + 1)),
            b'\\' => {
                i += 1;
                let escaped = *bytes.get(i)?;
                match escaped {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    _ => return None,
                }
                i += 1;
            }
            _ => {
                let ch = s[i..].chars().next()?;
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("g1-gpu-icd-{name}-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn parses_library_path_from_icd_manifest() {
        let manifest = r#"{
            "ICD": {
                "api_version": "1.4.363",
                "library_path": "libvulkan_radeon.so"
            },
            "file_format_version": "1.0.1"
        }"#;
        assert_eq!(
            parse_library_path(manifest).as_deref(),
            Some("libvulkan_radeon.so")
        );
    }

    #[test]
    fn parses_escaped_library_path() {
        let manifest = r#"{"ICD":{"library_path":"/usr/lib/vulkan\/libtest.so"}}"#;
        assert_eq!(
            parse_library_path(manifest).as_deref(),
            Some("/usr/lib/vulkan/libtest.so")
        );
    }

    #[test]
    fn picks_only_matching_driver_manifests_and_resolves_relative_paths() {
        let dir = temp_dir("match");
        fs::write(
            dir.join("nvidia_icd.json"),
            r#"{"ICD":{"library_path":"libGLX_nvidia.so.0"}}"#,
        )
        .expect("write nvidia");
        fs::write(
            dir.join("radeon_icd.x86_64.json"),
            r#"{"ICD":{"library_path":"./libvulkan_radeon.so"}}"#,
        )
        .expect("write radeon");

        let found = libraries_in_dirs(std::slice::from_ref(&dir), icd_prefixes("amdgpu"));
        let expected = dir
            .join("./libvulkan_radeon.so")
            .to_string_lossy()
            .into_owned();
        assert_eq!(found, vec![expected]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_kernel_driver_has_no_prefixes() {
        assert!(icd_prefixes("unknown_gpu").is_empty());
        assert!(!icd_prefixes("amdgpu").is_empty());
        assert!(!icd_prefixes("i915").is_empty());
        assert!(!icd_prefixes("xe").is_empty());
        assert!(!icd_prefixes("nvidia").is_empty());
    }
}
