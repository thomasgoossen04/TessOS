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
hl.bind("SUPER + Return", hl.dsp.exec_cmd("tess-terminal"))
-- Windows move by their title bar and resize at their edges, or with SUPER and the mouse.
hl.config({ general = { resize_on_border = true, extend_border_grab_area = 12 } })
hl.bind("SUPER + mouse:272", hl.dsp.window.drag(), { mouse = true })
hl.bind("SUPER + mouse:273", hl.dsp.window.resize(), { mouse = true })
hl.bind("SUPER + SHIFT + R", hl.dsp.exec_cmd("tess-installer --gui"))
hl.bind("SUPER + SHIFT + E", hl.dsp.exit())
-- A wizard that fails ends the session, so that the console shows why.
hl.on("hyprland.start", function()
    hl.exec_cmd("tess-installer --gui >/tmp/tess-setup.log 2>&1 || hyprctl dispatch 'hl.dsp.exit()'")
end)
