-- The session greetd shows the login screen in. It ends when the greeter does, and greetd then
-- starts the owner's session.
hl.monitor({ output = "", mode = "preferred", position = "auto", scale = "auto" })
hl.config({
    general = { border_size = 0, gaps_in = 0, gaps_out = 0 },
    misc = { disable_hyprland_logo = true, disable_splash_rendering = true },
    ecosystem = { no_update_news = true, no_donation_nag = true },
})
hl.on("hyprland.start", function()
    hl.exec_cmd("tess-greeter >/tmp/tess-greeter.log 2>&1; hyprctl dispatch 'hl.dsp.exit()'")
end)
