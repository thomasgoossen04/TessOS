# Running as a program or service

The app block gives a program its directories, a settings file, logging, signals and systemd
notifications, without platform code of your own.

- Finding the user's configuration directory.
- A settings struct saved as JSON and picked up again when the file changes.
- Log lines on stderr.
- Stopping cleanly on Ctrl+C or `SIGTERM`.

Run `cargo run -p example-app`. It greets five times, changes its own settings file after the
second greeting, and exits. Set `G1_LOG=warn` to silence the greetings.

See the [app guide](../../docs/app/index.md).
