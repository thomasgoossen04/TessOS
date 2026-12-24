//! The native messaging host: sends the extension the theme at the start and when it changes, until
//! Firefox closes stdin. A message is its length as a `u32` in the byte order of the computer and then
//! JSON.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use g1::fs::Watcher;
use tess_plugins::Owner;
use tess_ui::Appearance;

use crate::{profiles, theme};

/// The id of the plugin.
const PLUGIN: &str = "firefox";

fn send(out: &mut impl Write, json: &str) -> io::Result<()> {
    let length = u32::try_from(json.len()).map_err(io::Error::other)?;
    out.write_all(&length.to_ne_bytes())?;
    out.write_all(json.as_bytes())?;
    out.flush()
}

pub(crate) fn run(home: &Path, profiles: &[PathBuf]) -> io::Result<()> {
    std::thread::spawn(|| {
        let _ = io::copy(&mut io::stdin().lock().by_ref(), &mut io::sink());
        std::process::exit(0);
    });
    // It holds both the theme and the list of plugins that are on.
    let folder = home.join(".config/tessos");
    std::fs::create_dir_all(&folder)?;
    let mut watcher = Watcher::new(&folder).map_err(io::Error::other)?;
    let owner = Owner::new(home);
    let mut sent = None;
    loop {
        let on = owner.enabled().iter().any(|id| id == PLUGIN);
        let look = on.then(Appearance::load);
        if sent != Some(look) {
            // Firefox may have made a profile since the plugin wrote to them. The colors don't
            // depend on it.
            if let Some(look) = look {
                let _ = profiles::install(profiles, look);
            }
            send(&mut io::stdout().lock(), &theme::message(look))?;
            sent = Some(look);
        }
        watcher.wait().map_err(io::Error::other)?;
        // A change of theme writes several files.
        while watcher
            .wait_timeout(Duration::from_millis(50))
            .map_err(io::Error::other)?
            .is_some()
        {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_start_with_their_length() {
        let mut out = Vec::new();
        send(&mut out, "{\"theme\":null}").expect("a buffer");
        assert_eq!(out[..4], 14_u32.to_ne_bytes());
        assert_eq!(out[4..], *b"{\"theme\":null}");
    }
}
