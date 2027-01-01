//! Which parts of the sidebar are folded, kept for each series on this device.

use g1::fs::write_atomic;
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

/// A file beside the folder of the story chat: a line for each part, `+` for an open one.
const FILE: &str = "Folds.txt";

#[derive(Default)]
pub(crate) struct Folds {
    file: Option<PathBuf>,
    open: BTreeMap<String, bool>,
}

impl Folds {
    pub(crate) fn open(store: &Path, series: &str) -> Self {
        let file = store.join(series).join(FILE);
        // Without the file every part is as it is in a new series.
        let text = fs::read_to_string(&file).unwrap_or_default();
        let open = text
            .lines()
            .filter_map(|line| {
                let open = line.strip_prefix('+').map(|id| (id.to_owned(), true));
                open.or_else(|| Some((line.strip_prefix('-')?.to_owned(), false)))
            })
            .collect();
        Self {
            file: Some(file),
            open,
        }
    }

    /// Whether a part is open, or `usual` when the owner never opened or closed it.
    pub(crate) fn is_open(&self, id: &str, usual: bool) -> bool {
        self.open.get(id).copied().unwrap_or(usual)
    }

    pub(crate) fn set(&mut self, parts: &[(String, bool)]) -> io::Result<()> {
        if parts
            .iter()
            .all(|(id, open)| self.open.get(id) == Some(open))
        {
            return Ok(());
        }
        self.open.extend(parts.iter().cloned());
        let Some(file) = &self.file else {
            return Ok(());
        };
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let text = self
            .open
            .iter()
            .map(|(id, open)| format!("{}{id}\n", if *open { '+' } else { '-' }))
            .collect::<String>();
        write_atomic(file, text.as_bytes()).map_err(io::Error::other)
    }
}
