---
name: g1-proc
description: Child processes, tree termination, Unix credentials and Linux isolation. Use when launching children or changing crates/proc.
---

# g1-proc

Read [the process guide](../../../docs/proc/index.md) for policy scope, privileges and usage.

- In src/lib.rs use capture for bounded output, spawn and Child for interactive pipes. Options supplies a wait deadline, User and Linux. Error distinguishes timeouts from OS failures.
- src/pty.rs has spawn_pty, Pty, PtyReader, PtyWriter and PtySize. sys/unix_pty.rs opens /dev/ptmx (close-on-exec, so no other child inherits a master) and calls setsid and TIOCSCTTY before exec; a read error of EIO is end of stream. sys/windows_pty.rs calls CreateProcessW itself because std cannot attach a pseudoconsole; the output stream ends only once try_wait or wait sees the exit and closes it.
- sys/unix.rs reserves a process group until wait reaps the leader. Never signal that numeric group after reaping. sys/windows.rs assigns a suspended child to a job before resuming it.
- sys/linux.rs prepares Cgroup membership and Namespace flags. Keep the membership descriptor open through fork. Prepare allocations and paths in the parent and keep pre_exec allocation-free.
- sys/linux/landlock.rs translates Access into ABI 3 directory grants. sys/linux/filter.rs checks the audit architecture before comparing syscall numbers. Preserve write, execve and exit_group for launch and failure reporting.
- Run cargo test -p g1-proc and cargo run -p example-proc. Check privileged policies on a Linux host with delegated controllers and namespace permissions. Keep the guide and example aligned with API changes.
