//! XDG and FHS directories, and the systemd notification socket.

use std::ffi::OsStr;
use std::io;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::{SocketAddr, UnixDatagram};
use std::path::PathBuf;

pub(crate) use super::unix::{Stamp, listen, stamp, stderr_is_journal};
use crate::Paths;
use crate::paths::{Env, absolute};

pub(crate) fn user_paths(name: &str, env: Env) -> Option<Paths> {
    let home = super::unix::home(env);
    let base = |key: &str, fallback: &str| {
        let chosen = absolute(env, key).or_else(|| Some(home.as_ref()?.join(fallback)));
        chosen.map(|dir| dir.join(name))
    };
    let state = base("XDG_STATE_HOME", ".local/state")?;
    let runtime = absolute(env, "XDG_RUNTIME_DIR").map(|dir| dir.join(name));
    Some(Paths {
        config: base("XDG_CONFIG_HOME", ".config")?,
        data: base("XDG_DATA_HOME", ".local/share")?,
        cache: base("XDG_CACHE_HOME", ".cache")?,
        runtime: runtime.unwrap_or_else(|| state.join("run")),
        state,
    })
}

pub(crate) fn system_paths(name: &str, env: Env) -> Paths {
    let dir = |key: &str, parent: &str| {
        let given = env(key).and_then(|list| {
            let first = list.as_bytes().split(|&b| b == b':').next()?;
            Some(PathBuf::from(OsStr::from_bytes(first))).filter(|path| path.is_absolute())
        });
        given.unwrap_or_else(|| PathBuf::from(parent).join(name))
    };
    let state = dir("STATE_DIRECTORY", "/var/lib");
    Paths {
        config: dir("CONFIGURATION_DIRECTORY", "/etc"),
        data: state.clone(),
        state,
        cache: dir("CACHE_DIRECTORY", "/var/cache"),
        runtime: dir("RUNTIME_DIRECTORY", "/run"),
    }
}

/// `socket` is a path, or `@` and a name in the abstract namespace.
pub(crate) fn notify(socket: &OsStr, message: &[u8]) -> io::Result<()> {
    let address = match socket.as_bytes().strip_prefix(b"@") {
        Some(name) => SocketAddr::from_abstract_name(name)?,
        None => SocketAddr::from_pathname(socket)?,
    };
    UnixDatagram::unbound()?.send_to_addr(message, &address)?;
    Ok(())
}

#[repr(C)]
struct Timespec {
    seconds: std::ffi::c_long,
    nanos: std::ffi::c_long,
}

unsafe extern "C" {
    fn clock_gettime(clock: i32, time: *mut Timespec) -> i32;
}

/// `CLOCK_MONOTONIC`, which systemd compares a reload notice against.
pub(crate) fn monotonic_micros() -> u64 {
    let mut time = Timespec {
        seconds: 0,
        nanos: 0,
    };
    // SAFETY: `time` is a valid `timespec` to write to. The monotonic clock, 1, always exists.
    unsafe { clock_gettime(1, &mut time) };
    time.seconds as u64 * 1_000_000 + time.nanos as u64 / 1000
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn env<'a>(vars: &'a [(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        |key| {
            let found = vars.iter().find(|(k, _)| *k == key);
            found.map(|(_, value)| value.into())
        }
    }

    #[test]
    fn user_paths_follow_xdg_and_ignore_relative_values() {
        let vars = [
            ("HOME", "/h"),
            ("XDG_CONFIG_HOME", "/c"),
            ("XDG_CACHE_HOME", "relative"),
        ];
        let paths = user_paths("app", &env(&vars)).expect("has a home");
        assert_eq!(paths.config, PathBuf::from("/c/app"));
        assert_eq!(paths.data, PathBuf::from("/h/.local/share/app"));
        assert_eq!(paths.cache, PathBuf::from("/h/.cache/app"));
        assert_eq!(paths.runtime, PathBuf::from("/h/.local/state/app/run"));
        assert!(user_paths("app", &env(&[])).is_none());
    }

    #[test]
    fn system_paths_take_what_systemd_hands_the_unit() {
        let paths = system_paths("app", &env(&[("STATE_DIRECTORY", "/s/one:/s/two")]));
        assert_eq!(paths.state, PathBuf::from("/s/one"));
        assert_eq!(paths.config, PathBuf::from("/etc/app"));
        assert_eq!(paths.runtime, PathBuf::from("/run/app"));
    }

    #[test]
    fn a_notice_reaches_an_abstract_and_a_path_socket() {
        let name = format!("g1-app-test-{}", std::process::id());
        let path = std::env::temp_dir().join(&name);
        let address = SocketAddr::from_abstract_name(&name).expect("name");
        let sockets = [
            (
                UnixDatagram::bind_addr(&address).expect("bind"),
                OsString::from(format!("@{name}")),
            ),
            (
                UnixDatagram::bind(&path).expect("bind"),
                path.clone().into(),
            ),
        ];
        for (server, target) in sockets {
            notify(&target, b"READY=1").expect("sends");
            let mut buffer = [0; 32];
            let length = server.recv(&mut buffer).expect("receives");
            assert_eq!(&buffer[..length], b"READY=1");
        }
        std::fs::remove_file(path).expect("removes the socket");
    }
}
