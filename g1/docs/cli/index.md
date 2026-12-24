# g1-cli

`g1-cli` turns the command line into a struct you declare, with subcommands and generated help. It
does the job of `clap`'s derive without `syn`, so it adds little to a build.

```rust
use g1::cli::{Args, Commands};

/// Serve a folder over the network.
#[derive(Args)]
struct Cli {
    /// Print each request.
    #[arg(short = 'v')]
    verbose: bool,
    #[command]
    command: Command,
}

#[derive(Commands)]
enum Command {
    /// Start the server.
    Serve {
        /// Folder to serve.
        #[arg(positional)]
        root: std::path::PathBuf,
        /// Port to listen on.
        #[arg(short = 'p', default = 8080)]
        port: u16,
    },
    /// Show the server's state.
    Status,
}

let cli = Cli::try_parse(["-v", "serve", "site", "--port=80"]).expect("valid arguments");
assert!(cli.verbose);
assert!(matches!(cli.command, Command::Serve { port: 80, .. }));
```

A program calls `Cli::parse()`, which reads the process's arguments, prints the help or the error
itself and exits. `Cli::try_parse(args)` returns a `g1::cli::Error` instead, for tests and for
programs that report errors their own way. Its `args` do not include the program's name.

## Fields

A field is an option named after it (`dry_run` is `--dry-run`), and its type says how often it is
given.

| Type | Meaning |
| --- | --- |
| `bool` | a switch: `true` when given |
| `T` | required, unless it has a default |
| `Option<T>` | optional |
| `Vec<T>` | any number of times |

`T` is any type with `FromStr` whose error implements `Display`, so your own enums and newtypes
work as they are. `OsString` and `PathBuf` take arguments that are not Unicode.

The type is recognized by its written name, so `Option`, `Vec` and `bool` behind a type alias count
as a plain `T`.

`#[arg(..)]` changes a field:

| Entry | Effect |
| --- | --- |
| `positional` | the value is given without a name, in declaration order |
| `short = 'p'` | adds `-p` |
| `long = "name"` | replaces the long name |
| `default = 8080` | the value of a plain `T` when it is absent: a number, character or string, read as if typed |
| `value_name = "file"` | the placeholder in the help |

Only the last positional can be a `Vec`, and a required positional cannot follow an optional one.

## Subcommands

`#[command]` marks the field that holds them: a `Commands` enum, or `Option` of one when running
without a command is allowed. A variant is a command named after it (`AddUser` is `add-user`);
`#[cli(name = "..")]` renames it. It can be:

- a unit variant, for a command without arguments;
- a variant with named fields, which work like a struct's;
- a tuple variant holding one `Args` struct, which can have a `#[command]` of its own.

An option belongs to the command it is written after: `tool -v serve` sets the program's `-v`. A
command with subcommands takes no positionals, so a word is never both.

## The command line

- `--port 80`, `--port=80`, `-p 80`, `-p80` and `-p=80` are the same.
- Switches combine: `-vq`.
- `--` ends the options; what follows is positional.
- `-` and negative numbers are values. A value that otherwise starts with `-` is attached:
  `--pattern=-x`.
- An option that is not a `Vec` cannot be given twice.
- `--help` and `-h` print the help of the command they follow. A field with `short = 'h'` takes
  `-h` over.

## Help

Doc comments are the help: on the struct the description, on fields and variants their lines in the
lists. The list of commands shows the first paragraph. `Cli::help()` returns the text, for a program
that prints it when no command is given.

The program is called what it was started as, or what `#[cli(name = "..")]` on the struct says.

## The derives

The derives write code against `::g1::cli`. A crate that depends on `g1-cli` directly adds
`#[cli(crate = g1_cli)]` to each struct and enum.

A declaration that could not be parsed, such as two fields with one short name, is a compile error
on the field. The derives write a constant description of the command line and a conversion per
field; one non-generic parser reads that description, so each struct costs little to compile.
