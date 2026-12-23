//! Turns the file a VPN server or provider gives into one this computer runs. Its programs run as
//! root, so settings that name a command, or a file to write, are left out.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    WireGuard,
    OpenVpn,
}

impl Kind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Kind::WireGuard => "WireGuard",
            Kind::OpenVpn => "OpenVPN",
        }
    }
}

/// How much goes through the VPN.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Reach {
    All,
    Networks(String),
    /// The server says so when it connects.
    ServerDecides,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Import {
    pub(super) kind: Kind,
    pub(super) config: String,
    pub(super) server: String,
    pub(super) reach: Reach,
    /// Whether the server wants a user name and password.
    pub(super) login: bool,
    /// The lines that were left out.
    pub(super) dropped: Vec<String>,
}

/// OpenVPN's settings that run something, load code, read more settings or write files.
const UNSAFE: [&str; 40] = [
    "auth-user-pass-verify",
    "cd",
    "chroot",
    "client-connect",
    "client-crresponse",
    "client-disconnect",
    "config",
    "daemon",
    "dns-updown",
    "down",
    "down-pre",
    "engine",
    "ifconfig-pool-persist",
    "ipchange",
    "iproute",
    "learn-address",
    "log",
    "log-append",
    "management",
    "management-client",
    "management-external-cert",
    "management-external-key",
    "management-hold",
    "management-query-passwords",
    "plugin",
    "providers",
    "replay-persist",
    "route-pre-down",
    "route-up",
    "script-security",
    "service",
    "status",
    "syslog",
    "tls-crypt-v2-verify",
    "tls-export-cert",
    "tls-verify",
    "tmp-dir",
    "up",
    "up-delay",
    "writepid",
];

/// OpenVPN's settings whose file can stand in the config itself.
const FILES: [&str; 7] = [
    "ca",
    "cert",
    "extra-certs",
    "key",
    "tls-auth",
    "tls-crypt",
    "tls-crypt-v2",
];

/// Reads `text`. `folder` is where the file came from, for the keys that lie beside it.
pub(super) fn read(text: &str, folder: Option<&Path>) -> Result<Import, String> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let first = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with(['#', ';']));
    match first {
        None => Err("The configuration is empty.".into()),
        Some(line) if line.starts_with('[') => wireguard(&text),
        Some(_) => openvpn(&text, folder),
    }
}

fn wireguard(text: &str) -> Result<Import, String> {
    let mut config = String::new();
    let mut dropped = Vec::new();
    let (mut section, mut server, mut networks) = (String::new(), String::new(), Vec::new());
    let (mut private, mut public) = (false, false);
    for line in text.lines() {
        let plain = line.split('#').next().unwrap_or_default().trim();
        if plain.starts_with('[') {
            section = plain.to_lowercase();
        }
        if let Some((key, value)) = plain.split_once('=') {
            let (key, value) = (key.trim().to_lowercase(), value.trim());
            match (section.as_str(), key.as_str()) {
                (_, "preup" | "postup" | "predown" | "postdown" | "saveconfig") => {
                    dropped.push(plain.to_owned());
                    continue;
                }
                ("[interface]", "privatekey") => private = !value.is_empty(),
                ("[peer]", "publickey") => public = !value.is_empty(),
                ("[peer]", "endpoint") if server.is_empty() => server = value.to_owned(),
                ("[peer]", "allowedips") => {
                    networks.extend(value.split(',').map(|ip| ip.trim().to_owned()));
                }
                _ => {}
            }
        }
        config.push_str(line);
        config.push('\n');
    }
    if !private {
        return Err("This WireGuard configuration has no PrivateKey under [Interface].".into());
    }
    if !public {
        return Err("This WireGuard configuration has no PublicKey under [Peer].".into());
    }
    let all = networks
        .iter()
        .any(|ip| ["0.0.0.0/0", "::/0", "0.0.0.0/1"].contains(&ip.as_str()));
    Ok(Import {
        kind: Kind::WireGuard,
        config,
        server,
        reach: if all {
            Reach::All
        } else {
            Reach::Networks(networks.join(", "))
        },
        login: false,
        dropped,
    })
}

/// The words of a line as OpenVPN reads them, so that a quote or backslash hides no setting.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some('\''), c) if c != '\'' => word.get_or_insert_default().push(c),
            (_, '\\') => word.get_or_insert_default().extend(chars.next()),
            (Some(open), c) if c == open => quote = None,
            (Some(_), c) => word.get_or_insert_default().push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, '#' | ';') if word.is_none() => break,
            (None, c) if c.is_whitespace() => words.extend(word.take()),
            (None, c) => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    if let Some(name) = words.first_mut()
        && let Some(rest) = name.strip_prefix("--")
    {
        *name = rest.to_owned();
    }
    words
}

fn openvpn(text: &str, folder: Option<&Path>) -> Result<Import, String> {
    let mut import = Import {
        kind: Kind::OpenVpn,
        config: String::new(),
        server: String::new(),
        reach: Reach::ServerDecides,
        login: false,
        dropped: Vec::new(),
    };
    // The end of the block of a key, which is copied as it is.
    let mut block: Option<String> = None;
    for line in text.lines() {
        if let Some(end) = &block {
            if line.trim_start().starts_with(end.as_str()) {
                block = None;
            }
            import.config.push_str(line);
            import.config.push('\n');
            continue;
        }
        let words = words(line);
        let Some(name) = words.first().map(String::as_str) else {
            continue;
        };
        let value = words.get(1).map(String::as_str);
        if let Some(tag) = name.strip_prefix('<').and_then(|n| n.strip_suffix('>')) {
            if UNSAFE.contains(&tag) {
                return Err(format!(
                    "The configuration has a block for {tag}, which can't be used."
                ));
            }
            if tag == "auth-user-pass" {
                return Err("The configuration has the password inside. Take out the block <auth-user-pass> and enter it here instead.".into());
            }
            // The settings in a <connection> are read like any other.
            if !tag.starts_with('/') && tag != "connection" {
                block = Some(format!("</{tag}>"));
            }
        } else if UNSAFE.contains(&name) {
            import.dropped.push(line.trim().to_owned());
            continue;
        } else if name == "auth-user-pass" {
            import.login = true;
            continue;
        } else if name == "askpass" {
            return Err("Its private key has a password, which would have to be typed at each connection. Save the key without one first.".into());
        } else if ["pkcs12", "crl-verify", "secret", "http-proxy-user-pass"].contains(&name) {
            return Err(format!("The setting {name} can't be used here."));
        } else if let (true, Some(file)) = (FILES.contains(&name), value)
            && file != "[inline]"
        {
            let path = folder.map(|folder| folder.join(file));
            let path = path.ok_or(format!(
                "It needs the file {file}. Choose the configuration as a file, with {file} beside it."
            ))?;
            let content = std::fs::read_to_string(&path)
                .map_err(|e| format!("It needs {}, which can't be read: {e}", path.display()))?;
            import
                .config
                .push_str(&format!("<{name}>\n{}\n</{name}>\n", content.trim()));
            if let ("tls-auth", Some(direction)) = (name, words.get(2)) {
                import
                    .config
                    .push_str(&format!("key-direction {direction}\n"));
            }
            continue;
        } else if name == "remote" && import.server.is_empty() {
            import.server = value.unwrap_or_default().to_owned();
        } else if name == "redirect-gateway" {
            import.reach = Reach::All;
        }
        import.config.push_str(line);
        import.config.push('\n');
    }
    if let Some(end) = block {
        return Err(format!("The configuration ends before {end}."));
    }
    if import.server.is_empty() {
        return Err(
            "This is neither a WireGuard nor an OpenVPN configuration: it names no server.".into(),
        );
    }
    Ok(import)
}

/// A name for the files, the service and the network interface, which has at most 15 characters.
/// `taken` are the ones in use.
pub(super) fn id(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut id = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            id.push(c);
        } else if !id.is_empty() && !id.ends_with('-') {
            id.push('-');
        }
    }
    id.truncate(12);
    let id = match id.trim_end_matches('-') {
        "" => "vpn",
        id => id,
    };
    if !taken(id) {
        return id.into();
    }
    (2..)
        .map(|n| format!("{}{n}", &id[..id.len().min(12)]))
        .find(|id| !taken(id))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WG: &str = "[Interface]\nPrivateKey = abc=\nAddress = 10.0.0.2/32\nDNS = 10.0.0.1\nPostUp = rm -rf /\npredown=evil\n\n[Peer]\nPublicKey = def=\nEndpoint = vpn.example.com:51820\nAllowedIPs = 0.0.0.0/0, ::/0\n";

    #[test]
    fn a_wireguard_file_loses_its_commands() {
        let import = read(WG, None).expect("valid");
        assert_eq!(import.kind, Kind::WireGuard);
        assert_eq!(import.server, "vpn.example.com:51820");
        assert_eq!(import.reach, Reach::All);
        assert_eq!(import.dropped, ["PostUp = rm -rf /", "predown=evil"]);
        assert!(!import.config.contains("rm -rf") && import.config.contains("DNS = 10.0.0.1"));
        let home = WG.replace("0.0.0.0/0, ::/0", "10.0.0.0/24");
        let reach = read(&home, None).expect("valid").reach;
        assert_eq!(reach, Reach::Networks("10.0.0.0/24".into()));
        assert!(read("[Interface]\nAddress = 1.2.3.4/32", None).is_err());
        assert!(read(" \n# only a comment", None).is_err());
    }

    #[test]
    fn an_openvpn_file_runs_nothing_however_it_is_written() {
        let text = "client\nremote vpn.example.com 1194\nup /tmp/a\n--down /tmp/b\n\"route-up\" x\n\\up y\nscript-security 2\n<connection>\nremote b.example.com\nplugin z.so\n</connection>\nauth-user-pass login.txt\n<ca>\nup is only text here\n</ca>\n";
        let import = read(text, None).expect("valid");
        assert_eq!(import.server, "vpn.example.com");
        assert!(import.login);
        assert_eq!(import.dropped.len(), 6, "{:?}", import.dropped);
        assert_eq!(
            import.config,
            "client\nremote vpn.example.com 1194\n<connection>\nremote b.example.com\n</connection>\n<ca>\nup is only text here\n</ca>\n"
        );
    }

    #[test]
    fn keys_beside_an_openvpn_file_are_put_into_it() {
        let dir = std::env::temp_dir().join(format!("tess-settings-vpn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch");
        std::fs::write(dir.join("ta.key"), "KEY\n").expect("written");
        let text = "remote a\ntls-auth ta.key 1\n";
        let import = read(text, Some(&dir)).expect("valid");
        std::fs::remove_dir_all(dir).expect("removed");
        assert_eq!(
            import.config,
            "remote a\n<tls-auth>\nKEY\n</tls-auth>\nkey-direction 1\n"
        );
        assert!(read(text, None).expect_err("no folder").contains("ta.key"));
    }

    #[test]
    fn ids_fit_an_interface() {
        let free = |_: &str| false;
        assert_eq!(id("My Work VPN (Amsterdam)", free), "my-work-vpn");
        assert_eq!(id("—", free), "vpn");
        assert_eq!(id("home", |id| id == "home" || id == "home2"), "home3");
        assert!(id(&"x".repeat(40), |id| id.len() == 12).len() <= 15);
    }
}
