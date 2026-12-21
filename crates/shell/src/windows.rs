//! Taskbar and Spotlight actions for windows parked on a special workspace.

const PREFIX: &str = "special:tess-minimized-";

/// The numbered workspace to restore, from the workspace address in Hyprland's clients list.
pub fn minimized_from(workspace: &str) -> Option<i32> {
    workspace
        .strip_prefix(PREFIX)?
        .parse()
        .ok()
        .filter(|id| *id > 0)
}

/// Resolve the target again inside Hyprland so an old search result follows a window that moved.
/// A single-window taskbar button also minimizes the active window on a second click.
pub fn activate_window(address: &str, toggle: bool) -> Option<String> {
    let hex = address.strip_prefix("0x").unwrap_or(address);
    if hex.is_empty() || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!(
        r#"eval local w = hl.get_window("address:0x{hex}")
        if w and w.workspace then
            local active = {toggle} and hl.get_active_window()
            local ws = w.workspace.addressable_name
            local id = ws:sub(1, {len}) == "{PREFIX}" and tonumber(ws:sub({start}))
            if id and id > 0 then
                hl.dispatch(hl.dsp.window.move({{ window = w, workspace = id }}))
            elseif active and active.address == w.address and w.workspace.id then
                hl.dispatch(hl.dsp.window.move({{ window = w, workspace = "{PREFIX}" .. w.workspace.id, follow = false }}))
            else
                hl.dispatch(hl.dsp.focus({{ window = w }}))
            end
        end"#,
        len = PREFIX.len(),
        start = PREFIX.len() + 1,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_numbered_workspaces_restore() {
        assert_eq!(minimized_from("special:tess-minimized-12"), Some(12));
        for other in [
            "special:magic",
            "special:tess-minimized-0",
            "special:tess-minimized-2x",
        ] {
            assert_eq!(minimized_from(other), None);
        }
        let lua = activate_window("0xabc", false).expect("address");
        assert!(lua.contains("address:0xabc"));
        assert!(lua.contains(PREFIX));
        assert!(activate_window("0x", false).is_none());
        assert!(activate_window("0x5\"); os.exit()", true).is_none());
    }
}
