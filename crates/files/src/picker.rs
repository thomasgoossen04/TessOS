//! The file picker's window for other apps: what it is asked and answers, and opening it.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use g1::ipc::Message;
use g1::uic::tr;

use crate::paths;

#[derive(Message, Debug, Clone, Copy, Default, PartialEq)]
pub enum Pick {
    #[default]
    Open,
    Folder,
    /// A name for one file.
    Save,
    /// A folder for files that have names.
    SaveAll,
}

#[derive(Message, Debug, Clone, PartialEq)]
pub struct Filter {
    pub name: String,
    pub globs: Vec<String>,
    pub mimes: Vec<String>,
}

/// Something else the program asks, such as an encoding. Without options it is a checkbox.
#[derive(Message, Debug, Clone, PartialEq)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub options: Vec<(String, String)>,
    pub value: String,
}

#[derive(Message, Debug, Clone, Default, PartialEq)]
pub struct Request {
    pub pick: Pick,
    pub title: String,
    /// What the button says, or empty.
    pub accept: String,
    pub multiple: bool,
    pub name: String,
    pub folder: String,
    pub filters: Vec<Filter>,
    pub filter: u64,
    pub choices: Vec<Choice>,
    pub files: Vec<String>,
}

#[derive(Message, Debug, Clone, Default, PartialEq)]
pub struct Answer {
    /// `file://` addresses.
    pub files: Vec<String>,
    pub filter: u64,
    pub choices: Vec<(String, String)>,
}

/// Shows the picker and waits for it. `None` when the owner cancelled.
pub fn pick_file(request: &Request) -> Result<Option<PathBuf>, String> {
    let failed = |e: std::io::Error| tr!("the file picker can't open: {err}", err = e);
    let mut window = Command::new("tess-files")
        .arg("--picker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    if let Some(mut stdin) = window.stdin.take() {
        stdin.write_all(&request.to_bytes()).map_err(failed)?;
    }
    let out = window.wait_with_output().map_err(failed)?;
    if !out.status.success() {
        return Err(tr!("the file picker stopped unexpectedly"));
    }
    let answer = Answer::from_bytes(&out.stdout).map_err(|e| e.to_string())?;
    Ok(answer.files.first().and_then(|file| paths::from_uri(file)))
}
