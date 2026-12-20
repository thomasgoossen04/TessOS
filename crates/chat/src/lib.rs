//! `tess-chat`: the Tess AI widget (`Super+T`) library and helpers.

pub mod history;

/// Ensures `shell.conf` contains a persistent `[tess]` section without touching other sections.
pub fn ensure_shell_conf_section(existing: &str) -> String {
    let has_tess = existing.lines().any(|line| {
        line.trim()
            .strip_prefix('[')
            .and_then(|l| l.strip_suffix(']'))
            .is_some_and(|name| name.trim() == "tess")
    });
    if has_tess {
        return existing.to_owned();
    }
    let mut out = existing.trim_end().to_owned();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(
        "[tess]\n\
         widget = chat\n\
         monitor = any\n\
         anchor = top\n\
         margin = 0 120\n\
         layer = overlay\n\
         hidden = true\n\
         persistent = true\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_shell_conf_section_is_idempotent() {
        let first = ensure_shell_conf_section("[search]\nhidden = true\n");
        assert!(first.contains("[tess]"));
        assert!(first.contains("widget = chat"));
        assert!(first.contains("persistent = true"));
        assert_eq!(ensure_shell_conf_section(&first), first);
    }
}
