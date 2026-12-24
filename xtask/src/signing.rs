//! The keys that sign the package repository. Installed systems require a signature on every package
//! and on the database. A release has the release key, whose secret half is in the GnuPG keyring of
//! the human who made it with `cargo xtask key`, and in a secret of the release workflow. Nightly
//! builds have a key of their own. Every other build has the development key of this checkout, made on
//! first use in `work/signing`, and only systems installed from its ISOs trust it.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::release::Channel;
use crate::repo;

/// The public half of the development key, beside the packages it signs.
pub(crate) const DEV_KEYRING: &str = "tessos-dev.gpg";
/// The fingerprint of that key, in the form `pacman-key --populate` reads.
pub(crate) const DEV_TRUSTED: &str = "tessos-dev-trusted";
/// Both files of the development key, and those of the nightly key, the public half first.
pub(crate) const DEV_FILES: [&str; 2] = [DEV_KEYRING, DEV_TRUSTED];
pub(crate) const NIGHTLY_FILES: [&str; 2] = ["tessos-nightly.gpg", "tessos-nightly-trusted"];

/// A key in a GnuPG home, the user's own unless `home` is set.
pub(crate) struct Key {
    home: Option<PathBuf>,
    fingerprint: String,
    /// Given to gpg, which otherwise asks for it.
    passphrase: Option<String>,
    /// The home holds an imported secret key and goes with this value.
    temporary: bool,
}

impl Drop for Key {
    fn drop(&mut self) {
        if let (true, Some(home)) = (self.temporary, &self.home) {
            self.stop_agent();
            if let Err(error) = std::fs::remove_dir_all(home) {
                eprintln!("warning: remove {} yourself: {error}", home.display());
            }
        }
    }
}

impl Key {
    /// The key of this checkout, which has no passphrase.
    pub(crate) fn development(root: &Path) -> Result<Key, String> {
        development_in(&root.join("work").join("signing"))
    }

    /// The key of a release `channel` in the human's keyring, as its public half in the source
    /// names it.
    pub(crate) fn release(root: &Path, channel: Channel) -> Result<Key, String> {
        let [_, path] = files(root, channel);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let fingerprint = text.split(':').next().unwrap_or_default().trim();
        if fingerprint.is_empty() {
            return Err(format!(
                "there is no {channel} key; run `cargo xtask key{}` first",
                if channel == Channel::Nightly {
                    " --nightly"
                } else {
                    ""
                }
            ));
        }
        Ok(Key {
            home: None,
            fingerprint: fingerprint.into(),
            passphrase: None,
            temporary: false,
        })
    }

    /// The same key from `secret`: a line with its passphrase, which may be empty, and then the
    /// secret half as `gpg --armor --export-secret-keys` writes it.
    pub(crate) fn imported(root: &Path, channel: Channel, secret: &str) -> Result<Key, String> {
        let public = Key::release(root, channel)?;
        let (passphrase, secret) = secret.split_once('\n').ok_or("the secret has no key")?;
        let key = Key {
            home: Some(root.join("work").join("release-key")),
            fingerprint: public.fingerprint.clone(),
            passphrase: Some(passphrase.trim_end_matches('\r').into()),
            temporary: true,
        };
        let home = key.home.as_deref().ok_or("no folder for the key")?;
        make_home(home)?;
        let mut import = gpg(Some(home));
        import.args(["--batch", "--import"]);
        feed(&mut import, secret)?;
        Ok(key)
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

    pub(crate) fn sign(&self, file: &Path) -> Result<(), String> {
        let mut command = gpg(self.home.as_deref());
        command.args(["--batch", "--yes", "--quiet", "--no-armor", "--local-user"]);
        command.arg(&self.fingerprint);
        if self.passphrase.is_some() {
            command.args(["--pinentry-mode", "loopback", "--passphrase-fd", "0"]);
        }
        command.arg("--output").arg(signature(file));
        command.arg("--detach-sign").arg(file);
        let signed = match &self.passphrase {
            Some(passphrase) => feed(&mut command, passphrase),
            None => match command.status() {
                Ok(status) if status.success() => Ok(()),
                Ok(status) => Err(status.to_string()),
                Err(e) => Err(format!("can't run gpg: {e}")),
            },
        };
        signed.map_err(|e| format!("gpg can't sign {}: {e}", file.display()))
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

/// `cargo xtask key [--nightly]`: makes the key of `channel` in the human's GnuPG keyring and puts
/// its public half in the source. The release key asks for a passphrase. The nightly key has none, as
/// it is only used by a workflow that nobody watches.
pub(crate) fn create(root: &Path, channel: Channel) -> Result<(), String> {
    crate::refuse_agents("make a release key")?;
    if let Ok(key) = Key::release(root, channel) {
        return Err(format!(
            "there is a {channel} key already: {}",
            key.fingerprint
        ));
    }
    let key = match channel {
        Channel::Nightly => generate(None, "TessOS nightly packages", UNPROTECTED)?,
        _ => generate(None, "TessOS packages", &[])?,
    };
    let [public, trust] = files(root, channel);
    write(&public, &key.public()?)?;
    write(&trust, trusted(&key).as_bytes())?;
    println!("The {channel} key is {}.", key.fingerprint);
    println!("Commit {} and {}.", public.display(), trust.display());
    println!("docs/repo/releasing.md says how the workflow gets the secret half.");
    println!("Keep a copy of it off this computer, from:");
    println!(
        "  gpg --armor --export-secret-keys {} > tessos-{channel}-secret.asc",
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

/// The public half of the key of `channel` in the source, and its fingerprint.
pub(crate) fn files(root: &Path, channel: Channel) -> [PathBuf; 2] {
    match channel {
        Channel::Nightly => NIGHTLY_FILES.map(|name| root.join("assets").join("keys").join(name)),
        _ => ["tessos.gpg", "tessos-trusted"].map(|name| keyring(root).join(name)),
    }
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
            passphrase: None,
            temporary: false,
        });
    }
    make_home(home)?;
    let key = generate(Some(home), "TessOS development packages", UNPROTECTED)?;
    write(&name, key.fingerprint.as_bytes())?;
    Ok(key)
}

fn make_home(home: &Path) -> Result<(), String> {
    std::fs::create_dir_all(home)
        .and_then(|()| std::fs::set_permissions(home, std::fs::Permissions::from_mode(0o700)))
        .map_err(|e| format!("can't create {}: {e}", home.display()))
}

/// Runs a command that reads `input`.
fn feed(command: &mut Command, input: &str) -> Result<(), String> {
    let mut child = command
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run gpg: {e}"))?;
    let written = child
        .stdin
        .take()
        .ok_or("gpg takes no input")?
        .write_all(input.as_bytes());
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(status.to_string());
    }
    written.map_err(|e| e.to_string())
}

/// The options that make a key without a passphrase.
const UNPROTECTED: &[&str] = &["--batch", "--passphrase", "", "--pinentry-mode", "loopback"];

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
            passphrase: None,
            temporary: false,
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
    fn a_key_with_a_passphrase_signs_from_a_secret_and_leaves_nothing() {
        let dir = std::env::temp_dir().join(format!("xtask-imported-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let home = dir.join("home");
        make_home(&home).expect("home");
        let protected = [
            "--batch",
            "--passphrase",
            "se cret",
            "--pinentry-mode",
            "loopback",
        ];
        let made = generate(Some(&home), "test", &protected).expect("key");
        let [public, trust] = files(&dir, Channel::Nightly);
        std::fs::create_dir_all(public.parent().expect("folder")).expect("folder");
        write(&public, &made.public().expect("public half")).expect("file");
        write(&trust, trusted(&made).as_bytes()).expect("file");
        let secret = gpg(Some(&home))
            .args([
                "--batch",
                "--pinentry-mode",
                "loopback",
                "--passphrase",
                "se cret",
            ])
            .args(["--armor", "--export-secret-keys"])
            .output()
            .expect("gpg");
        made.stop_agent();
        let secret = String::from_utf8(secret.stdout).expect("armor");

        let file = dir.join("file");
        write(&file, b"contents").expect("file");
        let import = |passphrase: &str| {
            Key::imported(&dir, Channel::Nightly, &format!("{passphrase}\n{secret}")).expect("key")
        };
        assert!(import("wrong").sign(&file).is_err());
        import("se cret").sign(&file).expect("signed");
        verify(&public, &file).expect("a good signature");
        assert!(!dir.join("work/release-key").exists());
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn reads_the_fingerprint_of_a_new_key() {
        let status = "[GNUPG:] KEY_CONSIDERED A 0\n[GNUPG:] KEY_CREATED P ABCD\n";
        assert_eq!(created(status).as_deref(), Some("ABCD"));
        assert_eq!(created("[GNUPG:] FAILURE gpg-exit 1\n"), None);
    }
}
