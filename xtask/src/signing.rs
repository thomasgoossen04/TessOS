//! The keys that sign the package repository. Installed systems require a signature on every package
//! and on the database. A release has the release key, whose secret half is in the GnuPG keyring of
//! the human who made it with `cargo xtask key`. Every other build has the development key of this
//! checkout, made on first use in `work/signing`, and only systems installed from its ISOs trust it.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::repo;

/// The public half of the development key, beside the packages it signs.
pub(crate) const DEV_KEYRING: &str = "tessos-dev.gpg";
/// The fingerprint of that key, in the form `pacman-key --populate` reads.
pub(crate) const DEV_TRUSTED: &str = "tessos-dev-trusted";

/// A key in a GnuPG home, the user's own unless `home` is set.
pub(crate) struct Key {
    home: Option<PathBuf>,
    fingerprint: String,
}

impl Key {
    /// The key of this checkout, which has no passphrase.
    pub(crate) fn development(root: &Path) -> Result<Key, String> {
        development_in(&root.join("work").join("signing"))
    }

    /// The release key, as the public half in `pkg/tessos-keyring` names it.
    pub(crate) fn release(root: &Path) -> Result<Key, String> {
        let path = keyring(root).join("tessos-trusted");
        let text = std::fs::read_to_string(&path)
            .map_err(|_| "there is no release key; run `cargo xtask key` first".to_string())?;
        let fingerprint = text
            .split(':')
            .next()
            .map(str::trim)
            .filter(|f| !f.is_empty())
            .ok_or_else(|| format!("no fingerprint in {}", path.display()))?;
        Ok(Key {
            home: None,
            fingerprint: fingerprint.into(),
        })
    }

    pub(crate) fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// The public half, in the binary form of a keyring file.
    pub(crate) fn public(&self) -> Result<Vec<u8>, String> {
        let out = gpg(self.home.as_deref())
            .args(["--export", &self.fingerprint])
            .output()
            .map_err(|e| format!("can't run gpg: {e}"))?;
        if !out.status.success() || out.stdout.is_empty() {
            return Err(format!("gpg can't export the key {}", self.fingerprint));
        }
        Ok(out.stdout)
    }

    /// Signs every package in `dir` and then its database, replacing the signatures there.
    pub(crate) fn sign_repository(&self, dir: &Path) -> Result<(), String> {
        for old in repo::entries(dir)? {
            if old.extension().is_some_and(|e| e == "sig") {
                std::fs::remove_file(&old)
                    .map_err(|e| format!("can't remove {}: {e}", old.display()))?;
            }
        }
        let mut files = repo::packages(dir)?;
        files.extend(repo::databases(dir));
        let signed = files.iter().try_for_each(|file| self.sign(file));
        self.stop_agent();
        signed
    }

    fn sign(&self, file: &Path) -> Result<(), String> {
        let status = gpg(self.home.as_deref())
            .args(["--batch", "--yes", "--quiet", "--no-armor", "--local-user"])
            .arg(&self.fingerprint)
            .arg("--output")
            .arg(signature(file))
            .arg("--detach-sign")
            .arg(file)
            .status()
            .map_err(|e| format!("can't run gpg: {e}"))?;
        if !status.success() {
            return Err(format!("gpg can't sign {}: {status}", file.display()));
        }
        Ok(())
    }

    /// Ends the agent that gpg starts for a home of its own.
    fn stop_agent(&self) {
        if let Some(home) = &self.home {
            let _ = Command::new("gpgconf")
                .arg("--homedir")
                .arg(home)
                .args(["--kill", "gpg-agent"])
                .status();
        }
    }
}

/// `cargo xtask key`: makes the release key in the human's GnuPG keyring, asking for a passphrase,
/// and puts its public half where `tessos-keyring` ships it from.
pub(crate) fn create(root: &Path) -> Result<(), String> {
    crate::refuse_agents("make the release key")?;
    if let Ok(key) = Key::release(root) {
        return Err(format!(
            "there is a release key already: {}",
            key.fingerprint
        ));
    }
    let key = generate(None, "TessOS packages", &[])?;
    let dir = keyring(root);
    write(&dir.join("tessos.gpg"), &key.public()?)?;
    write(&dir.join("tessos-trusted"), trusted(&key).as_bytes())?;
    println!("The release key is {}.", key.fingerprint);
    println!(
        "Commit pkg/tessos-keyring, and keep a copy of the secret half off this computer, from:"
    );
    println!(
        "  gpg --armor --export-secret-keys {} > tessos-secret.asc",
        key.fingerprint
    );
    Ok(())
}

/// Checks the signature of `file` against the public keys in `keyring`.
pub(crate) fn verify(keyring: &Path, file: &Path) -> Result<(), String> {
    let out = Command::new("gpgv")
        .arg("--keyring")
        .arg(keyring)
        .arg(signature(file))
        .arg(file)
        .output()
        .map_err(|e| format!("can't run gpgv: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "the signature of {} is not from {}: {}",
            file.display(),
            keyring.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

/// The folder of the package that ships the release key.
pub(crate) fn keyring(root: &Path) -> PathBuf {
    root.join("pkg").join("tessos-keyring")
}

pub(crate) fn signature(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".sig");
    name.into()
}

/// What `pacman-key --populate` reads beside a keyring to trust its key.
pub(crate) fn trusted(key: &Key) -> String {
    format!("{}:4:\n", key.fingerprint)
}

fn development_in(home: &Path) -> Result<Key, String> {
    let name = home.join("fingerprint");
    if let Ok(fingerprint) = std::fs::read_to_string(&name) {
        return Ok(Key {
            home: Some(home.into()),
            fingerprint,
        });
    }
    std::fs::create_dir_all(home)
        .and_then(|()| std::fs::set_permissions(home, std::fs::Permissions::from_mode(0o700)))
        .map_err(|e| format!("can't create {}: {e}", home.display()))?;
    let key = generate(
        Some(home),
        "TessOS development packages",
        &["--batch", "--passphrase", "", "--pinentry-mode", "loopback"],
    )?;
    write(&name, key.fingerprint.as_bytes())?;
    Ok(key)
}

fn generate(home: Option<&Path>, name: &str, options: &[&str]) -> Result<Key, String> {
    let out = gpg(home)
        .args(options)
        .args(["--status-fd", "1", "--quick-generate-key", name])
        .args(["ed25519", "sign", "never"])
        .stdin(Stdio::inherit())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("can't run gpg: {e}"))?;
    let fingerprint = created(&String::from_utf8_lossy(&out.stdout));
    match fingerprint {
        Some(fingerprint) if out.status.success() => Ok(Key {
            home: home.map(Path::to_path_buf),
            fingerprint,
        }),
        _ => Err(format!("gpg made no key: {}", out.status)),
    }
}

/// The fingerprint in gpg's status line about a new key.
fn created(status: &str) -> Option<String> {
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("[GNUPG:] KEY_CREATED "))?;
    line.split_whitespace().nth(1).map(str::to_string)
}

fn gpg(home: Option<&Path>) -> Command {
    let mut command = Command::new("gpg");
    if let Some(home) = home {
        command.arg("--homedir").arg(home).arg("--quiet");
    }
    command
}

fn write(path: &Path, contents: &[u8]) -> Result<(), String> {
    std::fs::write(path, contents).map_err(|e| format!("can't write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_package_fails_the_check_of_its_signature() {
        let dir = std::env::temp_dir().join(format!("xtask-signing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let key = development_in(&dir.join("home")).expect("key");
        let again = development_in(&dir.join("home")).expect("the same key");
        assert_eq!(key.fingerprint, again.fingerprint);
        let public = dir.join(DEV_KEYRING);
        write(&public, &key.public().expect("public half")).expect("keyring");
        let packages = dir.join("repo");
        std::fs::create_dir_all(&packages).expect("folder");
        let package = packages.join("a-1-1-any.pkg.tar.zst");
        for file in [&package].into_iter().chain(&repo::databases(&packages)) {
            write(file, b"contents").expect("file");
        }
        write(&packages.join("gone-1-1-any.pkg.tar.zst.sig"), b"old").expect("file");

        key.sign_repository(&packages).expect("signed");
        assert!(!packages.join("gone-1-1-any.pkg.tar.zst.sig").exists());
        for file in [&package].into_iter().chain(&repo::databases(&packages)) {
            verify(&public, file).expect("a good signature");
        }
        write(&package, b"changed").expect("file");
        assert!(verify(&public, &package).is_err());
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn reads_the_fingerprint_of_a_new_key() {
        let status = "[GNUPG:] KEY_CONSIDERED A 0\n[GNUPG:] KEY_CREATED P ABCD\n";
        assert_eq!(created(status).as_deref(), Some("ABCD"));
        assert_eq!(created("[GNUPG:] FAILURE gpg-exit 1\n"), None);
    }
}
