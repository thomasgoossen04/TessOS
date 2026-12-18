-- The minimal TessOS session. SUPER+Return opens a terminal, SUPER+Q closes a window,
-- SUPER+Shift+E leaves the session.
hl.monitor({ output = "", mode = "preferred", position = "auto", scale = "auto" })

hl.bind("SUPER + Return", hl.dsp.exec_cmd("foot"))
hl.bind("SUPER + Q", hl.dsp.window.close())
hl.bind("SUPER + SHIFT + E", hl.dsp.exit())
