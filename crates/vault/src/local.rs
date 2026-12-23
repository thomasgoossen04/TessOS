//! Vaultwarden on this computer, as a service of the owner that only this computer reaches. See
//! `docs/vault/index.md`.

use std::net::TcpListener;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const SERVICE: &str = "tess-vault-server.service";
/// Installs Vaultwarden and prints a certificate for `localhost` with its key.
const HELPER: &str = "/usr/lib/tessos/tess-vault-local";
const WEB: &str = "/usr/share/webapps/vaultwarden-web";
const PORTS: std::ops::Range<u16> = 8222..8322;

fn folder(home: &Path) -> PathBuf {
    home.join(".local/share/tessos/vault")
}

fn settings(folder: &Path, port: u16, signups: bool) -> String {
    let folder = folder.display();
    format!(
        "DATA_FOLDER='{folder}'\n\
         ROCKET_ADDRESS=127.0.0.1\n\
         ROCKET_PORT={port}\n\
         ROCKET_TLS='{{certs=\"{folder}/cert.pem\",key=\"{folder}/key.pem\"}}'\n\
         DOMAIN=https://localhost:{port}\n\
         WEB_VAULT_FOLDER={WEB}\n\
         WEB_VAULT_ENABLED=true\n\
         INVITATIONS_ALLOWED=false\n\
         SIGNUPS_ALLOWED={signups}\n"
    )
}

fn port_of(settings: &str) -> Option<u16> {
    settings
        .lines()
        .find_map(|line| line.strip_prefix("ROCKET_PORT=")?.parse().ok())
}

fn write_private(path: &Path, text: &str) -> Result<(), String> {
    let write = || {
        use std::io::Write;
        drop(std::fs::remove_file(path));
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?
            .write_all(text.as_bytes())
    };
    write().map_err(|e| format!("can't write {}: {e}", path.display()))
}

/// The certificate and the key in the output of [`HELPER`].
fn split(output: &str) -> Option<(String, String)> {
    let block = |kind: &str| {
        let (begin, end) = (
            format!("-----BEGIN {kind}-----"),
            format!("-----END {kind}-----"),
        );
        let from = output.find(&begin)?;
        let to = from + output[from..].find(&end)? + end.len();
        Some(format!("{}\n", &output[from..to]))
    };
    Some((block("CERTIFICATE")?, block("PRIVATE KEY")?))
}

fn systemctl(args: &[&str]) -> Result<(), String> {
    let output = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .output()
        .map_err(|e| format!("can't run systemctl: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().into())
    }
}

/// Installs and starts the server and returns its address. An administrator has to agree. A vault
/// that is there already is kept.
pub(crate) fn install(home: &Path) -> Result<String, String> {
    let folder = folder(home);
    if folder.to_string_lossy().contains(['\'', '"', '\\', '\n']) {
        return Err("Your home folder has a quote in its name, which the server can't use.".into());
    }
    let output = Command::new("pkexec")
        .arg(HELPER)
        .output()
        .map_err(|e| format!("can't run pkexec: {e}"))?;
    if !output.status.success() {
        return Err(match output.status.code() {
            Some(126) => "An administrator has to allow this.".into(),
            _ => {
                let said = String::from_utf8_lossy(&output.stderr);
                let last = said.lines().rfind(|line| !line.trim().is_empty());
                format!("Can't install the server: {}", last.unwrap_or("it failed"))
            }
        });
    }
    let (cert, key) =
        split(&String::from_utf8_lossy(&output.stdout)).ok_or("the certificate is missing")?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)
        .map_err(|e| format!("can't make {}: {e}", folder.display()))?;
    write_private(&folder.join("cert.pem"), &cert)?;
    write_private(&folder.join("key.pem"), &key)?;
    let file = folder.join("server.env");
    let known = std::fs::read_to_string(&file)
        .ok()
        .as_deref()
        .and_then(port_of);
    let port = known
        .or_else(|| {
            PORTS
                .into_iter()
                .find(|p| TcpListener::bind(("127.0.0.1", *p)).is_ok())
        })
        .ok_or("no port is free for the server")?;
    write_private(&file, &settings(&folder, port, true))?;
    start(home)?;
    Ok(format!("https://localhost:{port}"))
}

/// Starts the server with its settings and waits until it answers.
pub(crate) fn start(home: &Path) -> Result<(), String> {
    systemctl(&["enable", SERVICE])?;
    systemctl(&["restart", SERVICE])?;
    let text = std::fs::read_to_string(folder(home).join("server.env")).unwrap_or_default();
    let port = port_of(&text).ok_or("the server has no settings")?;
    let end = Instant::now() + Duration::from_secs(20);
    // Fails as well if the computer doesn't trust the certificate.
    let answers = || {
        Command::new("curl")
            .args(["--silent", "--fail", "--output", "/dev/null"])
            .arg(format!("https://localhost:{port}/alive"))
            .status()
            .is_ok_and(|status| status.success())
    };
    while !answers() {
        if Instant::now() > end {
            return Err(format!(
                "The server doesn't start. See: journalctl --user -u {SERVICE}"
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

pub(crate) fn stop() -> Result<(), String> {
    systemctl(&["disable", "--now", SERVICE])
}

/// Lets nobody else make an account, once the owner has one.
pub(crate) fn close_signups(home: &Path) -> Result<(), String> {
    let folder = folder(home);
    let file = folder.join("server.env");
    let port = port_of(&std::fs::read_to_string(&file).unwrap_or_default())
        .ok_or("the server has no settings")?;
    write_private(&file, &settings(&folder, port, false))?;
    start(home)
}

/// Saves a copy of the vault in a new folder in `to` and returns it. The passwords in it are
/// encrypted with the master password.
pub(crate) fn backup(home: &Path, to: &Path) -> Result<PathBuf, String> {
    let folder = folder(home);
    let failed = |e: std::io::Error| format!("can't save a copy: {e}");
    let copies = || -> std::io::Result<Vec<PathBuf>> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(&folder)?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                name.starts_with("db_") && name.ends_with(".sqlite3")
            })
            .collect();
        found.sort();
        Ok(found)
    };
    // The database is in use, so Vaultwarden makes the copy of it.
    let output = Command::new("vaultwarden")
        .arg("backup")
        .current_dir(&folder)
        .env("DATA_FOLDER", &folder)
        .output()
        .map_err(|e| format!("can't run vaultwarden: {e}"))?;
    let made = copies().map_err(failed)?;
    let Some(newest) = made.last().filter(|_| output.status.success()) else {
        let said = String::from_utf8_lossy(&output.stdout);
        return Err(format!("can't save a copy: {}", said.trim()));
    };
    let stamp = newest.file_stem().unwrap_or_default().to_string_lossy();
    let target = to.join(format!("Vault copy {}", stamp.trim_start_matches("db_")));
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&target)
        .map_err(failed)?;
    std::fs::copy(newest, target.join("db.sqlite3")).map_err(failed)?;
    let attachments = folder.join("attachments");
    if attachments.is_dir() {
        let status = Command::new("cp")
            .args(["-r", "--"])
            .arg(&attachments)
            .arg(&target)
            .status()
            .map_err(failed)?;
        if !status.success() {
            return Err("can't copy the attachments".into());
        }
    }
    for path in &made {
        std::fs::remove_file(path).map_err(failed)?;
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_is_only_for_this_computer() {
        let text = settings(Path::new("/home/a b/v"), 8225, false);
        assert_eq!(port_of(&text), Some(8225));
        for line in [
            "ROCKET_ADDRESS=127.0.0.1",
            "SIGNUPS_ALLOWED=false",
            "DATA_FOLDER='/home/a b/v'",
            "ROCKET_TLS='{certs=\"/home/a b/v/cert.pem\",key=\"/home/a b/v/key.pem\"}'",
        ] {
            assert!(text.lines().any(|l| l == line), "{line}");
        }
    }

    #[test]
    fn finds_the_certificate_and_its_key() {
        let cert = "-----BEGIN CERTIFICATE-----\nAA\n-----END CERTIFICATE-----\n";
        let key = "-----BEGIN PRIVATE KEY-----\nBB\n-----END PRIVATE KEY-----\n";
        assert_eq!(
            split(&format!("noise\n{cert}{key}")),
            Some((cert.into(), key.into()))
        );
        assert_eq!(split(cert), None);
    }
}
