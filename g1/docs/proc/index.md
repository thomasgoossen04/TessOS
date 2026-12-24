# Child processes and sandboxing

Enable the `proc` feature and use `g1::proc` to run a standard `Command` with a deadline, tree termination or an explicit isolation policy. The defaults inherit the caller's credentials and apply no Linux restrictions.

## Capture or stream

Use `capture` for bounded output. It closes stdin, drains stdout and stderr on separate threads and returns `std::process::Output` even for a nonzero exit code.

```rust
use g1_proc::{Options, capture};
use std::{process::Command, time::Duration};

let mut command = Command::new("rustc");
command.arg("--version");
let output = capture(command, Options {
    timeout: Some(Duration::from_secs(10)),
    ..Default::default()
})?;
assert!(output.status.success());
# Ok::<(), g1_proc::Error>(())
```

For interactive or unbounded output, configure `Stdio::piped()` on the command and call `spawn`. Take each pipe once with `take_stdin`, `take_stdout` or `take_stderr`. Drain both output streams concurrently. Drop any stdin handle you took to send EOF. `wait` closes stdin if the child handle owns it.

The timeout starts after launch. Only `wait` and `capture` enforce it. A blocked caller reading a pipe has to arrange its own deadline. On timeout the library kills the tree, reaps the leader and returns `Error::Timeout`, discarding captured bytes. OS failures return `Error::Io`. Capture buffers output in the parent, outside child memory limits.

`try_wait` gives the status of a child that ended without blocking, for a caller that watches something else beside it.

Call `kill_tree` before `wait` to terminate a running group explicitly. Dropping an unwaited child also attempts termination and reaps it. A successful wait releases control of the group. Descendants can outlive a normally exiting leader. Windows launches suspended in a Job Object and reserves the command's creation flags. Unix uses a process group. Descendants that change groups or sessions can escape group signals and keep pipes open. A delegated Linux cgroup adds termination through `cgroup.kill` for all processes remaining in that group.

## Pseudoterminals

Interactive programs (shells, editors, agent command line tools) need a terminal. `spawn_pty` starts a command on a new one, replacing its standard streams: a pseudoterminal on Linux and macOS, ConPTY on Windows.

```rust,no_run
use g1_proc::{PtySize, spawn_pty};
use std::{io::Read, process::Command};

let mut pty = spawn_pty(Command::new("top"), PtySize::default())?;
let mut reader = pty.take_reader().expect("taken once");
let mut bytes = [0; 4096];
let n = reader.read(&mut bytes).expect("read");
pty.resize(PtySize { cols: 100, rows: 30, ..Default::default() })?;
# Ok::<(), g1_proc::Error>(())
```

The bytes are what a terminal receives, escape sequences included; a terminal emulator turns them into a screen. Write typed input to `take_writer`. Read on a thread of its own, since a child whose output is not drained blocks, and poll `try_wait` for the exit. The child leads its own session or job, so dropping the `Pty` or calling `kill_tree` ends what it started.

On Windows, `.cmd` and `.bat` programs run through `cmd.exe`, which rejects arguments containing quotes, `%`, `!` or line breaks, and `Command::env_clear` is not applied.

## Credentials and isolation

On Linux and macOS, `Options::user` clears supplementary groups and sets GID before UID. This requires sufficient privileges. Supply a trusted absolute executable path, working directory and environment. Clear inherited secrets with `Command::env_clear`. Windows rejects Unix credentials. macOS and Windows reject `Some(Linux)`. Setup errors prevent execution.

The Linux controls compose independently. This example requests a private network namespace and read-only access to the filesystem for the operations Landlock handles.

```rust,no_run
use g1_proc::{Access, Linux, Namespace, Options, capture};
use std::process::Command;

let options = Options {
    linux: Some(Linux {
        namespaces: vec![Namespace::Network],
        filesystem: Some(vec![Access::ReadExecute("/".into())]),
        ..Default::default()
    }),
    ..Default::default()
};
let output = capture(Command::new("/usr/bin/id"), options)?;
# Ok::<(), g1_proc::Error>(())
```

- Give `Cgroup::parent` a trusted, delegated cgroup v2 directory with the requested controllers enabled in `cgroup.subtree_control` and permission to migrate the child. Each launch creates a subgroup. `memory_bytes` sets `memory.max`. `cpu_millis` sets `cpu.max` with a 100 ms period, so 500 allows half of one CPU. Keep the child from writing cgroup controls. Removal on drop requires an empty subgroup.
- `Namespace` supports network, IPC, hostname (UTS), mount and cgroup namespaces. These require namespace privileges. The mount namespace starts with the inherited mounts and makes propagation private. A cgroup namespace changes visibility. Resource limits come from `Cgroup`.
- `filesystem` uses Landlock ABI 3 rights through TRUNCATE. Directory grants add together. Include the executable, dynamic loader and libraries. Read-write grants also permit execution and file creation. Already-open descriptors and operations such as chmod remain outside these rights.
- `allowed_syscalls` installs a seccomp filter with up to 2045 native syscall numbers. Include write, execve and exit_group for launch and error handling (1, 59, 231 on x86-64 or 64, 221, 94 on arm64 and riscv64), plus every call the loader and program need. Other numbers return EPERM. An architecture mismatch kills the process. The filter checks numbers only.
- Landlock and seccomp set no-new-privileges and support x86-64, arm64 and riscv64 Linux. Review inherited descriptors, environment, credentials, capabilities and kernel policy together before running untrusted programs. Each control covers only its own resource.
