//! The 32-bit drivers of this computer's graphics cards. pacman can't choose between them: it only
//! knows that a package needs one, and takes the first by name.

use std::path::Path;

const DEVICES: &str = "/sys/bus/pci/devices";
const INSTALLED: &str = "/var/lib/pacman/local";

/// The packages for the cards that a kernel driver runs. Without any, the one that draws on the
/// processor.
pub(crate) fn packages() -> Vec<String> {
    packages_in(Path::new(DEVICES), Path::new(INSTALLED))
}

fn packages_in(devices: &Path, installed: &Path) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for device in std::fs::read_dir(devices).into_iter().flatten().flatten() {
        let class = std::fs::read_to_string(device.path().join("class")).unwrap_or_default();
        if !class.starts_with("0x03") {
            continue;
        }
        let Ok(driver) = std::fs::read_link(device.path().join("driver")) else {
            continue;
        };
        let package = match driver.file_name().and_then(|name| name.to_str()) {
            Some("amdgpu" | "radeon") => "lib32-vulkan-radeon",
            Some("i915" | "xe") => "lib32-vulkan-intel",
            Some("nvidia") => "lib32-nvidia-utils",
            Some("nouveau") => "lib32-vulkan-nouveau",
            Some("virtio-pci") => "lib32-vulkan-virtio",
            _ => continue,
        };
        found.push(package.into());
        // The parts of NVIDIA's driver only work in the same version, so they are updated together.
        if package == "lib32-nvidia-utils" && has(installed, "nvidia-open-dkms") {
            found.push("nvidia-open-dkms".into());
        }
    }
    if found.is_empty() {
        found.push("lib32-vulkan-swrast".into());
    }
    found.sort();
    found.dedup();
    found
}

/// Whether pacman's folder of installed packages, named `name-version-release`, has `package`.
fn has(installed: &Path, package: &str) -> bool {
    std::fs::read_dir(installed)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let folder = entry.file_name();
            let mut parts = folder.to_str().unwrap_or_default().rsplitn(3, '-');
            parts.nth(2) == Some(package)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_card_gets_its_own_driver() {
        let root = std::env::temp_dir().join(format!("tess-plugins-pci-{}", std::process::id()));
        let devices = root.join("devices");
        let installed = root.join("local");
        let device = |slot: &str, class: &str, driver: &str| {
            let dir = devices.join(slot);
            std::fs::create_dir_all(&dir).expect("scratch");
            std::fs::write(dir.join("class"), class).expect("class");
            std::os::unix::fs::symlink(format!("../drivers/{driver}"), dir.join("driver"))
                .expect("driver");
        };
        std::fs::create_dir_all(installed.join("nvidia-open-dkms-620.85.02-1")).expect("scratch");
        assert_eq!(packages_in(&devices, &installed), ["lib32-vulkan-swrast"]);
        device("00:01.0", "0x020000\n", "virtio-pci");
        assert_eq!(packages_in(&devices, &installed), ["lib32-vulkan-swrast"]);
        device("00:02.0", "0x030000\n", "amdgpu");
        device("00:03.0", "0x030000\n", "amdgpu");
        assert_eq!(packages_in(&devices, &installed), ["lib32-vulkan-radeon"]);
        device("00:04.0", "0x030200\n", "nvidia");
        assert_eq!(
            packages_in(&devices, &installed),
            [
                "lib32-nvidia-utils",
                "lib32-vulkan-radeon",
                "nvidia-open-dkms"
            ]
        );
        assert!(!has(&installed, "nvidia-open"));
        std::fs::remove_dir_all(root).expect("remove scratch");
    }
}
