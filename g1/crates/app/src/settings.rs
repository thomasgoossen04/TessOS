//! A settings file that holds a plain struct as JSON.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use g1_fs::write_atomic;
use nanoserde::{DeJson, SerJson};

use crate::{Error, json, sys};

/// A struct kept in a file. Fields the file leaves out have their value in `T::default()`.
#[derive(Debug)]
pub struct Settings<T> {
    /// The settings in use. Changes reach the file on [`Settings::save`].
    pub value: T,
    path: PathBuf,
    /// The file as last read or written, and its metadata then; `None` for no file.
    text: Option<String>,
    stamp: Option<sys::Stamp>,
}

impl<T: SerJson + DeJson + Default> Settings<T> {
    /// Reads `path`. A missing file gives the defaults and is not created.
    pub fn open(path: impl Into<PathBuf>) -> Result<Settings<T>, Error> {
        let mut settings = Settings {
            value: T::default(),
            path: path.into(),
            text: None,
            stamp: None,
        };
        settings.reload()?;
        Ok(settings)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the file again if it changed, and says whether `value` was replaced by it. A file
    /// that was removed gives the defaults. A file that does not parse is an error once and
    /// leaves `value` as it was.
    pub fn reload(&mut self) -> Result<bool, Error> {
        let stamp = sys::stamp(&self.path);
        if stamp == self.stamp {
            return Ok(false);
        }
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(cause) => return Err(io_error(&self.path, cause)),
        };
        self.stamp = stamp;
        if text == self.text {
            return Ok(false);
        }
        self.text = text;
        self.value = match &self.text {
            Some(text) => parse(text).map_err(|reason| Error::Parse {
                path: self.path.clone(),
                reason,
            })?,
            None => T::default(),
        };
        Ok(true)
    }

    /// Writes `value` to the file, replacing it in one step.
    pub fn save(&mut self) -> Result<(), Error> {
        let text = json::pretty(&self.value.serialize_json());
        write_atomic(&self.path, text.as_bytes())?;
        self.stamp = sys::stamp(&self.path);
        self.text = Some(text);
        Ok(())
    }
}

/// Lays the file's fields over the defaults, so that the struct needs no attributes to allow
/// missing ones.
fn parse<T: SerJson + DeJson + Default>(text: &str) -> Result<T, String> {
    let defaults = T::default().serialize_json();
    let text = text.trim_start_matches('\u{feff}');
    let (Some(base), Some(file)) = (json::object(&defaults), json::object(text)) else {
        return Err("expected a JSON object".to_owned());
    };
    let read = |fields: &[json::Field]| {
        let merged = json::merge(&base, fields);
        T::deserialize_json(&merged).map_err(|e| format!("{:?}", e.msg))
    };
    read(&file).map_err(|reason| {
        let culprit = file
            .iter()
            .find(|field| read(std::slice::from_ref(*field)).is_err());
        match culprit {
            Some((key, _)) => format!("field {key}: {reason}"),
            None => reason,
        }
    })
}

fn io_error(path: &Path, cause: io::Error) -> Error {
    Error::Io {
        path: path.to_owned(),
        cause,
    }
}
