//! Starting an AppImage.

use std::fs::{self, File, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use g1::uic::tr;

use crate::library::Library;

/// A program that fails sooner than this never worked. Later, its exit code says nothing: many
/// programs end with an error when they are closed.
const TOO_SOON: Duration = Duration::from_secs(3);

/// Lets the file run, which a download can't.
pub(crate) fn allow(file: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| {
        tr!(
            "can't make {path} executable: {error}",
            path = file.display(),
            error = e
        )
    };
    let mode = fs::metadata(file).map_err(failed)?.permissions().mode();
    if mode & 0o100 == 0 {
        fs::set_permissions(file, Permissions::from_mode(mode | 0o100)).map_err(failed)?;
    }
    Ok(())
}

/// Starts the program and watches whether it stays. It goes on without this process.
pub(crate) fn start(file: &Path, library: &Library) -> Result<(), String> {
    allow(file)?;
    let path = library.log();
    let log = path
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| File::create(&path))
        .and_then(|log| Ok((log.try_clone()?, log)))
        .map_err(|e| {
            tr!(
                "can't write {path}: {error}",
                path = path.display(),
                error = e
            )
        })?;
    let mut child = Command::new(file)
        .current_dir(&library.home)
        .stdin(Stdio::null())
        .stdout(log.0)
        .stderr(log.1)
        .process_group(0)
        .spawn()
        .map_err(|e| tr!("It could not be started: {error}", error = e))?;
    let started = Instant::now();
    while started.elapsed() < TOO_SOON {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) if status.success() => return Ok(()),
            Some(_) => {
                let log = fs::read(&path).unwrap_or_default();
                return Err(why(&String::from_utf8_lossy(&log)));
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    Ok(())
}

/// The end of what the program printed.
fn why(log: &str) -> String {
    let lines: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
    let end = lines[lines.len().saturating_sub(4)..].join("\n");
    let end: String = end.chars().take(600).collect();
    if end.is_empty() {
        tr!("It closed right after it started, without saying why.")
    } else {
        tr!("It closed right after it started:\n{end}", end = end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_fails_says_why() {
        let home = std::env::temp_dir().join(format!("tess-appimage-run-{}", std::process::id()));
        fs::create_dir_all(&home).expect("scratch");
        let library = Library::at(&home);
        // A link, as a file this process just wrote can be busy while another test forks.
        let program = |name: &str| {
            let link = home.join(name);
            std::os::unix::fs::symlink(Path::new("/usr/bin").join(name), &link).expect("link");
            link
        };
        assert_eq!(start(&program("true"), &library), Ok(()));
        let error = start(&program("false"), &library).expect_err("it failed");
        assert!(error.contains("without saying why"), "{error}");
        assert!(why("a\n\nb\n").ends_with(":\na\nb"));
        fs::remove_dir_all(home).expect("remove scratch");
    }
}
