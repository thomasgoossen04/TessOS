//! Installing from TessOS's repository with a package list that matches its server.
//!
//! A build can replace packages on the server without raising their versions. A list from before it,
//! such as the one an ISO brings, then names checksums that the downloads don't have.

/// Gets the list of `[tessos]` in the pacman configuration `$1`, then runs the other arguments.
/// `-Syy`, because pacman keeps a list that is newer than the server's, and the copy of the ISO is
/// left out, as its list is the old one. Arch's lists stay as they are: with new ones, installing
/// would mix new packages into a system that has not been updated.
const REFRESH: &str = r#"conf=$(mktemp) || exit 1
awk '/^\[/ { keep = $0 == "[options]" || $0 == "[tessos]" } keep' "$1" >"$conf"
shift
if grep -q '^Server *= *https*:' "$conf"; then
    sed -i '/^Server *= *file:/d' "$conf"
fi
pacman --config "$conf" -Syy >/dev/null 2>&1 ||
    echo "Could not refresh the list of TessOS packages, so the last one is used." >&2
rm -f "$conf"
exec "$@""#;

/// `command` for root, after a refresh of the list of TessOS's packages. Without a connection it
/// runs with the list that is there.
pub fn fresh(command: &[&str]) -> Vec<String> {
    let before = ["/usr/bin/sh", "-c", REFRESH, "sh", "/etc/pacman.conf"];
    let all = before.iter().chain(command);
    all.map(|word| (*word).to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    /// What `pacman` is given for `conf`, and what the script prints, when the refresh exits with
    /// `status`.
    fn refreshed(name: &str, conf: &str, status: u8) -> (String, String) {
        let dir = std::env::temp_dir().join(format!("tess-fresh-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch");
        let pacman = dir.join("pacman");
        let stub = format!(
            "#!/bin/sh\necho \"$1 $3\" >'{0}/seen'\ncat \"$2\" >>'{0}/seen'\nexit {status}\n",
            dir.display()
        );
        std::fs::write(&pacman, stub).expect("stub");
        std::fs::set_permissions(&pacman, PermissionsExt::from_mode(0o755)).expect("mode");
        std::fs::write(dir.join("pacman.conf"), conf).expect("conf");
        let out = Command::new("sh")
            .args(["-c", REFRESH, "sh"])
            .arg(dir.join("pacman.conf"))
            .args(["echo", "installed", "a b"])
            .env("PATH", format!("{}:/usr/bin", dir.display()))
            .output()
            .expect("sh");
        assert!(out.status.success());
        let seen = std::fs::read_to_string(dir.join("seen")).expect("seen");
        std::fs::remove_dir_all(dir).expect("cleanup");
        (seen, String::from_utf8_lossy(&out.stdout).into_owned())
    }

    #[test]
    fn only_the_list_of_tessos_is_refreshed_and_from_its_server() {
        let conf = "[options]\nSigLevel = Required\n[tessos]\nServer = https://a/nightly\n\
            Server = file:///copy\n[core]\nInclude = /etc/pacman.d/mirrorlist\n";
        let (seen, said) = refreshed("server", conf, 0);
        assert_eq!(
            seen,
            "--config -Syy\n[options]\nSigLevel = Required\n[tessos]\nServer = https://a/nightly\n"
        );
        assert_eq!(said, "installed a b\n");
    }

    #[test]
    fn a_system_with_only_the_copy_keeps_it_and_a_failure_still_installs() {
        let (seen, said) = refreshed("copy", "[tessos]\nServer = file:///copy\n", 1);
        assert_eq!(seen, "--config -Syy\n[tessos]\nServer = file:///copy\n");
        assert_eq!(said, "installed a b\n");
    }
}
