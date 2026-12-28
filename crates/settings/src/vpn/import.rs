//! Turns the file a VPN server or provider gives into one this computer runs. Its programs run as
//! root, and both kinds have settings that run commands or read files. So the result is written
//! anew from the settings known to be harmless, and every other line is left out.

use g1::uic::tr;
use std::path::{Component, Path};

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

/// WireGuard's settings that are kept, by section.
const INTERFACE: [&str; 7] = [
    "PrivateKey",
    "Address",
    "DNS",
    "MTU",
    "ListenPort",
    "FwMark",
    "Table",
];
const PEER: [&str; 5] = [
    "PublicKey",
    "PresharedKey",
    "AllowedIPs",
    "Endpoint",
    "PersistentKeepalive",
];

/// OpenVPN's settings that are kept. None of them runs or loads something, or takes a file.
const SAFE: [&str; 88] = [
    "allow-compression",
    "allow-pull-fqdn",
    "auth",
    "auth-nocache",
    "block-ipv6",
    "cipher",
    "client",
    "comp-lzo",
    "comp-noadapt",
    "compress",
    "connect-retry",
    "connect-retry-max",
    "connect-timeout",
    "data-ciphers",
    "data-ciphers-fallback",
    "dev",
    "dev-type",
    "dhcp-option",
    "disable-dco",
    "dns",
    "ecdh-curve",
    "explicit-exit-notify",
    "fast-io",
    "float",
    "fragment",
    "hand-window",
    "http-proxy-option",
    "ifconfig",
    "ifconfig-ipv6",
    "inactive",
    "keepalive",
    "key-direction",
    "link-mtu",
    "lport",
    "mssfix",
    "mtu-disc",
    "mute",
    "mute-replay-warnings",
    "ncp-ciphers",
    "nobind",
    "ns-cert-type",
    "passtos",
    "peer-fingerprint",
    "persist-key",
    "persist-tun",
    "ping",
    "ping-exit",
    "ping-restart",
    "ping-timer-rem",
    "port",
    "proto",
    "proto-force",
    "pull",
    "pull-filter",
    "push-peer-info",
    "rcvbuf",
    "redirect-gateway",
    "redirect-private",
    "remote",
    "remote-cert-eku",
    "remote-cert-ku",
    "remote-cert-tls",
    "remote-random",
    "remote-random-hostname",
    "reneg-bytes",
    "reneg-pkts",
    "reneg-sec",
    "replay-window",
    "resolv-retry",
    "route",
    "route-delay",
    "route-gateway",
    "route-ipv6",
    "route-metric",
    "route-nopull",
    "rport",
    "server-poll-timeout",
    "sndbuf",
    "tls-cert-profile",
    "tls-cipher",
    "tls-ciphersuites",
    "tls-client",
    "tls-groups",
    "tls-timeout",
    "tls-version-max",
    "tls-version-min",
    "tun-mtu",
    "verify-x509-name",
];

/// OpenVPN's settings with a key or certificate, which goes into the configuration itself.
const FILES: [&str; 8] = [
    "ca",
    "cert",
    "crl-verify",
    "extra-certs",
    "key",
    "tls-auth",
    "tls-crypt",
    "tls-crypt-v2",
];

/// OpenVPN reads this many bytes of a line at most, and the rest as a line of its own.
const LINE: usize = 250;

/// Reads `text`. `folder` is where the file came from, for the keys that lie beside it.
pub(super) fn read(text: &str, folder: Option<&Path>) -> Result<Import, String> {
    let text = plain(text)?;
    let first = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with(['#', ';']));
    match first {
        None => Err(tr!("The configuration is empty.")),
        Some(line) if line.starts_with('[') => wireguard(&text),
        Some(_) => openvpn(&text, folder),
    }
}

/// `text` with the line ends of Linux. Other programs may drop control characters or end a line at
/// them, and then read something else than what is checked here.
fn plain(text: &str) -> Result<String, String> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    if text.contains(|c: char| c.is_control() && c != '\n' && c != '\t') {
        return Err(tr!(
            "It has control characters in it, which no VPN configuration needs."
        ));
    }
    Ok(text)
}

fn wireguard(text: &str) -> Result<Import, String> {
    let mut config = String::new();
    let mut dropped = Vec::new();
    let mut known: &[&str] = &[];
    let (mut server, mut networks) = (String::new(), Vec::new());
    let (mut private, mut public) = (false, false);
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            let (section, keys): (_, &[&str]) = match line.to_ascii_lowercase().as_str() {
                "[interface]" => ("[Interface]", &INTERFACE),
                "[peer]" => ("[Peer]", &PEER),
                _ => return Err(tr!("WireGuard has no section {line}.", line = line)),
            };
            known = keys;
            config.push_str(section);
            config.push('\n');
            continue;
        }
        let (key, value) = line.split_once('=').unwrap_or((line, ""));
        let (key, value) = (key.trim(), value.trim());
        let harmless = value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" \t+/=:.,%[]-_".contains(&b));
        let name = known.iter().find(|name| name.eq_ignore_ascii_case(key));
        let Some(name) = name.filter(|_| harmless) else {
            dropped.push(line.to_owned());
            continue;
        };
        match *name {
            "PrivateKey" => private = !value.is_empty(),
            "PublicKey" => public = !value.is_empty(),
            "Endpoint" if server.is_empty() => server = value.to_owned(),
            "AllowedIPs" => networks.extend(value.split(',').map(|ip| ip.trim().to_owned())),
            _ => {}
        }
        config.push_str(&format!("{name} = {value}\n"));
    }
    if !private {
        return Err(tr!(
            "This WireGuard configuration has no PrivateKey under [Interface]."
        ));
    }
    if !public {
        return Err(tr!(
            "This WireGuard configuration has no PublicKey under [Peer]."
        ));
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

/// The words of a line as OpenVPN reads them.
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
            (None, c) if c.is_ascii_whitespace() => words.extend(word.take()),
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

/// A setting as a line that OpenVPN can read in one way only.
fn line_of(words: &[String]) -> String {
    let quoted = words.iter().map(|word| {
        let simple = |b: u8| b.is_ascii_alphanumeric() || b"-_.:/,+=@%".contains(&b);
        if !word.is_empty() && word.bytes().all(simple) {
            word.clone()
        } else {
            format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\""))
        }
    });
    quoted.collect::<Vec<_>>().join(" ")
}

/// Whether a setting is kept as it is.
fn safe(words: &[String]) -> bool {
    let [name, values @ ..] = words else {
        return false;
    };
    match name.as_str() {
        // A third word is a file with a password, whose content goes to the proxy.
        "http-proxy" | "socks-proxy" => values.len() <= 2,
        // The third choice asks at the terminal.
        "auth-retry" => values.len() == 1 && ["none", "nointeract"].contains(&values[0].as_str()),
        // More of it writes what goes through the VPN to the log.
        "verb" => values.len() == 1 && ["0", "1", "2", "3", "4"].contains(&values[0].as_str()),
        name => SAFE.contains(&name),
    }
}

/// The block of a key or certificate. Its content must not end the block early.
fn block(name: &str, content: &str) -> Result<String, String> {
    let content = plain(content)?;
    let content = content.trim();
    let odd = |line: &str| line.len() > LINE || line.trim_start().starts_with('<');
    if content.is_empty() || content.lines().any(odd) {
        return Err(tr!(
            "What it has for {name} is no key or certificate.",
            name = name
        ));
    }
    if name == "key" && content.contains("ENCRYPTED") {
        return Err(tr!(
            "Its private key has a password, which would have to be typed at each connection. Save the key without one first."
        ));
    }
    Ok(format!("<{name}>\n{content}\n</{name}>\n"))
}

/// The content of `file`, which has to lie in `folder` or below it.
fn beside(folder: Option<&Path>, file: &str) -> Result<String, String> {
    let folder = folder.ok_or(tr!(
        "It needs the file {file}. Choose the configuration as a file, with {file} beside it.",
        file = file
    ))?;
    let inside = |part| matches!(part, Component::Normal(_) | Component::CurDir);
    if !Path::new(file).components().all(inside) {
        return Err(tr!(
            "It needs {file}. Put that beside it, and only its name in it.",
            file = file
        ));
    }
    let path = folder.join(file);
    std::fs::read_to_string(&path).map_err(|e| {
        tr!(
            "It needs {path}, which can't be read: {e}",
            path = path.display(),
            e = e
        )
    })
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
    let mut connection = false;
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.len() > LINE {
            return Err(tr!("It has a line that is too long for OpenVPN."));
        }
        let mut words = words(line);
        // `setenv opt` before a setting only allows OpenVPN not to know it.
        while words.len() > 2 && words[0] == "setenv" && words[1] == "opt" {
            words.drain(..2);
            if let Some(name) = words[0].strip_prefix("--") {
                words[0] = name.to_owned();
            }
        }
        let Some(name) = words.first().cloned() else {
            continue;
        };
        if name == "<connection>" || name == "</connection>" {
            let opens = name == "<connection>";
            if opens == connection || words.len() > 1 {
                return Err(tr!("Its <connection> blocks don't fit together."));
            }
            connection = opens;
            import.config.push_str(&format!("{name}\n"));
        } else if let Some(tag) = name.strip_prefix('<') {
            let tag = tag.strip_suffix('>').unwrap_or_default();
            if tag.is_empty() || tag.starts_with('/') || words.len() > 1 || connection {
                return Err(tr!(
                    "It has {name} where OpenVPN doesn't expect it.",
                    name = name
                ));
            }
            let end = format!("</{tag}>");
            let mut content = String::new();
            loop {
                match lines.next() {
                    None => return Err(tr!("The configuration ends before {end}.", end = end)),
                    Some(line) if line.trim_start().starts_with(&end) => break,
                    Some(line) => content.push_str(&format!("{line}\n")),
                }
            }
            if tag == "auth-user-pass" {
                return Err(tr!(
                    "The configuration has the password inside. Take out the block <auth-user-pass> and enter it here instead."
                ));
            } else if FILES.contains(&tag) || tag == "peer-fingerprint" {
                import.config.push_str(&block(tag, &content)?);
            } else {
                import.dropped.push(format!("<{tag}>"));
            }
        } else if name == "auth-user-pass" {
            import.login = true;
        } else if ["askpass", "pkcs12", "secret", "static-challenge"].contains(&name.as_str()) {
            return Err(tr!("The setting {name} can't be used here.", name = name));
        } else if FILES.contains(&name.as_str()) {
            let file = words.get(1).cloned().unwrap_or_default();
            let direction = words.get(2).filter(|_| name == "tls-auth");
            if words.len() > if direction.is_some() { 3 } else { 2 }
                || direction.is_some_and(|d| d != "0" && d != "1")
            {
                return Err(tr!(
                    "The setting {name} can't be used as it is written.",
                    name = name
                ));
            }
            // OpenVPN itself takes the block that is elsewhere in the file.
            if file != "[inline]" {
                let content = beside(folder, &file)?;
                import.config.push_str(&block(&name, &content)?);
            }
            if let Some(direction) = direction {
                import
                    .config
                    .push_str(&format!("key-direction {direction}\n"));
            }
        } else if safe(&words) {
            match name.as_str() {
                "remote" if import.server.is_empty() => {
                    import.server = words.get(1).cloned().unwrap_or_default();
                }
                "redirect-gateway" => import.reach = Reach::All,
                _ => {}
            }
            let line = line_of(&words);
            if line.len() > LINE {
                return Err(tr!("It has a line that is too long for OpenVPN."));
            }
            import.config.push_str(&format!("{line}\n"));
        } else {
            import.dropped.push(line.trim().to_owned());
        }
    }
    if connection {
        return Err(tr!("The configuration ends before </connection>."));
    }
    if import.server.is_empty() {
        return Err(tr!(
            "This is neither a WireGuard nor an OpenVPN configuration: it names no server."
        ));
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
    fn a_wireguard_file_hides_no_command() {
        assert!(read(&WG.replace("PostUp", "Post\0Up"), None).is_err());
        assert!(read(&WG.replace("PostUp", "MTU = 1\rPostUp"), None).is_err());
        for (from, to) in [
            ("PostUp", " pOsTuP\t"),
            ("PostUp", "Post\u{200b}Up"),
            ("PostUp", "New"),
        ] {
            let import = read(&WG.replace(from, to), None).expect("valid");
            assert!(!import.config.contains("rm"), "{to:?}");
            assert_eq!(import.dropped.len(), 2);
        }
        let odd = read(&WG.replace("10.0.0.1\n", "$(id)\n"), None).expect("valid");
        assert!(!odd.config.contains("$("));
        assert!(read(&WG.replace("\r\n", "\n").replace('\n', "\r\n"), None).is_ok());
    }

    #[test]
    fn an_openvpn_file_runs_nothing_however_it_is_written() {
        for line in [
            "up /x",
            "--up /x",
            "\"up\" /x",
            "\\up /x",
            "script-security 2",
            "setenv opt up /x",
            "setenv opt script-security 2",
            "setenv opt plugin /x.so",
            "setenv opt setenv opt --up /x",
            "'setenv' \"opt\" up /x",
            "setenv LD_PRELOAD /x.so",
            "setenv PATH /x",
            "setenv-safe a b",
            "pkcs11-providers /x.so",
            "http-proxy host 80 /etc/shadow",
            "http-proxy host 80 /etc/shadow basic",
            "setenv opt http-proxy host 80 /etc/shadow",
            "socks-proxy host 80 /etc/shadow",
            "config /x",
            "capath /x",
            "auth-gen-token-secret /x",
            "dev-node /x",
            "management /x unix",
            "log /x",
            "verb 11",
            "auth-retry interact",
            "some-setting-of-tomorrow /x",
        ] {
            for text in [
                format!("remote a\n{line}\n"),
                format!("remote a\n<connection>\nremote b\n{line}\n</connection>\n"),
            ] {
                let import = read(&text, None).unwrap_or_else(|e| panic!("{line}: {e}"));
                assert_eq!(import.dropped, [line], "{text}");
                assert!(!import.config.contains("/x") && !import.config.contains("shadow"));
            }
        }
    }

    #[test]
    fn openvpn_can_read_the_result_in_one_way_only() {
        // The end of a line that is too long would be a line of its own.
        let long = format!("remote a{}up /x\n", " ".repeat(300));
        assert!(read(&long, None).is_err());
        let long = format!("remote a\n<ca>\n{}</ca>\nup /x\n</ca>\n", "a".repeat(255));
        assert!(read(&long, None).is_err());
        for text in [
            "remote a\n<ca> x\nup /x\n</ca>\n",
            "remote a\n<ca>\nkey\n",
            "remote a\n<ca>\n<connection>\n</ca>\n",
            "remote a\n<connection>\n<ca>\nx\n</ca>\n</connection>\n",
            "remote a\n<connection>\nremote b\n",
            "remote a\0\n",
        ] {
            assert!(read(text, None).is_err(), "{text:?}");
        }
        let import = read(
            "remote a\n<up>\n/x\n</up>\n<ca>\nup is text here\n</ca> up\n",
            None,
        );
        let import = import.expect("valid");
        assert_eq!(import.dropped, ["<up>"]);
        assert_eq!(import.config, "remote a\n<ca>\nup is text here\n</ca>\n");
        let quoted = read(
            "remote a\nverify-x509-name \"C=NL, CN=a \\\"b\\\"\" subject\n",
            None,
        );
        assert_eq!(
            quoted.expect("valid").config,
            "remote a\nverify-x509-name \"C=NL, CN=a \\\"b\\\"\" subject\n"
        );
    }

    #[test]
    fn a_provider_s_file_keeps_what_it_needs() {
        let text = "client\ndev tun\nproto udp\nremote nl.example.com 1194\nresolv-retry infinite\nremote-random\nnobind\ntun-mtu 1500\nmssfix 1450\npersist-key\npersist-tun\nping 15\nping-restart 0\nreneg-sec 0\nremote-cert-tls server\nauth-user-pass login.txt\nverb 3\ncipher AES-256-GCM\nauth SHA512\nkey-direction 1\nsetenv opt block-outside-dns\n<ca>\nCERT\n</ca>\n<tls-crypt>\nKEY\n</tls-crypt>\n";
        let import = read(text, None).expect("valid");
        assert_eq!(import.server, "nl.example.com");
        assert!(import.login);
        assert_eq!(import.dropped, ["setenv opt block-outside-dns"]);
        let kept = text
            .replace("auth-user-pass login.txt\n", "")
            .replace("setenv opt block-outside-dns\n", "");
        assert_eq!(import.config, kept);
    }

    #[test]
    fn keys_beside_an_openvpn_file_are_put_into_it() {
        let dir = std::env::temp_dir().join(format!("tess-settings-vpn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch");
        std::fs::write(dir.join("ta.key"), "KEY\n").expect("written");
        std::fs::write(dir.join("evil.key"), "KEY\n</tls-auth>\nup /x\n").expect("written");
        let text = "remote a\ntls-auth ta.key 1\n";
        let import = read(text, Some(&dir));
        let evil = read(&text.replace("ta.key", "evil.key"), Some(&dir));
        let outside = ["/etc/passwd", "../ta.key", "./../ta.key"]
            .map(|file| read(&text.replace("ta.key", file), Some(&dir)));
        std::fs::remove_dir_all(dir).expect("removed");
        assert_eq!(
            import.expect("valid").config,
            "remote a\n<tls-auth>\nKEY\n</tls-auth>\nkey-direction 1\n"
        );
        assert!(evil.is_err() && outside.iter().all(Result::is_err));
        assert!(read(text, None).expect_err("no folder").contains("ta.key"));
        assert!(read("remote a\ntls-auth [inline] \"1\\nup\"\n", None).is_err());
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
