//! The names on the published lists, fetched at most once a day and kept for when offline.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

const FRESH: Duration = Duration::from_secs(24 * 60 * 60);

/// Downloads `url` with curl, which pacman already depends on.
pub(crate) fn fetch(url: &str) -> Result<String, String> {
    let output = std::process::Command::new("curl")
        .args(["-fsSL", "--proto", "=https", "--max-time", "20", "--", url])
        .output()
        .map_err(|e| format!("can't run curl: {e}"))?;
    if !output.status.success() {
        return Err(format!("could not download {url}"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The lines of a list that are package names; lists are plain or Markdown with a code block.
fn names(text: &str) -> impl Iterator<Item = String> {
    text.lines()
        .map(str::trim)
        .filter(|line| {
            line.starts_with(|c: char| c.is_ascii_alphanumeric())
                && line
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.+@".contains(&c))
        })
        .map(str::to_owned)
}

pub(crate) fn load(
    sources: &Path,
    cache: &Path,
    fetch: &dyn Fn(&str) -> Result<String, String>,
) -> Result<BTreeSet<String>, String> {
    let file = cache.join("listed");
    let kept = std::fs::read_to_string(&file).unwrap_or_default();
    let fresh = file
        .metadata()
        .and_then(|data| data.modified())
        .is_ok_and(|at| at.elapsed().is_ok_and(|age| age < FRESH));
    let mut listed: BTreeSet<String> = names(&kept).collect();
    if fresh {
        return Ok(listed);
    }
    let sources = std::fs::read_to_string(sources)
        .map_err(|e| format!("can't read {}: {e}", sources.display()))?;
    let (mut got, mut missed) = (BTreeSet::new(), Vec::new());
    for url in sources
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        match fetch(url) {
            Ok(text) => got.extend(names(&text)),
            Err(error) => missed.push(error),
        }
    }
    if got.is_empty() {
        return if listed.is_empty() {
            Err(format!("no list to check against. {}", missed.join(", ")))
        } else {
            Ok(listed)
        };
    }
    // A list that did not answer keeps what it said before.
    if missed.is_empty() {
        listed = got;
    } else {
        listed.extend(got);
    }
    std::fs::create_dir_all(cache).map_err(|e| e.to_string())?;
    let text = listed
        .iter()
        .map(|name| format!("{name}\n"))
        .collect::<String>();
    g1::fs::write_atomic(&file, text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(listed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_kept_for_when_the_lists_do_not_answer() {
        let dir = std::env::temp_dir().join(format!("tess-aur-list-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let sources = dir.join("sources");
        std::fs::write(&sources, "# lists\nhttps://a\nhttps://b\n").expect("sources");
        let down = |_: &str| Err("down".to_string());
        assert!(load(&sources, &dir.join("cache"), &down).is_err());
        let up = |url: &str| {
            Ok(if url == "https://a" {
                "# Affected\n```\nbad-bin\n<html>\n```\n".into()
            } else {
                "worse-git\n".into()
            })
        };
        let listed = load(&sources, &dir.join("cache"), &up).expect("fetched");
        assert_eq!(Vec::from_iter(&listed), ["bad-bin", "worse-git"]);
        // Fresh enough not to be fetched again.
        assert_eq!(load(&sources, &dir.join("cache"), &down), Ok(listed));
        std::fs::remove_dir_all(dir).expect("clean up");
    }
}
