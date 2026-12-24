# g1-app

`g1-app` covers what a program needs to run well, on a desktop or as a service: where its files
go, a settings file, logging, signals and systemd notifications. It does the job of `dirs`, `log`
with a backend, `signal-hook` and `sd-notify`.

```rust,no_run
use g1::app::{DeJson, Notice, Paths, SerJson, Settings, Signal, Signals, log_info, log_warn, notify};
use std::time::Duration;

#[derive(SerJson, DeJson)]
#[nserde(crate = "g1::app::nanoserde")]
struct Config {
    port: u16,
}

impl Default for Config {
    fn default() -> Self {
        Config { port: 8080 }
    }
}

fn main() -> Result<(), g1::app::Error> {
    let paths = Paths::user("demo")?;
    let mut settings = Settings::<Config>::open(paths.config.join("settings.json"))?;
    let signals = Signals::listen()?;
    log_info!("listening on port {}", settings.value.port);
    notify(Notice::Ready)?;

    loop {
        let signal = signals.wait_timeout(Duration::from_secs(1));
        match settings.reload() {
            Ok(true) => log_info!("port is now {}", settings.value.port),
            Ok(false) => {}
            Err(error) => log_warn!("{error}"),
        }
        if matches!(signal, Some(Signal::Interrupt | Signal::Terminate)) {
            break;
        }
    }
    notify(Notice::Stopping)
}
```

## Paths

`Paths::user(name)` is for a program run by a person, `Paths::system(name)` for a system service.
Nothing is created until something is written.

| Field | Linux, user | Linux, system | macOS, user | Windows, user |
| --- | --- | --- | --- | --- |
| `config` | `~/.config/name` | `/etc/name` | `~/Library/Application Support/name` | `%APPDATA%\name` |
| `data` | `~/.local/share/name` | `/var/lib/name` | as `config` | `%LOCALAPPDATA%\name\data` |
| `state` | `~/.local/state/name` | `/var/lib/name` | `config/state` | `%LOCALAPPDATA%\name\state` |
| `cache` | `~/.cache/name` | `/var/cache/name` | `~/Library/Caches/name` | `%LOCALAPPDATA%\name\cache` |
| `runtime` | `$XDG_RUNTIME_DIR/name` | `/run/name` | `$TMPDIR/name` | `%LOCALAPPDATA%\name\run` |

On Linux the `XDG_*` variables move the user directories, and a unit's `ConfigurationDirectory=`,
`StateDirectory=`, `CacheDirectory=` and `RuntimeDirectory=` move the system ones. Without
`XDG_RUNTIME_DIR`, `runtime` is `run` inside `state`. The system directories of macOS are under
`/Library`, those of Windows under `%ProgramData%\name`.

## Settings

`Settings<T>` keeps a struct of your own in a JSON file. `T` derives `SerJson` and `DeJson`, with
the `nserde(crate = ..)` line shown above, and implements `Default`.

- `value` is the struct. A field the file leaves out has its value in `T::default()`, in nested
  structs too, so a new field needs no migration. Fields the struct does not have are ignored.
  A map with default entries gets them back the same way.
- `save()` writes the whole struct, indented.
- `reload()` reads the file again if it changed and returns whether `value` was replaced. It looks
  at the file's metadata only unless that changed, so calling it every second, or every frame, is
  cheap. Call it in the main loop and on `Signal::Reload`.
- A file that does not parse gives `Error::Parse`, which names the field where it can, and leaves
  `value` as it was. A program can log it and go on.

`write_atomic` is the write behind `save`, taken from [g1-fs](../fs/index.md#atomic-writes):
readers see the old file or the new one, never a part, also after a crash.

## Logging

`log_error!`, `log_warn!`, `log_info!` and `log_debug!` take the arguments of `format!` and write to
stderr as `warn: message`. When stderr is the journal of a systemd service, each line carries its
priority instead, so `journalctl -p warning` filters it.

`set_log_level` chooses how much is written; without it the `G1_LOG` variable (`error`, `warn`,
`info`, `debug`) does, and without that the level is `info`. `Level` implements `FromStr`, so it
can be a `g1::cli` option.

## Signals

`Signals::listen()` turns requests to stop or reload into `Signal` values, read with `wait`,
`wait_timeout` or `try_next`. It is called once per process.

| Signal | Linux and macOS | Windows |
| --- | --- | --- |
| `Interrupt` | `SIGINT` | Ctrl+C, Ctrl+Break |
| `Terminate` | `SIGTERM` | console closed, logoff, shutdown |
| `Reload` | `SIGHUP` | never |

While listening, the program ends itself when asked to; a second Ctrl+C ends it at once, in case it
hangs. A signal the program was started to ignore, as under `nohup`, stays ignored. A program whose
stderr is a terminal ends on `SIGHUP`, as the terminal closing sends it. On Windows these are
console events, so a program without a console receives none.

## systemd

`notify` sends what `sd_notify` sends: `Ready`, `Reloading`, `Stopping`, `Status(line)` and
`Watchdog`. Without a `NOTIFY_SOCKET`, and on macOS and Windows, it does nothing and succeeds, so
it needs no condition around it. `watchdog_interval` returns the unit's `WatchdogSec=`.

```ini
[Service]
Type=notify-reload
ExecStart=/usr/bin/demo
WatchdogSec=30
```

A service of `Type=notify-reload` is reloaded with `SIGHUP`: answer `Signal::Reload` with
`notify(Notice::Reloading)`, `settings.reload()` and `notify(Notice::Ready)`.
