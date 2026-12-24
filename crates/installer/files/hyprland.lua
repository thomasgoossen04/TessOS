-- The minimal TessOS session. SUPER+Return opens a terminal, SUPER+Q closes a window,
-- SUPER+Shift+E leaves the session.
hl.monitor({ output = "", mode = "preferred", position = "auto", scale = "auto" })

-- A virtio GPU offers an older OpenGL than Ghostty needs, so there it renders in software.
hl.bind("SUPER + Return", hl.dsp.exec_cmd(
    "grep -qx 0x1af4 /sys/class/drm/card*/device/vendor && export LIBGL_ALWAYS_SOFTWARE=1; exec ghostty"
))
hl.bind("SUPER + Q", hl.dsp.window.close())
hl.bind("SUPER + SHIFT + E", hl.dsp.exit())
hl.bind("SUPER + L", hl.dsp.exec_cmd("tess-shell lock"))
hl.bind("SUPER + P", hl.dsp.exec_cmd("tess-bar power-menu"))
hl.bind("ALT + Space", hl.dsp.exec_cmd("tess-shell toggle search"))
hl.bind("SUPER + T", hl.dsp.exec_cmd("tess-shell toggle tess"))
hl.bind("SUPER + N", hl.dsp.exec_cmd("tess-notifications history"))
hl.bind("CTRL + SHIFT + Escape", hl.dsp.exec_cmd("tess-tasks"))
for key, action in pairs({
    XF86AudioRaiseVolume = "volume-up", XF86AudioLowerVolume = "volume-down",
    XF86AudioMute = "mute", XF86AudioMicMute = "mic-mute",
    XF86MonBrightnessUp = "brighter", XF86MonBrightnessDown = "dimmer",
    XF86AudioPlay = "play-pause", XF86AudioPause = "pause", XF86AudioStop = "stop",
    XF86AudioPrev = "previous", XF86AudioNext = "next",
}) do
    hl.bind(key, hl.dsp.exec_cmd("tess-notifications " .. action))
end

-- Qt apps take their colors from qt6ct, which follows the TessOS theme. Qt 5 apps load qt5ct by
-- the same name.
hl.env("QT_QPA_PLATFORMTHEME", "qt6ct")
-- Hyprland, Qt and X11 programs show the pointer GTK programs have.
hl.env("XCURSOR_THEME", "Adwaita")
hl.env("XCURSOR_SIZE", "24")

-- The owner’s layout and the first-login setup session.
for _, direction in ipairs({ "left", "right", "up", "down" }) do
    hl.bind("SUPER + " .. direction, hl.dsp.focus({ direction = direction }))
end
-- SUPER+1..9 shows a workspace, SUPER+Shift+1..9 moves the window there, SUPER+Shift+F floats it.
for i = 1, 9 do
    hl.bind("SUPER + " .. i, hl.dsp.focus({ workspace = i }))
    hl.bind("SUPER + SHIFT + " .. i, hl.dsp.window.move({ workspace = i }))
end
hl.bind("SUPER + M", function()
    local w = hl.get_active_window()
    if w and w.workspace and w.workspace.id then
        hl.dispatch(hl.dsp.window.move({ window = w, workspace = "special:tess-minimized-" .. w.workspace.id, follow = false }))
    end
end)
hl.bind("SUPER + Space", hl.dsp.window.fullscreen({ mode = "maximized", action = "toggle" }))
hl.bind("SUPER + SHIFT + Space", hl.dsp.exec_cmd("tess-shell fill-width"))
hl.bind("SUPER + SHIFT + F", hl.dsp.window.float({ action = "toggle" }))
hl.bind("SUPER + F", hl.dsp.exec_cmd("tess-files"))
hl.bind("SUPER + S", hl.dsp.exec_cmd("tess-snip"))
hl.bind("SUPER + V", hl.dsp.exec_cmd("tess-clipboard"))
hl.bind("ALT + Tab", function() tess_switching = true hl.exec_cmd("tess-switch next") end)
hl.bind("ALT + SHIFT + Tab", function() tess_switching = true hl.exec_cmd("tess-switch back") end)
-- Letting go of the key that was held goes to the window, whichever key the owner gave it.
for _, key in ipairs({ "Alt_L", "Alt_R", "Super_L", "Super_R", "Control_L", "Control_R" }) do
    hl.bind(key, function()
        if tess_switching then
            tess_switching = false
            hl.exec_cmd("tess-switch done")
        end
    end, { release = true, transparent = true, non_consuming = true, ignore_mods = true })
end
hl.bind("SUPER + mouse:272", hl.dsp.window.drag(), { mouse = true })
hl.bind("SUPER + mouse:273", hl.dsp.window.resize(), { mouse = true })
-- Setup takes the whole screen. All g1 apps share one class, so the rule goes by title.
hl.window_rule({ match = { title = "^Make TessOS yours$" }, fullscreen = true })
hl.window_rule({ match = { title = "^Choose files · Files$" }, float = true, center = true })
hl.window_rule({ match = { title = "^Open AppImage$" }, float = true, center = true })
-- What to share of the screen, which a browser asks for.
hl.window_rule({ match = { class = "^hyprland-share-picker$" }, float = true, center = true })
-- Which window is in front, from tess-shell.
pcall(dofile, "/usr/share/tessos/stacking.lua")
hl.curve("snappy", { type = "bezier", points = { {0.2, 0.9}, {0.2, 1.0} } })
hl.animation({ leaf = "global",        enabled = true, speed = 2.0, bezier = "snappy" })
hl.animation({ leaf = "windows",       enabled = true, speed = 1.6, bezier = "snappy", style = "popin 90%" })
hl.animation({ leaf = "windowsIn",     enabled = true, speed = 1.5, bezier = "snappy", style = "popin 90%" })
hl.animation({ leaf = "windowsOut",    enabled = true, speed = 1.2, bezier = "snappy", style = "popin 90%" })
hl.animation({ leaf = "fade",          enabled = true, speed = 1.4, bezier = "snappy" })
hl.animation({ leaf = "layers",        enabled = true, speed = 1.2, bezier = "snappy", style = "fade" })
hl.animation({ leaf = "layersIn",      enabled = true, speed = 1.2, bezier = "snappy", style = "fade" })
hl.animation({ leaf = "layersOut",     enabled = true, speed = 1.0, bezier = "snappy", style = "fade" })
hl.animation({ leaf = "fadeLayersIn",  enabled = true, speed = 1.0, bezier = "snappy" })
hl.animation({ leaf = "fadeLayersOut", enabled = true, speed = 1.0, bezier = "snappy" })
hl.animation({ leaf = "workspaces",    enabled = true, speed = 1.6, bezier = "snappy", style = "slide" })
hl.layer_rule({
    match = { namespace = "^tess-(search|chat|bar|taskbar|power|popup|clock|notifications|switch|clipboard)$" },
    blur = true,
    ignore_alpha = 0.2,
})
hl.on("hyprland.start", function()
    hl.exec_cmd("tess-shell idle")
    hl.exec_cmd("tess-setup --startup")
    hl.exec_cmd("tess-shell")
    hl.exec_cmd("tess-notifications")
    hl.exec_cmd("tess-clipboard serve")
    hl.exec_cmd("tess-switch serve")
    -- Asks for the password when a program needs an administrator.
    hl.exec_cmd("/usr/lib/hyprpolkitagent/hyprpolkitagent")
    -- Shows what earlyoom says when it closes a program.
    hl.exec_cmd("systembus-notify")
end)
-- What the owner's plugins add. One that fails or was removed doesn't stop the others.
local plugins = io.open(os.getenv("HOME") .. "/.config/tessos/plugins.conf", "r")
if plugins then
    for id in plugins:lines() do
        if id:match("^[%w_][%w_.@+-]*$") then
            pcall(dofile, "/usr/share/tessos/plugins/" .. id .. "/hyprland.lua")
        end
    end
    plugins:close()
end
local desktop = os.getenv("HOME") .. "/.config/tessos/desktop.lua"
local file = io.open(desktop, "r")
if file then
    file:close()
    dofile(desktop)
end
