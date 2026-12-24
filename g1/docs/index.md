# g1 documentation

How each building block works, why it is designed the way it is, and how to use it. One folder per
crate; every folder starts with an `index.md`.

- [app/](app/index.md): `g1-app`, running as a program or service: paths, settings, logging, signals and systemd.
- [boot/](boot/index.md): `g1-boot`, runs a `g1-ui` view in an initramfs on DRM/KMS and evdev, without a display server or GPU driver.
- [cli/](cli/index.md): `g1-cli`, command line parsing derived from a struct, with subcommands and generated help.
- [core/](core/index.md): `g1-core`, the foundation every other block builds on.
- [dbus/](dbus/index.md) covers local D-Bus calls, services and signals with `g1-dbus`.
- [doc/](doc/index.md): `g1-doc`, a view for documents: an HTML and CSS engine with selection, links and images, without scripts or network access.
- [fs/](fs/index.md): `g1-fs`, watching files, atomic writes, directory walking and file locks.
- [gpu/](gpu/index.md): `g1-gpu`, a cross-platform GPU abstraction for compute, rasterization and ray tracing.
- [http/](http/index.md): `g1-http`, synchronous HTTP/1.1, HTTP/2, and HTTP/3 server and client.
- [ipc/](ipc/index.md): `g1-ipc`, local IPC between processes: calls and streams over Unix sockets or named pipes, peer credentials and descriptor passing.
- [llm/](llm/index.md): `g1-llm`, a client for OpenAI-compatible model servers: streaming chat, tool calls, structured output, embeddings and a fake server for tests.
- [proc/](proc/index.md) covers child processes, timeouts and Linux sandboxing with `g1-proc`.
- [store/](store/index.md): `g1-store`, embedded, bitrot-resistant transactional database with KV, ORM, vector and full-text search, snapshots and backups.
- [terminal/](terminal/index.md): `g1-terminal`, a terminal panel for `g1-ui`, emulated by libghostty-vt.
- [tool/](tool/index.md): `g1-tool`, the `g1` command that looks up g1's API, guides and examples for AI agents.
- [tui/](tui/index.md): `g1-tui`, full-screen terminal interfaces with a ratatui-style API, also on a bare Linux console.
- [ui/](ui/index.md): `g1-ui`, a UI framework: element trees rebuilt every frame, flex layout, built-in controls and text, drawn with `g1-gpu`.
- [uic/](uic/index.md) covers the component gallery and 18 house styles for `g1-uic`.
