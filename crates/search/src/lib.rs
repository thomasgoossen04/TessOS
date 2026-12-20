//! `tess-search`: pluggable Spotlight search library and widget for TessOS.
//!
//! Providers implement [`provider::Provider`] and register into [`provider::Registry`]. Built-in
//! providers cover apps, open windows, calculator, commands, files, settings pages and AI project
//! folders; custom script providers are added through `~/.config/tessos/search.conf`.

pub mod config;
pub mod match_score;
pub mod provider;
pub mod providers;

/// Ensures `shell.conf` contains a `[search]` section without touching other sections.
pub fn ensure_shell_conf_section(existing: &str) -> String {
    let has_search = existing.lines().any(|line| {
        line.trim()
            .strip_prefix('[')
            .and_then(|l| l.strip_suffix(']'))
            .is_some_and(|name| name.trim() == "search")
    });
    if has_search {
        return existing.to_owned();
    }
    let mut out = existing.trim_end().to_owned();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(
        "[search]\n\
         monitor = any\n\
         anchor = top\n\
         margin = 0 120\n\
         layer = overlay\n\
         hidden = true\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_shell_conf_section_is_idempotent() {
        let first = ensure_shell_conf_section("[bar]\nwidget = bar\n");
        assert!(first.contains("[search]"));
        assert!(first.contains("[bar]"));
        assert_eq!(ensure_shell_conf_section(&first), first);
    }
}
