-- The live system's graphical session: the setup wizard over the whole screen.
-- SUPER+Return opens a terminal, SUPER+SHIFT+R starts the wizard again, SUPER+SHIFT+E leaves for the text console.
hl.monitor({ output = "", mode = "preferred", position = "auto", scale = "auto" })
hl.config({
    general = { border_size = 0, gaps_in = 0, gaps_out = 0 },
    misc = { disable_hyprland_logo = true, disable_splash_rendering = true },
    ecosystem = { no_update_news = true, no_donation_nag = true },
})

-- The terminal floats, so that the wizard behind it keeps the screen.
hl.window_rule({
    match = { class = "com.mitchellh.ghostty" },
    float = true,
    size = "800 500",
    center = true,
})
-- A virtio GPU offers an older OpenGL than Ghostty needs, so there it renders in software.
hl.bind("SUPER + Return", hl.dsp.exec_cmd(
    "grep -qx 0x1af4 /sys/class/drm/card*/device/vendor && export LIBGL_ALWAYS_SOFTWARE=1; exec ghostty"
))
hl.bind("SUPER + SHIFT + R", hl.dsp.exec_cmd("tess-installer --gui"))
hl.bind("SUPER + SHIFT + E", hl.dsp.exit())
-- A wizard that fails ends the session, so that the console shows why.
hl.on("hyprland.start", function()
    hl.exec_cmd("tess-installer --gui >/tmp/tess-setup.log 2>&1 || hyprctl dispatch 'hl.dsp.exit()'")
end)
