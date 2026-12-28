-- The `hl` table of Hyprland's Lua configs, on `host(name, argument)`, which returns whether it
-- worked and then a value or what went wrong.
local host = host
_G.host = nil

local function call(name, argument)
    local ok, result = host(name, argument)
    if not ok then error(result, 3) end
    return result
end

local functions, last, listeners = {}, 0, {}

local function keep(f)
    last = last + 1
    functions[last] = f
    return last
end

-- A window. It keeps its address; everything else is asked for when it is read.
local Window = {
    __index = function(w, key)
        local all = call("window", rawget(w, "address"))
        return all and all[key]
    end,
    __eq = function(a, b) return rawget(a, "address") == rawget(b, "address") end,
    __tostring = function(w) return "window " .. rawget(w, "address") end,
}

local function window(address)
    return address and setmetatable({ address = address }, Window)
end

-- `hl.dsp.window.close({ .. })` is a table that says what to do, and any name is taken here: the
-- compositor knows which ones exist.
local function dispatcher(name)
    return setmetatable({}, {
        __index = function(_, key) return dispatcher(name == "" and key or name .. "." .. key) end,
        __call = function(_, argument, second) return { dsp = name, argument = argument, second = second } end,
    })
end

local function no_effect(name)
    return function() call("unknown", name) end
end

-- The compositor watches the files a config is made of.
for _, name in ipairs({ "dofile", "loadfile" }) do
    local real = _G[name]
    _G[name] = function(path, ...)
        if path then call("loaded", path) end
        return real(path, ...)
    end
end
local real_require = require
function require(name)
    local path = package.searchpath(name, package.path)
    if path then call("loaded", path) end
    return real_require(name)
end

hl = setmetatable({ dsp = dispatcher("") }, {
    __index = function(_, name) return no_effect("hl." .. tostring(name)) end,
})

local function forward(name)
    -- Not a tail call: an error has to name the line in the config.
    hl[name] = function(argument)
        local result = call(name, argument)
        return result
    end
end
for _, name in ipairs({
    "config", "monitor", "window_rule", "layer_rule", "get_cursor_pos", "get_workspaces", "get_monitors",
    "get_active_workspace", "get_active_monitor", "get_config", "unbind", "version",
    "get_active_special_workspace", "get_current_submap", "get_devices", "get_last_workspace", "get_layers",
    "get_loaded_plugins", "get_monitor", "get_monitor_at_cursor", "get_workspace", "is_key_down",
}) do
    forward(name)
end

function hl.curve(name, curve) call("curve", { name = name, curve = curve }) end
function hl.animation(animation) call("animation", animation) end
function hl.env(name, value, dbus) call("env", { name = name, value = tostring(value), dbus = dbus }) end
function hl.exec_cmd(command, rules) call("exec_cmd", { command = command, rules = rules }) end
function hl.exec_scheduled_prop_refresh_immediately() call("refresh") end
function hl.clear_crashed_lockscreen() call("clear_crashed_lockscreen") end
function hl.exec_once(command) call("exec_once", command) end
function hl.device(device) call("device", device) end
-- Programs in a sandbox are kept from the screen and the keyboard by their security context.
function hl.permission() end
function hl.workspace_rule(rule) call("workspace_rule", rule) end
function hl.gesture(gesture)
    local copy = {}
    for key, value in pairs(gesture) do copy[key] = value end
    if type(copy.action) == "function" then copy.run, copy.action = keep(copy.action), nil end
    call("gesture", copy)
end
function hl.define_submap(name, reset, f)
    call("submap", name)
    local ok, problem = pcall(f or reset)
    call("submap", "")
    if not ok then error(problem, 0) end
end

hl.plugin = setmetatable({
    load = function(path) call("plugin", path) end,
}, { __index = function(_, name) return no_effect("hl.plugin." .. tostring(name)) end })

-- Notifications live here with what was asked of them, and the compositor shows them by number.
local shown = {}
local Notification = {}
Notification.__index = Notification
hl.notification = {
    create = function(options)
        last = last + 1
        local n = setmetatable({ id = last, options = {}, since = os.time() }, Notification)
        for key, value in pairs(options or {}) do n.options[key] = value end
        shown[last] = n
        n:show()
        return n
    end,
    get = function()
        local all = {}
        for _, n in pairs(shown) do if n:is_alive() then all[#all + 1] = n end end
        return all
    end,
}
function Notification:show()
    local o = self.options
    call("notify", { id = self.id, text = o.text, timeout = o.timeout, color = o.color, icon = o.icon,
        font_size = o.font_size, paused = self.paused or false })
end
function Notification:is_alive() return shown[self.id] ~= nil and call("notified", self.id) end
function Notification:dismiss() shown[self.id] = nil call("dismiss", self.id) end
function Notification:set_paused(on) self.paused = on self:show() end
function Notification:pause() self:set_paused(true) end
function Notification:resume() self:set_paused(false) end
function Notification:is_paused() return self.paused or false end
function Notification:get_elapsed() return (os.time() - self.since) * 1000 end
Notification.get_elapsed_since_creation = Notification.get_elapsed
for _, name in ipairs({ "text", "timeout", "color", "icon", "font_size" }) do
    Notification["get_" .. name] = function(self) return self.options[name] end
    Notification["set_" .. name] = function(self, value) self.options[name] = value self:show() end
end

-- A layout gives each of its windows a box inside of `ctx.area`.
local layouts = {}
hl.layout = { register = function(name, provider) layouts[name] = provider call("layout", name) end }

local Context = {}
Context.__index = Context
function Context:column(i, n)
    local a = self.area
    return { x = a.x + a.w * (i - 1) / n, y = a.y, w = a.w / n, h = a.h }
end
function Context:row(i, n)
    local a = self.area
    return { x = a.x, y = a.y + a.h * (i - 1) / n, w = a.w, h = a.h / n }
end
function Context:grid_cell(i, columns, rows)
    rows = rows or math.ceil(#self.targets / columns)
    local a, column, row = self.area, (i - 1) % columns, (i - 1) // columns
    return { x = a.x + a.w * column / columns, y = a.y + a.h * row / rows, w = a.w / columns, h = a.h / rows }
end
function Context:split(box, side, ratio)
    local w, h = box.w * ratio, box.h * ratio
    if side == "left" then return { x = box.x, y = box.y, w = w, h = box.h } end
    if side == "right" then return { x = box.x + box.w - w, y = box.y, w = w, h = box.h } end
    if side == "top" or side == "up" then return { x = box.x, y = box.y, w = box.w, h = h } end
    return { x = box.x, y = box.y + box.h - h, w = box.w, h = h }
end

local function context(area, addresses, boxes)
    local targets, given = {}, {}
    for i, address in ipairs(addresses) do
        local function place(target, box) target.box, given[i] = box, box end
        targets[i] = { index = i, window = window(address), box = boxes[i], place = place, set_box = place }
    end
    return setmetatable({ area = area, targets = targets }, Context), given
end

local function send(id, addresses, given)
    for i, address in ipairs(addresses) do
        local box = given[i]
        if box then call("layout_box", { layout = id, window = address, x = box.x, y = box.y, w = box.w, h = box.h }) end
    end
end

function _tess_layout(id, name, area, addresses, boxes)
    local ctx, given = context(area, addresses, boxes)
    if layouts[name] then layouts[name].recalculate(ctx) end
    send(id, addresses, given)
end

function _tess_layout_message(id, name, area, addresses, boxes, message)
    local ctx, given = context(area, addresses, boxes)
    local provider = layouts[name]
    local answer = provider and provider.layout_msg and provider.layout_msg(ctx, message)
    if type(answer) == "string" then error(answer, 0) end
    send(id, addresses, given)
end

function hl.bind(keys, action, options)
    local id
    if type(action) == "function" then
        id = keep(action)
    elseif type(action) ~= "table" or not action.dsp then
        error("hl.bind needs a function or something from hl.dsp", 2)
    end
    call("bind", { keys = tostring(keys), run = id, action = id == nil and action or nil, options = options })
    return { remove = function() call("unbind", tostring(keys)) end }
end

function hl.on(event, f)
    listeners[event] = listeners[event] or {}
    table.insert(listeners[event], f)
    return {
        remove = function()
            for i, other in ipairs(listeners[event]) do
                if other == f then return table.remove(listeners[event], i) end
            end
        end,
    }
end

function hl.timer(f, options)
    local id = keep(f)
    local again = options and options.type == "repeat"
    local wait, on = options and options.timeout or 0, true
    local function start() call("timer", { run = id, timeout = wait, again = again }) end
    start()
    return {
        remove = function() call("stop_timer", id) functions[id] = nil end,
        is_enabled = function() return on end,
        set_enabled = function(_, to)
            on = to
            if to then start() else call("stop_timer", id) end
        end,
        set_timeout = function(_, to)
            wait = to
            if on then start() end
        end,
    }
end

function hl.dispatch(action, ...)
    if type(action) == "function" then return action(...) end
    if type(action) ~= "table" or not action.dsp then
        error("hl.dispatch needs something from hl.dsp", 2)
    end
    local result = call("dispatch", action)
    return result
end

function hl.get_active_window() return window(call("active_window")) end
function hl.get_window(selector)
    if type(selector) == "table" then selector = "address:" .. rawget(selector, "address") end
    return window(call("find_window", selector))
end
function hl.get_last_window() return window(call("find_window", "last")) end
function hl.get_urgent_window() return window(call("find_window", "urgent")) end
function hl.get_monitor_at(x, y)
    if type(x) == "table" then x, y = x.x or x[1], x.y or x[2] end
    return call("get_monitor_at", { x = x, y = y })
end
function hl.get_workspace_windows(workspace) return hl.get_windows({ workspace = workspace }) end
function hl.get_windows(filter)
    local found = {}
    for i, address in ipairs(call("windows", filter)) do found[i] = window(address) end
    return found
end

-- What the compositor calls.
function _tess_run(id, once)
    local f = functions[id]
    if once then functions[id] = nil end
    if f then f() end
end

function _tess_emit(event, address, ...)
    local all = { table.unpack(listeners[event] or {}) }
    local problem
    for _, f in ipairs(all) do
        local ok, message = pcall(f, address and window(address), ...)
        if not ok then problem = message end
    end
    if problem then error(problem, 0) end
end
