//! The models in the store and the links apps reach them through.

use std::os::unix::fs::symlink;
use std::path::Path;

/// A model's name is one visible path component; names with a leading dot are the store's own.
fn valid(name: &str) -> Result<(), String> {
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\0', '\n']) {
        return Err(format!("`{name}` can't name a model."));
    }
    Ok(())
}

fn size(path: &Path) -> u64 {
    let Ok(data) = path.symlink_metadata() else {
        return 0;
    };
    if !data.is_dir() {
        return data.len();
    }
    std::fs::read_dir(path).map_or(0, |entries| {
        entries.flatten().map(|entry| size(&entry.path())).sum()
    })
}

/// Every model and its size in bytes.
pub(crate) fn list(store: &Path) -> Result<Vec<(String, u64)>, String> {
    let mut models = Vec::new();
    for entry in std::fs::read_dir(store).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with('.') {
            models.push((name, size(&entry.path())));
        }
    }
    models.sort();
    Ok(models)
}

pub(crate) fn link(store: &Path, name: &str, path: &Path) -> Result<(), String> {
    valid(name)?;
    let model = store.join(name);
    if !model.exists() {
        return Err(format!("The store has no model `{name}`."));
    }
    if path.symlink_metadata().is_ok() {
        return Err(format!(
            "{} is already there. Remove it, or add it to the store.",
            path.display()
        ));
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    symlink(model, path).map_err(|e| e.to_string())
}

/// Copies before it removes: the store is another subvolume or drive, so a rename can't cross.
pub(crate) fn add(
    store: &Path,
    source: &Path,
    name: Option<&str>,
    run: &dyn Fn(&[&str]) -> Result<String, String>,
) -> Result<(), String> {
    let data = source
        .symlink_metadata()
        .map_err(|e| format!("can't read {}: {e}", source.display()))?;
    if data.is_symlink() {
        return Err("That is a link already. Add the file or folder it points to.".into());
    }
    let source = source.canonicalize().map_err(|e| e.to_string())?;
    let real = store.canonicalize().map_err(|e| e.to_string())?;
    if source.starts_with(&real) || real.starts_with(&source) {
        return Err("Choose a model outside the store.".into());
    }
    let name = name
        .or_else(|| source.file_name().and_then(|n| n.to_str()))
        .ok_or("Give the model a name.")?;
    valid(name)?;
    let model = store.join(name);
    if model.symlink_metadata().is_ok() {
        return Err(format!(
            "The store already has `{name}`. To use that copy, remove {} and run \
             `tess-models link`.",
            source.display()
        ));
    }
    let partial = store.join(format!(".{name}.partial"));
    let text = |path: &Path| {
        path.to_str()
            .map(str::to_owned)
            .ok_or("The path isn't valid UTF-8.")
    };
    let copied = run(&[
        "cp",
        "-a",
        "--reflink=auto",
        "--",
        &text(&source)?,
        &text(&partial)?,
    ])
    .and_then(|_| std::fs::rename(&partial, &model).map_err(|e| e.to_string()));
    if let Err(error) = copied {
        let _ = std::fs::remove_dir_all(&partial).or_else(|_| std::fs::remove_file(&partial));
        return Err(error);
    }
    let removed = if data.is_dir() {
        std::fs::remove_dir_all(&source)
    } else {
        std::fs::remove_file(&source)
    };
    removed.and_then(|()| symlink(&model, &source)).map_err(|e| {
        format!(
            "The model is in the store as `{name}`, but {} could not be replaced by a link: {e}",
            source.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_apps_share_one_added_model() {
        let dir = std::env::temp_dir().join(format!("tess-models-add-{}", std::process::id()));
        let (store, app) = (dir.join("store"), dir.join("first/model.gguf"));
        std::fs::create_dir_all(&store).expect("store");
        std::fs::create_dir_all(dir.join("first")).expect("app");
        std::fs::write(&app, "weights").expect("model");
        add(&store, &app, None, &crate::run).expect("add");
        let second = dir.join("second/named.gguf");
        link(&store, "model.gguf", &second).expect("link");
        for path in [&app, &second] {
            assert!(path.symlink_metadata().expect("link").is_symlink());
            assert_eq!(std::fs::read_to_string(path).expect("read"), "weights");
        }
        assert_eq!(list(&store).expect("list"), [("model.gguf".to_string(), 7)]);
        assert!(add(&store, &app, None, &crate::run).is_err());
        assert!(link(&store, "model.gguf", &second).is_err());
        assert!(link(&store, "../first", &dir.join("third")).is_err());
        std::fs::remove_dir_all(dir).expect("clean up");
    }
}
