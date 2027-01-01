//! `session.lua` under a stand-in for Hyprland's `hl`.

use std::fs;
use std::process::Command;

/// Takes every call, and prints what is bound and unbound on the log out keys.
const STAND_IN: &str = r#"
local function any()
    return setmetatable({}, {
        __index = function(t, k) local v = any() rawset(t, k, v) return v end,
        __call = function() return any() end,
    })
end
hl = any()
local keys_of_log_out = "SUPER + SHIFT + E"
hl.dsp.exec_cmd = function(command) return command end
hl.bind = function(keys, action) if keys == keys_of_log_out then print("bind " .. tostring(action)) end end
hl.unbind = function(keys) if keys == keys_of_log_out then print("unbind") end end
"#;

#[test]
#[ignore = "requires lua"]
fn only_an_older_log_out_shortcut_is_bound_anew() {
    let home = std::env::temp_dir().join(format!("tess-session-lua-{}", std::process::id()));
    fs::create_dir_all(home.join(".config/hypr")).expect("folder");
    let stand_in = home.join("stand-in.lua");
    fs::write(&stand_in, STAND_IN).expect("stand-in");
    let run = |config: &str| {
        fs::write(home.join(".config/hypr/hyprland.lua"), config).expect("config");
        let out = Command::new("/usr/bin/lua")
            .arg("-e")
            .arg(format!("dofile('{}')", stand_in.display()))
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/files/session.lua"))
            .env_clear()
            .env("HOME", &home)
            .env("XDG_RUNTIME_DIR", &home)
            .output()
            .expect("lua");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let old = "hl.bind(\"SUPER + SHIFT + E\", hl.dsp.exit())\n";
    assert_eq!(run(old), "unbind\nbind tess-bar power logout\n");
    let installer = include_str!("../../installer/files/hyprland.lua");
    assert_eq!(run(installer), "");
    let own = "hl.bind(\"SUPER + SHIFT + E\", hl.dsp.exec_cmd(\"mine\"))\n";
    assert_eq!(run(own), "");
    assert_eq!(run(&format!("-- {old}")), "");
    fs::remove_dir_all(home).expect("remove");
}
