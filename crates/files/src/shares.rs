//! Folders on other computers, which gvfs shows as folders of this one: Windows and NAS shares
//! (`smb://`), SSH (`sftp://`), WebDAV and FTP. `gio` connects them.

use g1::uic::tr;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::paths;

/// The longest a server may take.
const PATIENCE: Duration = Duration::from_secs(45);

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Share {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
}

/// Who connects. An empty user is a guest.
#[derive(Clone, Default)]
pub(crate) struct Login {
    pub(crate) user: String,
    pub(crate) password: String,
}

fn root() -> PathBuf {
    paths::runtime().join("gvfs")
}

/// The connected shares.
pub(crate) fn list() -> Vec<Share> {
    let mut shares: Vec<Share> = std::fs::read_dir(root())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let folder = e.file_name().to_string_lossy().into_owned();
            Some(Share {
                name: name(&folder)?,
                path: e.path(),
            })
        })
        .collect();
    shares.sort_by(|a, b| a.name.cmp(&b.name));
    shares
}

/// `photos on nas` of `smb-share:server=nas,share=photos`.
fn name(folder: &str) -> Option<String> {
    let (kind, details) = folder.split_once(':')?;
    // Phones and cameras are here too, by the name of their port.
    let part = |key: &str| {
        details.split(',').find_map(|d| {
            let (k, value) = d.split_once('=')?;
            (k == key).then(|| paths::decode(value).to_string_lossy().into_owned())
        })
    };
    let host = part("server").or_else(|| part("host"));
    Some(match (host, part("share")) {
        (Some(host), Some(share)) => tr!("{share} on {host}", share = share, host = host),
        (Some(host), None) => host,
        (None, _) => kind.to_uppercase(),
    })
}

/// The address `gio` takes, from what the owner typed: `\\nas\photos` and `nas/photos` are Windows
/// shares.
pub(crate) fn address(typed: &str) -> Result<String, String> {
    let text = typed.trim().replace('\\', "/");
    let full = match text.split_once("://") {
        Some(_) => text,
        None => format!("smb://{}", text.trim_start_matches('/')),
    };
    let (scheme, rest) = full.split_once("://").unwrap_or_default();
    if !["smb", "sftp", "ssh", "ftp", "ftps", "dav", "davs", "nfs"].contains(&scheme) {
        return Err(tr!(
            "Use an address such as smb://nas/photos or sftp://server/home."
        ));
    }
    if rest.is_empty() || rest.starts_with('/') || rest.contains(char::is_whitespace) {
        return Err(tr!("Enter the server and the folder, such as nas/photos."));
    }
    if scheme == "smb" && !rest.trim_end_matches('/').contains('/') {
        return Err(tr!(
            "Add the name of the shared folder, such as nas/photos."
        ));
    }
    Ok(full)
}

/// Connects `address` and returns the folder it is at.
pub(crate) fn connect(address: &str, login: &Login) -> Result<PathBuf, String> {
    let guest = login.user.is_empty();
    let mut command = Command::new("gio");
    command.arg("mount");
    if guest {
        command.arg("--anonymous");
    }
    let answers = if guest {
        String::new()
    } else {
        answers(address, login)
    };
    let said = run(command.arg(address), &answers);
    if let Err(why) = said
        && !why.contains("already mounted")
    {
        return Err(explain(&why));
    }
    let info = run(Command::new("gio").args(["info", address]), "")?;
    info.lines()
        .find_map(|l| l.trim().strip_prefix("local path: "))
        .map(PathBuf::from)
        .ok_or_else(|| tr!("It is connected, but gvfs shows no folder for it."))
}

/// What `gio mount` asks for, in its order. Windows shares have a domain between the two, and a
/// user in the address isn't asked for.
fn answers(address: &str, login: &Login) -> String {
    let named = address
        .split_once("://")
        .and_then(|(_, rest)| rest.split('/').next())
        .is_some_and(|host| host.contains('@'));
    let user = if named {
        String::new()
    } else {
        format!("{}\n", login.user)
    };
    let domain = if address.starts_with("smb:") {
        "WORKGROUP\n"
    } else {
        ""
    };
    format!("{user}{domain}{}\n", login.password)
}

fn explain(why: &str) -> String {
    let lower = why.to_lowercase();
    if lower.contains("password") || lower.contains("permission denied") || lower.contains("auth") {
        tr!("The server refused that name and password.")
    } else if lower.contains("not supported") {
        tr!("This kind of server needs a gvfs package that isn't installed.")
    } else {
        let line = why.lines().last().unwrap_or_default();
        line.rsplit("): ").next().unwrap_or(line).to_owned()
    }
}

/// Runs `gio` with `input`, giving up after [`PATIENCE`].
fn run(command: &mut Command, input: &str) -> Result<String, String> {
    let mut child = command
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("gio can't run: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        // It closes this early when it needs no answers.
        let _ = stdin.write_all(input.as_bytes());
    }
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_string(&mut text);
            }
            text
        })
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as _));
    let err = read(child.stderr.take().map(|p| Box::new(p) as _));
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if start.elapsed() > PATIENCE {
            let _ = child.kill();
            let _ = child.wait();
            return Err(tr!("The server doesn't answer."));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    if status.success() {
        Ok(out.join().unwrap_or_default())
    } else {
        Err(err.join().unwrap_or_default().trim().to_owned())
    }
}

pub(crate) fn disconnect(path: &Path) -> Result<(), String> {
    run(Command::new("gio").args(["mount", "-u"]).arg(path), "")
        .map(drop)
        .map_err(|e| explain(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_completed() {
        assert_eq!(address(r"\\nas\photos").as_deref(), Ok("smb://nas/photos"));
        assert_eq!(address("nas/photos ").as_deref(), Ok("smb://nas/photos"));
        assert_eq!(
            address("sftp://me@host/srv").as_deref(),
            Ok("sftp://me@host/srv")
        );
        for bad in ["", "nas", "http://x/y", "--help", "smb:///x"] {
            assert!(address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn answers_follow_what_is_asked() {
        let login = Login {
            user: "me".into(),
            password: "pw".into(),
        };
        assert_eq!(answers("smb://nas/x", &login), "me\nWORKGROUP\npw\n");
        assert_eq!(answers("sftp://me@host/", &login), "pw\n");
    }

    #[test]
    fn shares_have_readable_names() {
        let named = |f| name(f).expect("a name");
        assert_eq!(
            named("smb-share:server=nas,share=my%20photos"),
            "my photos on nas"
        );
        assert_eq!(named("sftp:host=pi,user=me"), "pi");
        assert_eq!(named("mtp:host=Pixel_8"), "Pixel_8");
        assert_eq!(name("odd"), None);
    }
}
