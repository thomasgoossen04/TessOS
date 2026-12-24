# g1 — goosestack-1

g1 is a collection of Rust building blocks for Linux, macOS, and Windows. It keeps compile
times down by limiting dependencies and lets you choose which parts of the library to build.

The default crate gives you parallel loops, a job pool, arenas, and generational handles.
Optional features cover networking, storage, processes, model clients, graphics, and desktop
interfaces. You can use them together through one crate, without an async runtime.

## Get started

With Rust 1.100 or newer, add `g1` to your `Cargo.toml`.

```toml
[dependencies]
g1 = { git = "https://github.com/thomasgoossen04/g1.git" }
```

For example, [`parallel_for!`](docs/core/parallel-for.md) splits a loop across worker threads.
Each worker computes a partial sum, and `reduce` combines the results before the loop returns.

```rust
use g1::parallel_for;

fn main() {
    let sizes = vec![128_u64, 256, 512, 1024];
    let mut total = 0;

    parallel_for!(size in &sizes reduce(+: total) {
        total += *size;
    });

    assert_eq!(total, 1920);
}
```

## Choose your features

Core functions and types live at the root of `g1`. Each optional block has a Cargo feature
with the same name as its module. For example, to serve data from an embedded database,
enable `http` and `store` together.

```toml
[dependencies]
g1 = { git = "https://github.com/thomasgoossen04/g1.git", features = ["http", "store"] }
```

| Feature | Module | What you can do |
| --- | --- | --- |
| Always included | [`g1`](docs/core/index.md) | Split work across threads, allocate temporary data in arenas, and store objects behind stable handles. |
| `app` | [`g1::app`](docs/app/index.md) | Find your directories, keep a settings file, log, handle signals and report to systemd. |
| `cli` | [`g1::cli`](docs/cli/index.md) | Parse command lines into your own structs, with subcommands and generated help. |
| `dbus` | [`g1::dbus`](docs/dbus/index.md) | Call desktop services, own bus names and exchange signals over D-Bus. |
| `doc` | [`g1::doc`](docs/doc/index.md) | Show HTML documents in a view, with their own styles or your app's theme. |
| `fs` | [`g1::fs`](docs/fs/index.md) | Watch files, replace them atomically, walk directories and lock files. |
| `http` | [`g1::http`](docs/http/index.md) | Serve and call HTTP/1.1 and HTTP/2 APIs with typed routes and JSON. |
| `ipc` | [`g1::ipc`](docs/ipc/index.md) | Make calls and stream messages between local processes over Unix sockets or named pipes. |
| `proc` | [`g1::proc`](docs/proc/index.md) | Run child processes, capture output, set timeouts, and apply sandbox restrictions on Linux. |
| `store` | [`g1::store`](docs/store/index.md) | Store records in an embedded transactional database with full-text and vector search. |
| `llm` | [`g1::llm`](docs/llm/index.md) | Stream chat responses, make tool calls, and request embeddings from OpenAI-compatible servers. |
| `gpu` | [`g1::gpu`](docs/gpu/index.md) | Run compute and rendering commands with shaders written in Rust syntax. |
| `ui` | [`g1::ui`](docs/ui/index.md) | Build desktop views with flex layout, text, controls, and GPU rendering. |
| `uic` | [`g1::uic`](docs/uic/index.md) | Compose themed controls, tables, overlays, and charts with 18 theme presets and Lucide icons. |

The `http3` feature enables `http` and adds HTTP/3 over QUIC to `g1::http`.
The `dialog` feature enables `ui` and adds the desktop's [file dialogs](docs/ui/dialogs.md) to `g1::ui`.
For desktop apps that use both the view API and themed components, enable `ui` and `uic`.

## Use g1 with AI agents

The `g1` command gives coding agents the API, guides and examples in small parts, so they don't read
whole source files. Answers come from the version of g1 your project uses.

```sh
cargo install --git https://github.com/thomasgoossen04/g1.git g1-tool
```

Tell your agent to run `g1 skill` at the start of a session. The [guide](docs/tool/index.md) lists
the other commands.

## Try the examples

Run these commands from a checkout with [Rust](https://rustup.rs/) installed.

| Command | What it demonstrates |
| --- | --- |
| `cargo run -p example-core` | [Parallel loops, jobs, arenas, and handles](examples/core/README.md) |
| `cargo run -p example-dialog` | [File, folder and save dialogs of the desktop](examples/dialog/README.md) |
| `cargo run -p example-doc` | [An HTML viewer with zoom, selection and a reader look](examples/doc/README.md) |
| `cargo run -p example-http` | [A local server and client exchanging JSON over HTTP/1.1 and HTTP/2](examples/http/README.md) |
| `cargo run -p example-uic` | [An interactive component gallery with live theme controls, Rust snippets, and a mail app](examples/uic/README.md) |
| `cargo xtask web uic` | [The same gallery in your browser](docs/ui/web.md), after `rustup target add wasm32-unknown-unknown` |

Browse the [documentation](docs/index.md) and [runnable examples](examples/) for every block.

## License

[MIT](LICENSE)
