-- The minimal TessOS session. SUPER+Return opens a terminal, SUPER+Q closes a window,
-- SUPER+Shift+E leaves the session.
hl.monitor({ output = "", mode = "preferred", position = "auto", scale = "auto" })

-- A virtio GPU offers an older OpenGL than Ghostty needs, so there it renders in software.
hl.bind("SUPER + Return", hl.dsp.exec_cmd(
    "grep -qx 0x1af4 /sys/class/drm/card*/device/vendor && export LIBGL_ALWAYS_SOFTWARE=1; exec ghostty"
))
hl.bind("SUPER + Q", hl.dsp.window.close())
hl.bind("SUPER + SHIFT + E", hl.dsp.exit())
