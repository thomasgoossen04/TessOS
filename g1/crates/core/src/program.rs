use std::io;
use std::path::PathBuf;

/// The path to start this program again, also after an update replaced its file. See
/// `docs/core/program.md`.
pub fn current_exe() -> io::Result<PathBuf> {
    let path = std::env::current_exe()?;
    #[cfg(target_os = "linux")]
    if let Some(replaced) = without_mark(&path)
        && !path.exists()
    {
        return Ok(replaced);
    }
    Ok(path)
}

/// The path without what Linux adds once the file a program was started from is gone.
#[cfg(target_os = "linux")]
fn without_mark(path: &std::path::Path) -> Option<PathBuf> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let path = path.as_os_str().as_bytes().strip_suffix(b" (deleted)")?;
    Some(OsStr::from_bytes(path).into())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::process::Command;

    const COPY: &str = "G1_CORE_REPLACED_PROGRAM";

    #[test]
    fn finds_the_file_that_replaced_a_running_program() {
        if let Some(copy) = std::env::var_os(COPY) {
            let copy = PathBuf::from(copy);
            assert_eq!(current_exe().expect("path"), copy);
            std::fs::remove_file(&copy).expect("remove");
            std::fs::write(&copy, "new").expect("replace");
            assert_ne!(std::env::current_exe().expect("path"), copy);
            assert_eq!(current_exe().expect("path"), copy);
            return;
        }
        let dir = std::env::temp_dir().canonicalize().expect("temp dir");
        let copy = dir.join(format!("g1-core-program-{}", std::process::id()));
        std::fs::copy(std::env::current_exe().expect("path"), &copy).expect("copy");
        let status = Command::new(&copy)
            .arg("finds_the_file_that_replaced_a_running_program")
            .env(COPY, &copy)
            .status();
        std::fs::remove_file(&copy).expect("remove");
        assert!(status.expect("run").success());
    }
}
