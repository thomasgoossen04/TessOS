//! Pseudoconsoles (ConPTY). `std::process::Command` can't attach one, so the process is created
//! here from the command's program, arguments, environment changes and directory.

use std::ffi::{OsStr, c_void};
use std::fs::File;
use std::io::{self, Read};
use std::os::windows::{
    ffi::OsStrExt,
    io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    process::ExitStatusExt,
};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use crate::PtySize;

#[repr(C)]
#[derive(Clone, Copy)]
struct Coord {
    x: i16,
    y: i16,
}

#[repr(C)]
struct StartupInfo {
    cb: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    position_and_size: [u32; 7],
    flags: u32,
    show_window: u16,
    reserved_size: u16,
    reserved_bytes: *mut u8,
    std_input: RawHandle,
    std_output: RawHandle,
    std_error: RawHandle,
}

#[repr(C)]
struct StartupInfoEx {
    info: StartupInfo,
    attributes: *mut c_void,
}

#[repr(C)]
struct ProcessInformation {
    process: RawHandle,
    thread: RawHandle,
    process_id: u32,
    thread_id: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreatePipe(
        read: *mut RawHandle,
        write: *mut RawHandle,
        attributes: *const c_void,
        size: u32,
    ) -> i32;
    fn CreatePseudoConsole(
        size: Coord,
        input: RawHandle,
        output: RawHandle,
        flags: u32,
        console: *mut isize,
    ) -> i32;
    fn ResizePseudoConsole(console: isize, size: Coord) -> i32;
    fn ClosePseudoConsole(console: isize);
    fn InitializeProcThreadAttributeList(
        list: *mut c_void,
        count: u32,
        flags: u32,
        size: *mut usize,
    ) -> i32;
    fn UpdateProcThreadAttribute(
        list: *mut c_void,
        flags: u32,
        attribute: usize,
        value: *const c_void,
        size: usize,
        previous: *mut c_void,
        return_size: *mut usize,
    ) -> i32;
    fn DeleteProcThreadAttributeList(list: *mut c_void);
    fn CreateProcessW(
        application: *const u16,
        command_line: *mut u16,
        process_attributes: *const c_void,
        thread_attributes: *const c_void,
        inherit_handles: i32,
        flags: u32,
        environment: *const c_void,
        directory: *const u16,
        startup: *const StartupInfo,
        information: *mut ProcessInformation,
    ) -> i32;
    fn CreateJobObjectW(attributes: RawHandle, name: *const u16) -> RawHandle;
    fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
    fn TerminateJobObject(job: RawHandle, code: u32) -> i32;
    fn TerminateProcess(process: RawHandle, code: u32) -> i32;
    fn ResumeThread(thread: RawHandle) -> u32;
    fn WaitForSingleObject(handle: RawHandle, milliseconds: u32) -> u32;
    fn GetExitCodeProcess(process: RawHandle, code: *mut u32) -> i32;
}

const PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE: usize = 0x0002_0016;
const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
const CREATE_UNICODE_ENVIRONMENT: u32 = 0x400;
const CREATE_SUSPENDED: u32 = 4;
const STARTF_USESTDHANDLES: u32 = 0x100;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 0x102;
const INFINITE: u32 = u32::MAX;

pub(crate) struct PtyRead(File);

impl Read for PtyRead {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.0.read(buf) {
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(0),
            other => other,
        }
    }
}

pub(crate) type PtyWrite = File;

struct Console(isize);

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: the handle came from `CreatePseudoConsole` and is closed once.
        unsafe { ClosePseudoConsole(self.0) };
    }
}

pub(crate) struct Pty {
    console: Option<Console>,
    job: OwnedHandle,
    process: OwnedHandle,
    id: u32,
    status: Option<ExitStatus>,
}

fn coord(size: PtySize) -> Coord {
    Coord {
        x: size.cols.clamp(1, i16::MAX as u16) as i16,
        y: size.rows.clamp(1, i16::MAX as u16) as i16,
    }
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let mut read = std::ptr::null_mut();
    let mut write = std::ptr::null_mut();
    // SAFETY: both pointers are valid for one handle.
    check(unsafe { CreatePipe(&mut read, &mut write, std::ptr::null(), 0) })?;
    // SAFETY: `CreatePipe` returned two fresh owned handles.
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        )
    })
}

fn wide(text: &OsStr) -> io::Result<Vec<u16>> {
    let mut out: Vec<u16> = text.encode_wide().collect();
    if out.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    out.push(0);
    Ok(out)
}

/// Appends `arg` quoted as the C runtime splits command lines.
fn quote(out: &mut Vec<u16>, arg: &OsStr) {
    let units: Vec<u16> = arg.encode_wide().collect();
    let plain = !units.is_empty() && !units.iter().any(|&u| u == 32 || u == 9 || u == 34);
    if plain {
        out.extend(units);
        return;
    }
    out.push(34);
    let mut slashes = 0;
    for unit in units {
        if unit == 92 {
            slashes += 1;
        } else {
            if unit == 34 {
                out.extend(std::iter::repeat_n(92, slashes + 1));
            }
            slashes = 0;
        }
        out.push(unit);
    }
    out.extend(std::iter::repeat_n(92, slashes));
    out.push(34);
}

/// The variables the child gets, when `command` changes any.
fn environment(command: &Command) -> Option<Vec<(std::ffi::OsString, std::ffi::OsString)>> {
    command.get_envs().next()?;
    let mut variables: Vec<_> = std::env::vars_os().collect();
    let same = |a: &OsStr, b: &OsStr| a.eq_ignore_ascii_case(b);
    for (name, value) in command.get_envs() {
        variables.retain(|(existing, _)| !same(existing, name));
        if let Some(value) = value {
            variables.push((name.to_owned(), value.to_owned()));
        }
    }
    variables.sort_by_key(|(name, _)| name.to_ascii_uppercase());
    Some(variables)
}

/// Finds `program` as a shell would, so that `.cmd` shims are found too.
fn resolve(program: &OsStr, path: Option<&OsStr>) -> PathBuf {
    let program = Path::new(program);
    let extensions: &[&str] = if program.extension().is_some() {
        &[""]
    } else {
        &["exe", "cmd", "bat"]
    };
    let directories: Vec<PathBuf> = if program.components().count() > 1 {
        vec![PathBuf::new()]
    } else {
        path.map(|p| std::env::split_paths(p).collect())
            .unwrap_or_default()
    };
    for directory in directories {
        for extension in extensions {
            let mut candidate = directory.join(program);
            if !extension.is_empty() {
                candidate.set_extension(extension);
            }
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    program.to_owned()
}

fn command_line(command: &Command, path: Option<&OsStr>) -> io::Result<(Vec<u16>, Vec<u16>)> {
    let program = resolve(command.get_program(), path);
    let batch = program
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let mut line = Vec::new();
    if !batch {
        quote(&mut line, program.as_os_str());
        for arg in command.get_args() {
            line.push(32);
            quote(&mut line, arg);
        }
        line.push(0);
        return Ok((wide(program.as_os_str())?, line));
    }
    let shell = std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd.exe".into());
    quote(&mut line, &shell);
    line.extend(" /d /s /c \"".encode_utf16());
    let parts = std::iter::once(program.as_os_str()).chain(command.get_args());
    for (i, part) in parts.enumerate() {
        let unsafe_for_cmd = |u: u16| matches!(u, 10 | 13 | 33 | 34 | 37);
        if part.encode_wide().any(unsafe_for_cmd) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "batch file arguments can't contain quotes, %, ! or line breaks",
            ));
        }
        if i > 0 {
            line.push(32);
        }
        line.push(34);
        line.extend(part.encode_wide());
        line.push(34);
    }
    line.push(34);
    line.push(0);
    Ok((wide(&shell)?, line))
}

/// A process attribute list naming one pseudoconsole.
struct Attributes(Vec<usize>);

impl Attributes {
    fn new(console: isize) -> io::Result<Attributes> {
        let mut size = 0;
        // SAFETY: a null list asks for the size needed.
        unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
        let mut buffer = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
        let list = buffer.as_mut_ptr().cast();
        // SAFETY: the buffer is aligned and at least `size` bytes.
        check(unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut size) })?;
        let mut attributes = Attributes(buffer);
        // SAFETY: the list is initialized; the pseudoconsole handle itself is the value.
        check(unsafe {
            UpdateProcThreadAttribute(
                attributes.list(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
                console as *const c_void,
                std::mem::size_of::<isize>(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        })?;
        Ok(attributes)
    }

    fn list(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: the list was initialized and is deleted once.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

pub(crate) fn spawn_pty(command: Command, size: PtySize) -> io::Result<(Pty, PtyRead, PtyWrite)> {
    let (console_input, input) = pipe()?;
    let (output, console_output) = pipe()?;
    let mut handle = 0;
    // SAFETY: both pipe ends are open and `handle` receives the pseudoconsole.
    let result = unsafe {
        CreatePseudoConsole(
            coord(size),
            console_input.as_raw_handle(),
            console_output.as_raw_handle(),
            0,
            &mut handle,
        )
    };
    if result < 0 {
        return Err(io::Error::from_raw_os_error(result));
    }
    let console = Console(handle);
    drop((console_input, console_output));

    let variables = environment(&command);
    let path = variables
        .as_ref()
        .and_then(|v| v.iter().find(|(n, _)| n.eq_ignore_ascii_case("PATH")))
        .map(|(_, value)| value.clone())
        .or_else(|| std::env::var_os("PATH"));
    let (application, mut line) = command_line(&command, path.as_deref())?;
    let block = variables.map(|variables| {
        let mut block: Vec<u16> = Vec::new();
        for (name, value) in variables {
            block.extend(name.encode_wide());
            block.push(61);
            block.extend(value.encode_wide());
            block.push(0);
        }
        block.push(0);
        block
    });
    let directory = command
        .get_current_dir()
        .map(|d| wide(d.as_os_str()))
        .transpose()?;
    // A bare name that was not found is left to `CreateProcessW`'s own search.
    let application = Some(application).filter(|a| a.contains(&92) || a.contains(&47));

    // SAFETY: a zeroed job object request is unnamed with default security.
    let job = unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `CreateJobObjectW` returns a fresh owned handle.
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    let mut attributes = Attributes::new(console.0)?;
    // SAFETY: all-zero is a valid `STARTUPINFOEXW`.
    let mut startup: StartupInfoEx = unsafe { std::mem::zeroed() };
    startup.info.cb = std::mem::size_of::<StartupInfoEx>() as u32;
    // Null standard handles keep the child from using the parent's redirected ones.
    startup.info.flags = STARTF_USESTDHANDLES;
    startup.attributes = attributes.list();
    // SAFETY: all-zero is a valid `PROCESS_INFORMATION`.
    let mut information: ProcessInformation = unsafe { std::mem::zeroed() };
    // SAFETY: every pointer is null or points to a buffer that outlives the call, the strings are
    // terminated and `startup` is the extended structure its `cb` and the flags announce.
    check(unsafe {
        CreateProcessW(
            application
                .as_ref()
                .map_or(std::ptr::null(), |a| a.as_ptr()),
            line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
            block
                .as_ref()
                .map_or(std::ptr::null(), |b| b.as_ptr().cast()),
            directory.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()),
            &startup.info,
            &mut information,
        )
    })?;
    // SAFETY: `CreateProcessW` returned two fresh owned handles.
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(information.process),
            OwnedHandle::from_raw_handle(information.thread),
        )
    };
    // SAFETY: the three handles are open.
    let started = unsafe {
        AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) != 0
            && ResumeThread(thread.as_raw_handle()) != u32::MAX
    };
    if !started {
        let error = io::Error::last_os_error();
        // SAFETY: the process handle is open.
        unsafe { TerminateProcess(process.as_raw_handle(), 1) };
        return Err(error);
    }
    let pty = Pty {
        console: Some(console),
        job,
        process,
        id: information.process_id,
        status: None,
    };
    Ok((pty, PtyRead(File::from(output)), File::from(input)))
}

impl Pty {
    pub(crate) fn id(&self) -> u32 {
        self.id
    }

    pub(crate) fn resize(&self, size: PtySize) -> io::Result<()> {
        let Some(console) = &self.console else {
            return Ok(());
        };
        // SAFETY: the pseudoconsole is open.
        let result = unsafe { ResizePseudoConsole(console.0, coord(size)) };
        if result < 0 {
            return Err(io::Error::from_raw_os_error(result));
        }
        Ok(())
    }

    /// Once the child has exited, closes the pseudoconsole, which ends the reader's stream.
    fn wait_for(&mut self, milliseconds: u32) -> io::Result<Option<ExitStatus>> {
        if self.status.is_some() {
            return Ok(self.status);
        }
        let process = self.process.as_raw_handle();
        // SAFETY: the process handle is open.
        match unsafe { WaitForSingleObject(process, milliseconds) } {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => return Ok(None),
            _ => return Err(io::Error::last_os_error()),
        }
        let mut code = 0;
        // SAFETY: the process handle is open and `code` is writable.
        check(unsafe { GetExitCodeProcess(process, &mut code) })?;
        self.status = Some(ExitStatus::from_raw(code));
        self.console = None;
        Ok(self.status)
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.wait_for(0)
    }

    pub(crate) fn wait(&mut self) -> io::Result<ExitStatus> {
        self.wait_for(INFINITE)?
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }

    pub(crate) fn kill_tree(&mut self) -> io::Result<()> {
        if self.status.is_some() {
            return Ok(());
        }
        // SAFETY: the job handle is open.
        check(unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) })
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if self.status.is_none() {
            let _ = self.kill_tree();
        }
    }
}
