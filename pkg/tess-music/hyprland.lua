hl.layer_rule({ match = { namespace = "^tess-music$" }, blur = true, ignore_alpha = 0.2 })
hl.on("hyprland.start", function()
    hl.exec_cmd("tess-music watch")
end)
