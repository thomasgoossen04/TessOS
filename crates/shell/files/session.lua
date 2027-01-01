-- Keys, pointer and touchpad, the sizes floating windows had, and keeping them on screen.
-- Loaded by stacking.lua, before the owner's desktop.lua, which wins.

hl.config({
    -- Floating windows resize by their edges too.
    general = { resize_on_border = true },
    misc = { disable_hyprland_logo = true, disable_splash_rendering = true },
    ecosystem = { no_update_news = true, no_donation_nag = true },
    -- X11 programs draw in the monitor's own pixels instead of being stretched to its scale, and
    -- tess-shell tells them the scale.
    xwayland = { force_zero_scaling = true },
})
-- Windows and bars show the wallpaper blurred once, not everything behind them blurred each time it
-- changes. "High quality" in Settings undoes the next two lines in desktop.lua.
hl.config({ decoration = { blur = { xray = true } } })
hl.layer_rule({ match = { namespace = "^tess-(bar|taskbar)$" }, xray = true })
-- The password window, blurred as the other panels are in hyprland.lua.
hl.layer_rule({ match = { namespace = "^tess-auth$" }, blur = true, ignore_alpha = 0.2 })

-- Qt 5 scales itself only when asked, and then rounds. Both are Qt 6's defaults.
hl.env("QT_AUTO_SCREEN_SCALE_FACTOR", "1")
hl.env("QT_SCALE_FACTOR_ROUNDING_POLICY", "PassThrough")

-- GTK 4 leaves dead keys, such as ~ on US international, to an input method that isn't there.
if not os.getenv("GTK_IM_MODULE") then hl.env("GTK_IM_MODULE", "simple", true) end

local function exists(path)
    local found = io.open(path, "r")
    if found then found:close() end
    return found ~= nil
end

local gtk = (os.getenv("XDG_CONFIG_HOME") or (os.getenv("HOME") .. "/.config")) .. "/gtk-4.0"
if not exists(gtk .. "/Compose") and not exists(os.getenv("HOME") .. "/.XCompose") then
    os.execute("mkdir -p '" .. gtk:gsub("'", "'\\''") .. "'")
    local out = io.open(gtk .. "/Compose", "w")
    if out then
        out:write('include "/usr/share/tessos/gtk-compose"\n')
        out:close()
    end
end

-- The password window. Programs find its sudo before the real one, which it runs, and ssh and git
-- ask through it if the owner wants that. Programs opened from then on know.
if exists("/usr/bin/tess-auth") then
    hl.on("hyprland.start", function() hl.exec_cmd("tess-auth serve") end)
    local folder = "/usr/lib/tessos/auth"
    local programs = os.getenv("PATH") or "/usr/local/bin:/usr/bin"
    if programs:sub(1, #folder + 1) ~= folder .. ":" then
        hl.env("PATH", folder .. ":" .. programs)
    end
    local askpass, ssh = "/usr/lib/tessos/tess-askpass", false
    local conf = io.open(os.getenv("HOME") .. "/.config/tessos/auth.conf", "r")
    if conf then
        for line in conf:lines() do ssh = ssh or line == "ssh = yes" end
        conf:close()
    end
    -- An askpass program that the owner has set up stays.
    local other = os.getenv("SSH_ASKPASS") or ""
    if other == askpass or (other == "" and ssh) then
        hl.env("SSH_ASKPASS", ssh and askpass or "")
        hl.env("SSH_ASKPASS_REQUIRE", ssh and "prefer" or "")
    end
end

-- The keys of laptops and media keyboards. They work on the lock screen too, and volume and
-- brightness go on while held. An older hyprland.lua binds them itself, so they are unbound first.
for _, media in ipairs({
    { "XF86AudioRaiseVolume", "volume-up", true }, { "XF86AudioLowerVolume", "volume-down", true },
    { "XF86MonBrightnessUp", "brighter", true }, { "XF86MonBrightnessDown", "dimmer", true },
    { "XF86AudioMute", "mute" }, { "XF86AudioMicMute", "mic-mute" },
    { "XF86AudioPlay", "play-pause" }, { "XF86AudioPause", "pause" }, { "XF86AudioStop", "stop" },
    { "XF86AudioPrev", "previous" }, { "XF86AudioNext", "next" },
}) do
    local key, action, held = media[1], media[2], media[3]
    hl.unbind(key)
    hl.bind(key, hl.dsp.exec_cmd("tess-notifications " .. action), { locked = true, repeating = held })
end

-- The screen saver of an OLED monitor also covers the lock screen there. Input goes to the lock screen.
hl.layer_rule({ match = { namespace = "^tess-saver$" }, above_lock = true })

-- Logging out asks first. An older hyprland.lua logs out at once: it is bound anew, if the config in use
-- still has that line, so that a shortcut of the owner's own on these keys stays.
local config = (os.getenv("XDG_CONFIG_HOME") or ((os.getenv("HOME") or "") .. "/.config")) .. "/hypr/hyprland.lua"
if not exists(config) then config = "/etc/xdg/hypr/hyprland.lua" end
local used = io.open(config, "r")
if used then
    local text = "\n" .. used:read("a")
    used:close()
    if text:find('\n[ \t]*hl%.bind%("SUPER %+ SHIFT %+ E", hl%.dsp%.exit%(%)%)') then
        hl.unbind("SUPER + SHIFT + E")
        hl.bind("SUPER + SHIFT + E", hl.dsp.exec_cmd("tess-bar power logout"))
    end
end

hl.bind("Print", hl.dsp.exec_cmd("tess-snip"))
hl.bind("ALT + F4", hl.dsp.window.close())
for _, direction in ipairs({ "left", "right", "up", "down" }) do
    hl.bind("SUPER + SHIFT + " .. direction, hl.dsp.window.move({ direction = direction }))
end
-- Super and the wheel, or three fingers on a touchpad, go to the next workspace.
hl.bind("SUPER + mouse_down", hl.dsp.focus({ workspace = "e+1" }))
hl.bind("SUPER + mouse_up", hl.dsp.focus({ workspace = "e-1" }))
hl.gesture({ fingers = 3, direction = "horizontal", action = "workspace" })

-- A tap only: Hyprland drops the release once Super took part in another shortcut or a drag.
for _, key in ipairs({ "Super_L", "Super_R" }) do
    hl.bind("SUPER + " .. key, hl.dsp.exec_cmd("tess-bar start-menu"), { release = true })
end

-- Letting go of Alt goes to the window that the switcher (Alt+Tab) marks, or of Super or Ctrl when the
-- owner's shortcut has those. Hyprland runs no shortcut for that while Tab is still down.
local HELD = { [37] = true, [105] = true, [64] = true, [108] = true, [133] = true, [134] = true }
hl.on("input.keyboard.key", function(code, _, pressed)
    if tess_switching and pressed == 0 and HELD[code] then
        tess_switching = false
        hl.exec_cmd("tess-switch done")
    end
end)

-- Programs that draw a bar with window buttons of their own, by class. Their windows get no title
-- bar, or they would have every button twice. In desktop.lua, a rule with this tag adds a program
-- and one with "-tess-own-bar" takes it off.
local OWN_BARS = { "steam", "discord", "discord-canary", "discord-ptb" }
for _, class in ipairs(OWN_BARS) do
    hl.window_rule({ match = { class = "^" .. class .. "$" }, tag = "+tess-own-bar" })
end

-- Room left at the edges, and above for a title bar.
local EDGE, TOP = 8, 36
-- A browser that was never sized opens at this part of the screen.
local BROWSERS = { "firefox", "librewolf", "zen", "chromium", "chrome", "brave", "vivaldi" }
local BROWSER_WIDTH, BROWSER_HEIGHT, SMALL = 0.7, 0.85, 0.6

local state = os.getenv("XDG_STATE_HOME") or (os.getenv("HOME") .. "/.local/state")
local path = state .. "/tess-window-sizes"

-- One line for each program: its width, its height and its name.
local sizes = {}
local file = io.open(path, "r")
if file then
    for line in file:lines() do
        local width, height, key = line:match("^(%d+) (%d+) (.+)$")
        if key then sizes[key] = { tonumber(width), tonumber(height) } end
    end
    file:close()
end

local function save()
    local out = io.open(path, "w")
    if not out then
        os.execute("mkdir -p '" .. state:gsub("'", "'\\''") .. "'")
        out = io.open(path, "w")
    end
    if not out then return end
    for key, size in pairs(sizes) do
        out:write(string.format("%d %d %s\n", size[1], size[2], key))
    end
    out:close()
end

local function key_of(w)
    local class = w.initial_class
    if not class or class == "" then return nil end
    -- TessOS apps go by title, which tells the file picker from the file browser.
    if class == "g1" or class:find("^tess%-") then class = "g1 " .. (w.initial_title or "") end
    return (class:gsub("%c", " "))
end

-- Whether no other window of the program is open, which tells its dialogs from its main window.
local function alone(w, key)
    for _, other in ipairs(hl.get_windows()) do
        if other.address ~= w.address and key_of(other) == key then return false end
    end
    return true
end

local function work_area(monitor)
    local width, height = monitor.width / monitor.scale, monitor.height / monitor.scale
    if monitor.transform % 2 == 1 then width, height = height, width end
    local taken = monitor.reserved
    return monitor.x + taken.left + EDGE, monitor.y + taken.top + TOP,
        width - taken.left - taken.right - 2 * EDGE, height - taken.top - taken.bottom - TOP - EDGE
end

local function place(w, x, y, width, height)
    width, height = math.floor(width), math.floor(height)
    if width ~= w.size.x or height ~= w.size.y then
        hl.dispatch(hl.dsp.window.resize({ x = width, y = height, window = w }))
    end
    hl.dispatch(hl.dsp.window.move({ x = math.floor(x), y = math.floor(y), window = w }))
end

-- Brings a floating window back inside its monitor, shrinking one that is larger than it.
function tess_fit(w)
    if not w or not w.floating or w.fullscreen ~= 0 or not w.monitor then return end
    local x, y, width, height = work_area(w.monitor)
    local at, size = w.at, w.size
    local wide, high = math.min(size.x, width), math.min(size.y, height)
    local left = math.max(x, math.min(at.x, x + width - wide))
    local top = math.max(y, math.min(at.y, y + height - high))
    if wide ~= size.x or high ~= size.y or left ~= at.x or top ~= at.y then
        place(w, left, top, wide, high)
    end
end

hl.on("window.open", function(w)
    if not w or not w.floating or w.fullscreen ~= 0 or not w.monitor then return end
    local key = key_of(w)
    if not key or not alone(w, key) then return end
    local x, y, width, height = work_area(w.monitor)
    local size = sizes[key]
    if not size and w.size.x < width * SMALL then
        for _, name in ipairs(BROWSERS) do
            if key:lower():find(name, 1, true) then
                size = { width * BROWSER_WIDTH, height * BROWSER_HEIGHT }
                break
            end
        end
    end
    if not size then return end
    local wide, high = math.min(size[1], width), math.min(size[2], height)
    place(w, x + (width - wide) / 2, y + (height - high) / 2, wide, high)
end)

hl.on("window.close", function(w)
    if not w or not w.floating or w.fullscreen ~= 0 then return end
    local key = key_of(w)
    if not key or not alone(w, key) then return end
    local width, height = math.floor(w.size.x), math.floor(w.size.y)
    if width < 1 or height < 1 then return end
    sizes[key] = { width, height }
    save()
end)
