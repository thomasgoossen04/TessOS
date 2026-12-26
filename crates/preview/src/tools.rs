//! Runs the programs that read what Rust code here doesn't, with limits on their time and output.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The longest a program may take.
const PATIENCE: Duration = Duration::from_secs(12);

/// What a program reads.
pub(crate) enum Input<'a> {
    Nothing,
    /// A file it can't know the name of, so that no part of the name is read as an instruction.
    File(&'a Path),
    Bytes(Vec<u8>),
}

/// Waits for `child` until [`PATIENCE`] after `start`; whether it ended well.
fn end(child: &mut Child, start: Instant) -> bool {
    while start.elapsed() < PATIENCE {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => std::thread::sleep(Duration::from_millis(3)),
            Err(_) => break,
        }
    }
    drop(child.kill());
    drop(child.wait());
    false
}

/// What a program prints, unless it fails, takes too long or prints more than `limit` bytes.
pub(crate) fn run(command: &mut Command, input: Input, limit: usize) -> Option<Vec<u8>> {
    let start = Instant::now();
    command.stdout(Stdio::piped()).stderr(Stdio::null());
    let bytes = match input {
        Input::Nothing => {
            command.stdin(Stdio::null());
            None
        }
        Input::File(path) => {
            command.stdin(File::open(path).ok()?);
            None
        }
        Input::Bytes(bytes) => {
            command.stdin(Stdio::piped());
            Some(bytes)
        }
    };
    let mut child = command.spawn().ok()?;
    if let (Some(bytes), Some(mut to)) = (bytes, child.stdin.take()) {
        std::thread::spawn(move || to.write_all(&bytes));
    }
    let out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut read = Vec::new();
        let done = out.take(limit as u64 + 1).read_to_end(&mut read);
        done.is_ok().then_some(read)
    });
    let ended = end(&mut child, start);
    let read = reader.join().ok().flatten()?;
    (ended && read.len() <= limit).then_some(read)
}

/// A file as FFmpeg takes it, whatever its name looks like.
pub(crate) fn file_url(path: &Path) -> std::ffi::OsString {
    let mut url = std::ffi::OsString::from("file:");
    url.push(path);
    url
}

/// One file out of an archive.
pub(crate) fn unpack(archive: &Path, member: &str, limit: usize) -> Option<Vec<u8>> {
    // It takes patterns, in which these mean something else.
    let mut pattern = String::new();
    for c in member.chars() {
        if "*?[]\\".contains(c) {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    let mut command = Command::new("bsdtar");
    command.arg("-xOf").arg("-").arg("--").arg(pattern);
    run(&mut command, Input::File(archive), limit)
}

/// The names of the files in an archive.
pub(crate) fn members(archive: &Path) -> Option<Vec<String>> {
    let mut command = Command::new("bsdtar");
    command.args([OsStr::new("-tf"), OsStr::new("-")]);
    let names = run(&mut command, Input::File(archive), 16 << 20)?;
    let names = String::from_utf8_lossy(&names);
    Some(names.lines().map(str::to_owned).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_held_to_its_limits() {
        let cat = |limit| {
            let input = Input::Bytes(b"hello".to_vec());
            run(&mut Command::new("cat"), input, limit)
        };
        assert_eq!(cat(5), Some(b"hello".to_vec()));
        assert_eq!(cat(4), None);
        assert_eq!(run(&mut Command::new("false"), Input::Nothing, 9), None);
        let mut endless = Command::new("yes");
        assert_eq!(run(&mut endless, Input::Nothing, 1000), None);
    }
}
