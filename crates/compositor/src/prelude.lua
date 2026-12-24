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
    "get_active_workspace", "get_active_monitor", "get_config", "exec_cmd", "unbind", "version",
}) do
    forward(name)
end

function hl.curve(name, curve) call("curve", { name = name, curve = curve }) end
function hl.animation(animation) call("animation", animation) end
function hl.env(name, value, dbus) call("env", { name = name, value = tostring(value), dbus = dbus }) end
function hl.exec_once(command) call("exec_once", command) end
function hl.gesture() end
function hl.device() end
function hl.permission() end
function hl.workspace_rule(rule) call("workspace_rule", rule) end

hl.plugin = setmetatable({
    load = function(path) call("plugin", path) end,
}, { __index = function(_, name) return no_effect("hl.plugin." .. tostring(name)) end })
hl.notification = setmetatable({
    create = function(n) call("notify", n) end,
}, { __index = function(_, name) return no_effect("hl.notification." .. tostring(name)) end })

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
    call("timer", { run = id, timeout = options and options.timeout or 0, again = again })
    return { remove = function() functions[id] = nil end }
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
