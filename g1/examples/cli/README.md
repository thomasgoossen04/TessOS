# Command line parsing

The cli block turns the command line into a struct, so a program declares its options and
subcommands once and gets parsing, error messages and help from that declaration.

- Options with defaults, positionals and a value type of your own.
- Subcommands written inline and as separate structs.
- Generated help, printed when no command is given.

Run `cargo run -p example-cli`, or pass arguments after `--`:

```text
cargo run -p example-cli -- add "buy milk" "call Sam" --priority high
cargo run -p example-cli -- -f work.txt list --all --limit 5
cargo run -p example-cli -- add --help
```

See the [cli guide](../../docs/cli/index.md).
