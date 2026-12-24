//! Prepare kernel resources in the parent and install them in the forked child.

mod filter;
mod landlock;

use crate::{Cgroup, Linux, Namespace};
use std::{
    fs::{self, File},
    io,
    os::{fd::AsRawFd, raw::c_long},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

unsafe extern "C" {
    fn syscall(number: c_long, ...) -> c_long;
    fn unshare(flags: i32) -> i32;
    fn mount(
        source: *const i8,
        target: *const i8,
        kind: *const i8,
        flags: usize,
        data: *const i8,
    ) -> i32;
    fn prctl(option: i32, ...) -> i32;
    fn write(fd: i32, data: *const std::ffi::c_void, len: usize) -> isize;
}

fn check(result: i32) -> io::Result<()> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub(crate) struct Group(PathBuf);

impl Group {
    fn create(config: Cgroup) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = config.parent.canonicalize()?.join(format!(
            "g1-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path)?;
        let group = Self(path);
        if let Some(bytes) = config.memory_bytes {
            group.set("memory.max", &bytes.to_string())?;
        }
        if let Some(cpu) = config.cpu_millis {
            group.set("cpu.max", &format!("{} 100000", u64::from(cpu) * 100))?;
        }
        Ok(group)
    }

    fn set(&self, name: &str, value: &str) -> io::Result<()> {
        use io::Write;
        File::options()
            .write(true)
            .open(self.0.join(name))?
            .write_all(value.as_bytes())
    }

    pub(crate) fn kill(&self) -> io::Result<()> {
        self.set("cgroup.kill", "1")
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

pub(super) struct Policy {
    membership: Option<File>,
    flags: i32,
    rules: Option<File>,
    filter: Option<filter::Filter>,
}

const MOUNT: i32 = 0x20000;

pub(super) fn prepare(config: Linux) -> io::Result<(Option<Group>, Policy)> {
    let group = config.cgroup.map(Group::create).transpose()?;
    let membership = group
        .as_ref()
        .map(|g| File::options().write(true).open(g.0.join("cgroup.procs")))
        .transpose()?;
    let mut flags = 0;
    for namespace in config.namespaces {
        flags |= match namespace {
            Namespace::Network => 0x40000000,
            Namespace::Mount => MOUNT,
            Namespace::Ipc => 0x08000000,
            Namespace::Hostname => 0x04000000,
            Namespace::Cgroup => 0x02000000,
        };
    }
    let rules = config.filesystem.map(landlock::prepare).transpose()?;
    let filter = config
        .allowed_syscalls
        .map(filter::Filter::new)
        .transpose()?;
    Ok((
        group,
        Policy {
            membership,
            flags,
            rules,
            filter,
        },
    ))
}

impl Policy {
    pub(super) fn enter(&self) -> io::Result<()> {
        // SAFETY: The descriptor and byte are live. Mount receives a static path and no data.
        unsafe {
            if let Some(file) = &self.membership
                && write(file.as_raw_fd(), b"0".as_ptr().cast(), 1) != 1
            {
                return Err(io::Error::last_os_error());
            }
            if self.flags != 0 {
                check(unshare(self.flags))?;
            }
            if self.flags & MOUNT != 0 {
                let null = std::ptr::null();
                const PRIVATE_RECURSIVE: usize = (1 << 18) | (1 << 14);
                check(mount(
                    null,
                    c"/".as_ptr().cast(),
                    null,
                    PRIVATE_RECURSIVE,
                    null,
                ))?;
            }
        }
        Ok(())
    }

    pub(super) fn restrict(&self) -> io::Result<()> {
        if self.rules.is_some() || self.filter.is_some() {
            const NO_NEW_PRIVS: i32 = 38;
            // SAFETY: PR_SET_NO_NEW_PRIVS takes a one and three zero words.
            check(unsafe { prctl(NO_NEW_PRIVS, 1usize, 0usize, 0usize, 0usize) })?;
        }
        if let Some(file) = &self.rules {
            landlock::apply(file)?;
        }
        if let Some(filter) = &self.filter {
            filter.apply()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{Access, Error, Linux, Options, capture};
    use std::process::Command;

    fn options(linux: Linux) -> Options {
        Options {
            linux: Some(linux),
            ..Default::default()
        }
    }

    #[test]
    fn empty_syscall_list_prevents_launch() {
        let result = capture(
            Command::new("/bin/true"),
            options(Linux {
                allowed_syscalls: Some(vec![]),
                ..Default::default()
            }),
        );
        assert!(
            matches!(result,Err(Error::Io{source}) if source.kind()==std::io::ErrorKind::InvalidInput)
        );
    }

    #[test]
    fn landlock_denies_writes_outside_grants() {
        let path = std::env::temp_dir().join(format!("g1-proc-test-{}", std::process::id()));
        std::fs::create_dir(&path).expect("private test directory");
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg("echo denied > \"$1\"")
            .arg("sh")
            .arg(path.join("output"));
        let result = capture(
            command,
            options(Linux {
                filesystem: Some(vec![Access::ReadExecute("/".into())]),
                ..Default::default()
            }),
        );
        let created = std::fs::remove_file(path.join("output")).is_ok();
        std::fs::remove_dir(path).expect("cleanup");
        if matches!(&result,Err(Error::Io{source}) if matches!(source.raw_os_error(),Some(38|42|22|95|1)))
            && std::env::var_os("G1_REQUIRE_FILTERS").is_none()
        {
            return;
        }
        let output = result.expect("run under Landlock");

        assert!(!output.status.success() && !created);
    }

    #[test]
    fn seccomp_denies_socket_creation() {
        let socket = if cfg!(target_arch = "x86_64") {
            41
        } else {
            198
        };
        let mut command = Command::new(std::env::current_exe().expect("binary"));
        command
            .args(["--exact", "sys::linux::tests::socket_probe"])
            .env("G1_PROC_SOCKET_PROBE", "1");
        let result = capture(
            command,
            options(Linux {
                allowed_syscalls: Some((0..512).filter(|n| *n != socket).collect()),
                ..Default::default()
            }),
        );
        if matches!(&result,Err(Error::Io{source}) if matches!(source.raw_os_error(),Some(38|22|1)))
            && std::env::var_os("G1_REQUIRE_FILTERS").is_none()
        {
            return;
        }
        let output = result.expect("filtered probe");
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
    }

    #[test]
    fn socket_probe() {
        if std::env::var_os("G1_PROC_SOCKET_PROBE").is_some() {
            assert_eq!(
                std::net::UdpSocket::bind("127.0.0.1:0")
                    .expect_err("denied")
                    .raw_os_error(),
                Some(1)
            );
        }
    }

    #[test]
    fn network_namespace_changes_identity_or_fails_closed() {
        let mut command = Command::new("readlink");
        command.arg("/proc/self/ns/net");
        let parent = std::fs::read_link("/proc/self/ns/net").expect("parent namespace");
        match capture(
            command,
            options(Linux {
                namespaces: vec![crate::Namespace::Network],
                ..Default::default()
            }),
        ) {
            Ok(output) => {
                assert!(output.status.success());
                assert_ne!(
                    String::from_utf8_lossy(&output.stdout).trim(),
                    parent.to_string_lossy()
                );
            }
            Err(Error::Io { source })
                if matches!(source.raw_os_error(), Some(1 | 22 | 38))
                    && std::env::var_os("G1_REQUIRE_NAMESPACE").is_none() => {}
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn user_switch_changes_identity_or_fails_closed() {
        let mut command = Command::new("id");
        command.arg("-u");
        let options = Options {
            user: Some(crate::User {
                uid: 65534,
                gid: 65534,
            }),
            ..Default::default()
        };
        match capture(command, options) {
            Ok(output) => assert_eq!(output.stdout, b"65534\n"),
            Err(Error::Io { source })
                if matches!(source.raw_os_error(), Some(1 | 22))
                    && std::env::var_os("G1_REQUIRE_USER").is_none() => {}
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn missing_cgroup_parent_prevents_launch() {
        let group = crate::Cgroup {
            parent: "/dev/null".into(),
            memory_bytes: Some(1024),
            cpu_millis: Some(500),
        };
        let result = capture(
            Command::new("/bin/true"),
            options(Linux {
                cgroup: Some(group),
                ..Default::default()
            }),
        );
        assert!(matches!(result, Err(Error::Io { .. })));
    }

    #[test]
    #[ignore = "requires G1_CGROUP_PARENT pointing to a delegated cgroup v2 directory"]
    fn delegated_group_limits_and_cleanup() {
        let parent =
            std::path::PathBuf::from(std::env::var_os("G1_CGROUP_PARENT").expect("delegation"));
        let group = crate::Cgroup {
            parent: parent.clone(),
            memory_bytes: Some(67108864),
            cpu_millis: Some(500),
        };
        let mut command = Command::new("cat");
        command.stdin(std::process::Stdio::piped());
        let child = crate::spawn(
            command,
            options(Linux {
                cgroup: Some(group),
                ..Default::default()
            }),
        )
        .expect("launch");
        let membership =
            std::fs::read_to_string(format!("/proc/{}/cgroup", child.id())).expect("membership");
        let dir = parent.join(membership.trim().rsplit('/').next().expect("group"));
        assert_eq!(
            std::fs::read_to_string(dir.join("memory.max"))
                .expect("memory")
                .trim(),
            "67108864"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("cpu.max"))
                .expect("cpu")
                .trim(),
            "50000 100000"
        );
        drop(child);
        assert!(!dir.exists());
    }
}
