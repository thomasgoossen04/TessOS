//! Wired connections: each Ethernet port, whether a cable is in and its IPv4 address.
//! systemd-networkd configures them by itself, so there is nothing to change.

use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    /// The interface, such as `enp3s0`.
    pub name: String,
    pub cable: bool,
    /// With its prefix, such as `192.168.1.20/24`.
    pub address: Option<String>,
}

impl Port {
    pub fn sample() -> Vec<Port> {
        vec![Port {
            name: "enp3s0".into(),
            cable: true,
            address: Some("192.168.1.20/24".into()),
        }]
    }
}

/// A port is a network interface of a device that is neither wireless nor a bridge, tunnel or
/// other virtual one, which have no `device`.
fn is_port(dir: &Path) -> bool {
    dir.join("device").exists() && !dir.join("wireless").exists() && !dir.join("phy80211").exists()
}

fn address(ip: &str) -> Option<String> {
    ip.split_whitespace()
        .skip_while(|word| *word != "inet")
        .nth(1)
        .map(str::to_owned)
}

/// Each Ethernet port. Runs `ip`, so apps call it off their UI thread.
pub fn read() -> Vec<Port> {
    let Ok(entries) = std::fs::read_dir("/sys/class/net") else {
        return Vec::new();
    };
    let mut ports: Vec<Port> = entries
        .flatten()
        .filter(|entry| is_port(&entry.path()))
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let cable = std::fs::read_to_string(entry.path().join("carrier"))
                .is_ok_and(|c| c.trim() == "1");
            let address = Command::new("ip")
                .args(["-4", "-o", "address", "show", "dev", &name])
                .output()
                .ok()
                .and_then(|out| address(&String::from_utf8_lossy(&out.stdout)));
            Port {
                name,
                cable,
                address,
            }
        })
        .collect();
    ports.sort_by(|a, b| a.name.cmp(&b.name));
    ports
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_address_ip_prints() {
        let line = "2: enp3s0    inet 192.168.1.20/24 brd 192.168.1.255 scope global dynamic enp3s0\\       valid_lft 86000sec preferred_lft 86000sec\n";
        assert_eq!(address(line).as_deref(), Some("192.168.1.20/24"));
        assert_eq!(address(""), None);
    }
}
