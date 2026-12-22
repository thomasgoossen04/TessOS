//! Whether the owner is playing a game, so that the model gives the graphics card back: a game
//! Steam started, one started with `gamemoderun`, or the flag file `tess-strata --games on` writes.

use std::path::{Path, PathBuf};

/// The flag file in the owner's runtime folder, which is emptied at each start.
pub fn flag(uid: u32) -> PathBuf {
    PathBuf::from(format!("/run/user/{uid}/tessos-games"))
}

/// Sets or clears the flag.
pub fn set(flag: &Path, on: bool) -> Result<(), String> {
    let done = if on {
        std::fs::write(flag, "")
    } else {
        match std::fs::remove_file(flag) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            done => done,
        }
    };
    done.map_err(|e| format!("can't change {}: {e}", flag.display()))
}

/// Whether the flag is set or a game runs among the processes this user can read.
pub fn playing(flag: &Path) -> bool {
    if flag.exists() {
        return true;
    }
    let Ok(processes) = std::fs::read_dir("/proc") else {
        return false;
    };
    processes
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
        })
        .any(|entry| std::fs::read(entry.path().join("environ")).is_ok_and(|env| a_game(&env)))
}

/// Steam sets `SteamGameId` for the games it starts, never for itself, and `gamemoderun` preloads
/// its library. `tess-proton` runs every Windows program as Steam would, and marks the ones that are no
/// games with `TESSOS_NO_GAME`.
fn a_game(environ: &[u8]) -> bool {
    let marked = |var: &[u8]| var.starts_with(b"TESSOS_NO_GAME=");
    if environ.split(|&b| b == 0).any(marked) {
        return false;
    }
    environ.split(|&b| b == 0).any(|var| {
        let var = String::from_utf8_lossy(var);
        match var.split_once('=') {
            Some(("SteamGameId", id)) => !id.is_empty() && id != "0",
            Some(("LD_PRELOAD", libraries)) => libraries.contains("libgamemodeauto"),
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_game_by_its_environment() {
        assert!(a_game(b"HOME=/home/a\0SteamGameId=1091500\0"));
        assert!(a_game(b"LD_PRELOAD=/usr/$LIB/libgamemodeauto.so.0\0"));
        assert!(!a_game(b"SteamGameId=0\0SteamGameId=\0"));
        assert!(!a_game(b"STEAM_RUNTIME=1\0LD_PRELOAD=libmangohud.so\0"));
        assert!(!a_game(b"SteamGameId=notes\0TESSOS_NO_GAME=1\0"));
        assert!(!a_game(b""));
    }

    #[test]
    fn the_flag_alone_says_so() {
        let dir = std::env::temp_dir().join(format!("tess-strata-games-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let flag = dir.join("tessos-games");
        set(&flag, true).expect("on");
        assert!(playing(&flag));
        set(&flag, false).expect("off");
        set(&flag, false).expect("off twice");
        assert!(!flag.exists());
        std::fs::remove_dir_all(&dir).expect("clean");
        assert_eq!(super::flag(1000), Path::new("/run/user/1000/tessos-games"));
    }
}
