//! Lua, which the config is written in, from the system's `liblua`.

use std::cell::Cell;
use std::ffi::{CStr, c_char, c_int, c_longlong, c_void};
use std::ptr;

use crate::value::Value;

#[repr(C)]
struct State {
    _private: [u8; 0],
}

type Function = unsafe extern "C-unwind" fn(*mut State) -> c_int;

#[link(name = "lua")]
unsafe extern "C-unwind" {
    fn luaL_newstate() -> *mut State;
    fn luaL_openselectedlibs(lua: *mut State, load: c_int, preload: c_int);
    fn luaL_loadbufferx(
        lua: *mut State,
        text: *const c_char,
        len: usize,
        name: *const c_char,
        mode: *const c_char,
    ) -> c_int;
    fn luaL_error(lua: *mut State, format: *const c_char, ...) -> c_int;
    fn luaL_traceback(lua: *mut State, from: *mut State, message: *const c_char, level: c_int);
    fn lua_close(lua: *mut State);
    fn lua_absindex(lua: *mut State, index: c_int) -> c_int;
    fn lua_gettop(lua: *mut State) -> c_int;
    fn lua_settop(lua: *mut State, index: c_int);
    fn lua_checkstack(lua: *mut State, count: c_int) -> c_int;
    fn lua_type(lua: *mut State, index: c_int) -> c_int;
    fn lua_isinteger(lua: *mut State, index: c_int) -> c_int;
    fn lua_tonumberx(lua: *mut State, index: c_int, ok: *mut c_int) -> f64;
    fn lua_tointegerx(lua: *mut State, index: c_int, ok: *mut c_int) -> c_longlong;
    fn lua_toboolean(lua: *mut State, index: c_int) -> c_int;
    fn lua_tolstring(lua: *mut State, index: c_int, len: *mut usize) -> *const c_char;
    fn lua_rawlen(lua: *mut State, index: c_int) -> u64;
    fn lua_rawgeti(lua: *mut State, index: c_int, key: c_longlong) -> c_int;
    fn lua_rawseti(lua: *mut State, index: c_int, key: c_longlong);
    fn lua_next(lua: *mut State, index: c_int) -> c_int;
    fn lua_pushnil(lua: *mut State);
    fn lua_pushnumber(lua: *mut State, number: f64);
    fn lua_pushinteger(lua: *mut State, number: c_longlong);
    fn lua_pushlstring(lua: *mut State, text: *const c_char, len: usize) -> *const c_char;
    fn lua_pushboolean(lua: *mut State, on: c_int);
    fn lua_pushvalue(lua: *mut State, index: c_int);
    fn lua_pushcclosure(lua: *mut State, function: Function, upvalues: c_int);
    fn lua_rawset(lua: *mut State, index: c_int);
    fn lua_createtable(lua: *mut State, items: c_int, members: c_int);
    fn lua_getglobal(lua: *mut State, name: *const c_char) -> c_int;
    fn lua_setglobal(lua: *mut State, name: *const c_char);
    fn lua_pcallk(
        lua: *mut State,
        arguments: c_int,
        results: c_int,
        handler: c_int,
        context: isize,
        then: *const c_void,
    ) -> c_int;
    fn lua_sethook(
        lua: *mut State,
        hook: Option<unsafe extern "C-unwind" fn(*mut State, *mut c_void)>,
        mask: c_int,
        count: c_int,
    );
}

const HOOK_COUNT: c_int = 1 << 3;
/// Instructions a call may take, about a second's worth.
const PATIENCE: c_int = 50_000_000;
/// How deep tables are read, so that one inside itself ends.
const DEPTH: u32 = 16;

/// What Lua asks the compositor for.
pub(crate) trait Host {
    fn call(&mut self, name: &str, argument: Value) -> Result<Value, String>;
}

type HostPtr = *mut (dyn Host + 'static);

thread_local! {
    static HOST: Cell<Option<HostPtr>> = const { Cell::new(None) };
}

pub(crate) struct Lua(*mut State);

impl Drop for Lua {
    fn drop(&mut self) {
        // SAFETY: the state is ours and nothing runs in it, since running borrows `self`.
        unsafe { lua_close(self.0) }
    }
}

impl Lua {
    pub(crate) fn new() -> Result<Lua, String> {
        // SAFETY: these set up a state that nobody else has.
        let lua = unsafe {
            let lua = luaL_newstate();
            if lua.is_null() {
                return Err("no memory for Lua".into());
            }
            luaL_openselectedlibs(lua, !0, 0);
            lua_pushcclosure(lua, host, 0);
            lua_setglobal(lua, c"host".as_ptr());
            Lua(lua)
        };
        lua.start(include_str!("prelude.lua"), "prelude", 0)?;
        Ok(lua)
    }

    /// Runs `code`, which may call `host`, and returns what it returns, only the first value.
    pub(crate) fn run(&self, host: &mut dyn Host, code: &str, name: &str) -> Result<Value, String> {
        self.with(host, || self.start(code, name, 1))
    }

    /// Calls a global function.
    pub(crate) fn call(
        &self,
        host: &mut dyn Host,
        function: &CStr,
        arguments: &[Value],
    ) -> Result<(), String> {
        // SAFETY: the name is a C string, and the stack has room for what is pushed.
        self.with(host, || unsafe {
            let top = lua_gettop(self.0);
            lua_checkstack(self.0, arguments.len() as c_int + 8);
            lua_pushcclosure(self.0, explain, 0);
            lua_getglobal(self.0, function.as_ptr());
            for argument in arguments {
                push(self.0, argument);
            }
            self.finish(top, arguments.len() as c_int, 0).map(|_| ())
        })
    }

    fn with<T>(&self, host: &mut dyn Host, run: impl FnOnce() -> T) -> T {
        struct Back(Option<HostPtr>);
        impl Drop for Back {
            fn drop(&mut self) {
                HOST.set(self.0);
            }
        }
        let host: *mut (dyn Host + '_) = host;
        // SAFETY: only the lifetime changes, and `Back` takes the pointer away before it ends.
        let host: HostPtr = unsafe { std::mem::transmute(host) };
        let _back = Back(HOST.replace(Some(host)));
        run()
    }

    fn start(&self, code: &str, name: &str, results: c_int) -> Result<Value, String> {
        let chunk = format!("={name}\0");
        // SAFETY: the text has its length with it, and `chunk` ends in a zero.
        unsafe {
            let top = lua_gettop(self.0);
            lua_checkstack(self.0, 8);
            lua_pushcclosure(self.0, explain, 0);
            let loaded = luaL_loadbufferx(
                self.0,
                code.as_ptr().cast(),
                code.len(),
                chunk.as_ptr().cast(),
                c"t".as_ptr(),
            );
            if loaded != 0 {
                let problem = text(self.0, -1);
                lua_settop(self.0, top);
                return Err(problem);
            }
            self.finish(top, 0, results)
        }
    }

    /// Calls the function on the stack, which `explain` is below of at `top + 1`.
    ///
    /// # Safety
    /// The function and its arguments have to be the topmost values.
    unsafe fn finish(&self, top: c_int, arguments: c_int, results: c_int) -> Result<Value, String> {
        // SAFETY: as the caller promises.
        unsafe {
            lua_sethook(self.0, Some(stop), HOOK_COUNT, PATIENCE);
            let failed = lua_pcallk(self.0, arguments, results, top + 1, 0, ptr::null()) != 0;
            lua_sethook(self.0, None, 0, 0);
            let result = if failed {
                Err(text(self.0, -1))
            } else if results == 0 {
                Ok(Value::Nil)
            } else {
                Ok(read(self.0, -1, 0))
            };
            lua_settop(self.0, top);
            result
        }
    }
}

unsafe extern "C-unwind" fn stop(lua: *mut State, _: *mut c_void) {
    // SAFETY: Lua calls this in a call that is running, where an error unwinds to `lua_pcallk`.
    unsafe {
        luaL_error(lua, c"took too long".as_ptr());
    }
}

unsafe extern "C-unwind" fn explain(lua: *mut State) -> c_int {
    // SAFETY: Lua calls this with the error on its stack.
    unsafe {
        let message = lua_tolstring(lua, 1, ptr::null_mut());
        if message.is_null() {
            lua_pushvalue(lua, 1);
        } else {
            luaL_traceback(lua, lua, message, 1);
        }
    }
    1
}

/// `host(name, argument)` in Lua. It never raises an error itself: that would skip what Rust has to
/// drop. The prelude raises it.
unsafe extern "C-unwind" fn host(lua: *mut State) -> c_int {
    let result = {
        // SAFETY: the arguments are on the stack, and `read` leaves it as it was.
        let (name, argument) = unsafe {
            if lua_gettop(lua) < 2 {
                lua_settop(lua, 2);
            }
            (text(lua, 1), read(lua, 2, 0))
        };
        // Taken while it is in use, so that there is never a second reference.
        match HOST.take() {
            Some(host) => {
                // SAFETY: `Lua::with` keeps the host borrowed for as long as the pointer is set.
                let result = unsafe { &mut *host }.call(&name, argument);
                HOST.set(Some(host));
                result
            }
            None => Err("the compositor can't be asked from here".into()),
        }
    };
    let (ok, value) = match result {
        Ok(value) => (true, value),
        Err(problem) => (false, Value::Str(problem)),
    };
    // SAFETY: `push` makes room for what it pushes.
    unsafe {
        lua_checkstack(lua, 4);
        lua_pushboolean(lua, ok.into());
        push(lua, &value);
    }
    2
}

unsafe fn text(lua: *mut State, index: c_int) -> String {
    let mut len = 0;
    // SAFETY: the index is one the caller has checked, and Lua keeps the text while it is there.
    unsafe {
        let text = lua_tolstring(lua, index, &raw mut len);
        if text.is_null() {
            return "an error without a message".into();
        }
        String::from_utf8_lossy(std::slice::from_raw_parts(text.cast(), len)).into_owned()
    }
}

/// The value at `index`. A function is `Nil`, and a table with items has only those.
unsafe fn read(lua: *mut State, index: c_int, depth: u32) -> Value {
    // SAFETY: the index is one the caller has checked; the stack ends as it was.
    unsafe {
        let index = lua_absindex(lua, index);
        match lua_type(lua, index) {
            1 => Value::Bool(lua_toboolean(lua, index) != 0),
            3 if lua_isinteger(lua, index) != 0 => {
                Value::Int(lua_tointegerx(lua, index, ptr::null_mut()))
            }
            3 => Value::Num(lua_tonumberx(lua, index, ptr::null_mut())),
            4 => Value::Str(text(lua, index)),
            5 if depth < DEPTH && lua_checkstack(lua, 4) != 0 => {
                let len = lua_rawlen(lua, index);
                if len > 0 {
                    let item = |i| {
                        lua_rawgeti(lua, index, i);
                        let value = read(lua, -1, depth + 1);
                        lua_settop(lua, -2);
                        value
                    };
                    return Value::List((1..=len as c_longlong).map(item).collect());
                }
                let mut members = Vec::new();
                lua_pushnil(lua);
                while lua_next(lua, index) != 0 {
                    // Converting a number in place would confuse `lua_next`.
                    if lua_type(lua, -2) == 4 {
                        members.push((text(lua, -2), read(lua, -1, depth + 1)));
                    }
                    lua_settop(lua, -2);
                }
                // Lua has no order of its own for them.
                members.sort_by(|(a, _), (b, _)| a.cmp(b));
                Value::Map(members)
            }
            _ => Value::Nil,
        }
    }
}

unsafe fn push(lua: *mut State, value: &Value) {
    // SAFETY: room is made for each value, and texts have their length with them.
    unsafe {
        lua_checkstack(lua, 4);
        let string = |text: &str| {
            lua_pushlstring(lua, text.as_ptr().cast(), text.len());
        };
        match value {
            Value::Nil => lua_pushnil(lua),
            Value::Bool(on) => lua_pushboolean(lua, (*on).into()),
            Value::Int(n) => lua_pushinteger(lua, *n),
            Value::Num(n) => lua_pushnumber(lua, *n),
            Value::Str(text) => string(text),
            Value::List(items) => {
                lua_createtable(lua, items.len() as c_int, 0);
                for (i, item) in (1..).zip(items) {
                    push(lua, item);
                    lua_rawseti(lua, -2, i);
                }
            }
            Value::Map(members) => {
                lua_createtable(lua, 0, members.len() as c_int);
                for (key, value) in members {
                    string(key);
                    push(lua, value);
                    lua_rawset(lua, -3);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::map;

    #[derive(Default)]
    struct Log(Vec<(String, Value)>);

    impl Host for Log {
        fn call(&mut self, name: &str, argument: Value) -> Result<Value, String> {
            self.0.push((name.into(), argument.clone()));
            match name {
                "active_window" => Ok("0xa".into()),
                "window" => Ok(map! { "class" => "files", "size" => map! { "x" => 10 } }),
                "monitor" => Err("no such mode".into()),
                _ => Ok(argument),
            }
        }
    }

    #[test]
    fn values_go_both_ways() {
        let (lua, mut log) = (Lua::new().expect("Lua"), Log::default());
        let value = lua.run(&mut log, "return { a = { 1, 2.5, 'x' }, b = true }", "test");
        let list = vec![1.into(), 2.5.into(), "x".into()];
        assert_eq!(value, Ok(map! { "a" => list, "b" => true }));
        let nested = lua.run(&mut log, "local t = {} t.t = t return t", "test");
        assert!(nested.is_ok());
    }

    #[test]
    fn windows_are_read_when_asked() {
        let (lua, mut log) = (Lua::new().expect("Lua"), Log::default());
        let code = "local w = hl.get_active_window() return w.class .. w.size.x .. w.address";
        assert_eq!(lua.run(&mut log, code, "test"), Ok("files100xa".into()));
    }

    #[test]
    fn errors_come_back_with_their_place() {
        let (lua, mut log) = (Lua::new().expect("Lua"), Log::default());
        let problem = lua
            .run(&mut log, "\nhl.monitor({})", "session.lua")
            .expect_err("a refusal");
        assert!(
            problem.starts_with("session.lua:2: no such mode"),
            "{problem}"
        );
        assert!(lua.run(&mut log, "hl.monitor(", "x").is_err());
        assert!(
            lua.run(&mut log, "return pcall(hl.monitor, {})", "x")
                .is_ok()
        );
        let endless = lua.run(&mut log, "while true do end", "x");
        assert!(endless.expect_err("a limit").contains("took too long"));
        // It still works afterwards.
        assert_eq!(lua.run(&mut log, "return 1", "x"), Ok(1.into()));
    }

    #[test]
    fn dispatchers_name_themselves() {
        let (lua, mut log) = (Lua::new().expect("Lua"), Log::default());
        let code = "hl.dispatch(hl.dsp.window.move({ workspace = 3 })) hl.nothing_known(1)";
        lua.run(&mut log, code, "test").expect("both");
        let action = map! { "argument" => map! { "workspace" => 3 }, "dsp" => "window.move" };
        assert_eq!(log.0[0], ("dispatch".into(), action));
        assert_eq!(log.0[1], ("unknown".into(), "hl.nothing_known".into()));
    }

    #[test]
    fn callbacks_run_later() {
        let (lua, mut log) = (Lua::new().expect("Lua"), Log::default());
        let code = "hl.bind('SUPER + M', function() hl.exec_cmd('a') end)
            hl.on('window.active', function(w, reason) hl.exec_cmd(w.address .. reason) end)";
        lua.run(&mut log, code, "test").expect("both");
        let id = log.0[0].1.get("run").clone();
        log.0.clear();
        lua.call(&mut log, c"_tess_run", &[id]).expect("the key");
        let event = ["window.active".into(), "0xb".into(), 1.into()];
        lua.call(&mut log, c"_tess_emit", &event)
            .expect("the event");
        let ran: Vec<&Value> = log.0.iter().map(|(_, v)| v).collect();
        let ran: Vec<_> = ran.iter().map(|v| v.get("command").text()).collect();
        assert_eq!(ran, [Some("a".into()), Some("0xb1".into())]);
    }
}
