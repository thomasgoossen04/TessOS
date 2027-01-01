//! `tess-shell suspend` when it can't: it says why in a notification. There is no session bus and
//! only stand-ins are on the `PATH`, so nothing of this computer locks or suspends.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

#[test]
fn a_failed_suspend_is_said_in_a_notification() {
    let dir = std::env::temp_dir().join(format!("tess-shell-suspend-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("folder");
    let said = dir.join("notified");
    let reached = dir.join("reached");
    for (name, log) in [
        ("notify-send", &said),
        ("loginctl", &reached),
        ("systemctl", &reached),
    ] {
        let script = format!("#!/bin/sh\necho \"$@\" >> '{}'\n", log.display());
        fs::write(dir.join(name), script).expect("script");
        fs::set_permissions(dir.join(name), fs::Permissions::from_mode(0o755)).expect("mode");
    }
    let out = Command::new(env!("CARGO_BIN_EXE_tess-shell"))
        .arg("suspend")
        .env_clear()
        .env("PATH", &dir)
        .env("HOME", &dir)
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
        .output()
        .expect("tess-shell");
    assert!(!out.status.success());
    let said = fs::read_to_string(said).expect("notification");
    assert!(said.contains("-- Suspend didn't work "), "{said}");
    assert!(!reached.exists(), "nothing may be locked or suspended");
    fs::remove_dir_all(dir).expect("remove");
}
