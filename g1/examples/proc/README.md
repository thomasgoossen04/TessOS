# Child processes

The proc block runs child programs and manages their lifetime. The example runs itself as a worker so it needs no shell or external commands.

- Pass a worker argument through a standard command.
- Capture the reply with a five-second timeout and check the exit status.

Run `cargo run -p example-proc` to print `hello from the child`.

See the [process guide](../../docs/proc/index.md) for pipes, termination and sandboxing.
