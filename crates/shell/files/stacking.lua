-- Which window is in front. Hovering a window focuses it and leaves the order alone; a click in
-- it, or focus from anything but the mouse passing over, brings it to the front. Hyprland itself
-- does so for some clicks only, and keeps windows above a maximized one.

-- A program that asks for focus after a click or a key press, such as a browser that opens a
-- link, gets it. From Wayland programs, Hyprland ignores requests that no input led to.
hl.config({ misc = { focus_on_activate = true } })

-- What else the desktop does with its windows and keys.
pcall(dofile, "/usr/share/tessos/session.lua")

local HOVER = 1

local function each_beside(w, visit)
    local all = hl.get_windows()
    -- From the front to the back.
    for i = #all, 1, -1 do
        local other = all[i]
        if other.address ~= w.address and other.floating and other.workspace and w.workspace
            and other.workspace.addressable_name == w.workspace.addressable_name then
            if visit(other) then return true end
        end
    end
    return false
end

local function contains(w, x, y)
    local at, size = w.at, w.size
    return x >= at.x and x < at.x + size.x and y >= at.y and y < at.y + size.y
end

local function order(address)
    for i, w in ipairs(hl.get_windows()) do
        if w.address == address then return i end
    end
    return 0
end

local function is_above(other, w)
    if other.pinned ~= w.pinned then return other.pinned end
    if w.fullscreen ~= 0 then return other.allowed_over_fullscreen end
    -- Also for a maximized `other`: Hyprland draws `w` over it, but gives it the clicks.
    return order(other.address) > order(w.address)
end

-- Whether another window covers a part of `w`, or the point when there is one.
function tess_covered(w, point)
    return each_beside(w, function(other)
        if not other.visible or not is_above(other, w) then return false end
        if point then return contains(other, point.x, point.y) end
        local a, b, c, d = other.at, other.size, w.at, w.size
        return a.x < c.x + d.x and c.x < a.x + b.x and a.y < c.y + d.y and c.y < a.y + b.y
    end)
end

function tess_raise(w)
    -- Changing the order makes Hyprland focus the window under the mouse, so it is left alone when
    -- there is nothing to change: a new window keeps its focus wherever the mouse is.
    if not w or not w.floating or not tess_covered(w) then return end
    hl.dispatch(hl.dsp.window.alter_zorder({ mode = "top", window = w }))
    if w.fullscreen == 0 then return end
    -- Hyprland keeps windows above a maximized one whatever the order. Those of the same program
    -- stay, as they may be its dialogs.
    each_beside(w, function(other)
        if not other.pinned and other.pid ~= w.pid and other.allowed_over_fullscreen then
            hl.dispatch(hl.dsp.window.alter_zorder({ mode = "bottom", window = other }))
        end
    end)
end

hl.on("window.active", function(w, reason)
    if not w or reason == HOVER then return end
    -- Once the mouse is on the window, where Hyprland puts it after this event.
    hl.timer(function()
        local now = hl.get_active_window()
        if now and now.address == w.address then tess_raise(now) end
    end, { timeout = 1, type = "oneshot" })
end)

for _, button in ipairs({ "mouse:272", "mouse:273", "mouse:274" }) do
    hl.bind(button, function()
        local w, at = hl.get_active_window(), hl.get_cursor_pos()
        -- A popup may reach over other windows, so only a press inside the focused one counts.
        if w and at and w.floating and contains(w, at.x, at.y) and not tess_covered(w, at) then
            tess_raise(w)
        end
    end, { non_consuming = true, transparent = true, ignore_mods = true })
end
