//! The scale of an app's Windows, which Wine reads from `LogPixels` in the registry of its prefix.

use std::io::ErrorKind;
use std::path::Path;

use g1::uic::tr;

/// How the registry file writes the key `Control Panel\Desktop`.
const SECTION: &str = r"[Control Panel\\Desktop]";
const VALUE: &str = "\"LogPixels\"=dword:";
const UNSCALED: u32 = 96;

/// The registry `text` with `dpi`, or nothing when it stays as it is. A value that is neither
/// Windows' own nor `ours`, the one set last, is the owner's.
fn changed(text: &str, dpi: u32, ours: Option<u32>) -> Option<String> {
    if !text.starts_with("WINE REGISTRY") {
        return None;
    }
    let mut lines: Vec<&str> = text.lines().collect();
    let new = format!("{VALUE}{dpi:08x}");
    let Some(start) = lines.iter().position(|line| line.starts_with(SECTION)) else {
        return (dpi != UNSCALED).then(|| format!("{text}\n{SECTION}\n{new}\n"));
    };
    let end = lines[start + 1..]
        .iter()
        .position(|line| line.starts_with('['))
        .map_or(lines.len(), |after| start + 1 + after);
    match (start..end).find(|&at| lines[at].starts_with(VALUE)) {
        Some(at) => {
            let old = u32::from_str_radix(&lines[at][VALUE.len()..], 16).ok();
            if old == Some(dpi) || (old != Some(UNSCALED) && old != ours) {
                return None;
            }
            lines[at] = &new;
        }
        None if dpi == UNSCALED => return None,
        None => {
            // Lines with `#` describe the key and come before its values.
            let described = lines[start + 1..end]
                .iter()
                .take_while(|line| line.starts_with('#'))
                .count();
            lines.insert(start + 1 + described, &new);
        }
    }
    Some(lines.join("\n") + "\n")
}

/// Gives the Windows in `prefix` `dpi` dots per inch. Nothing may run in it, since Wine writes the
/// file when it ends. A prefix without a registry gets it the next time.
pub(crate) fn set(prefix: &Path, dpi: u32) -> Result<(), String> {
    let registry = prefix.join("pfx/user.reg");
    let text = match std::fs::read_to_string(&registry) {
        Ok(text) => text,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::InvalidData) => return Ok(()),
        Err(e) => {
            return Err(tr!(
                "can't read {path}: {error}",
                path = registry.display(),
                error = e
            ));
        }
    };
    let note = prefix.with_file_name("dpi");
    let ours = std::fs::read_to_string(&note)
        .ok()
        .and_then(|text| text.trim().parse().ok());
    if let Some(new) = changed(&text, dpi, ours) {
        for (path, text) in [(&note, dpi.to_string()), (&registry, new)] {
            g1::fs::write_atomic(path, text.as_bytes()).map_err(|e| {
                tr!(
                    "can't write {path}: {error}",
                    path = path.display(),
                    error = e
                )
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGISTRY: &str = "WINE REGISTRY Version 2\n;; All keys relative to \\\\User\n\n\
        [Control Panel\\\\Desktop] 1700000000\n#time=1da\n\"FontSmoothing\"=\"2\"\n\n\
        [Control Panel\\\\Desktop\\\\WindowMetrics] 1700000000\n\"IconSpacing\"=\"-1125\"\n";

    #[test]
    fn the_scale_goes_into_its_key() {
        let scaled = changed(REGISTRY, 120, None).expect("changed");
        let line = "#time=1da\n\"LogPixels\"=dword:00000078\n\"FontSmoothing\"";
        assert!(scaled.contains(line), "{scaled}");
        assert_eq!(changed(&scaled, 120, Some(120)), None);
        let bigger = changed(&scaled, 192, Some(120)).expect("changed");
        assert_eq!(bigger, scaled.replace("00000078", "000000c0"));
        assert_eq!(changed(REGISTRY, 96, None), None);
    }

    #[test]
    fn a_value_of_the_owner_stays() {
        let own = REGISTRY.replace("#time=1da\n", "#time=1da\n\"LogPixels\"=dword:00000090\n");
        assert_eq!(changed(&own, 120, None), None);
        assert_eq!(changed(&own, 96, Some(120)), None);
        let unscaled = own.replace("00000090", "00000060");
        assert!(changed(&unscaled, 120, None).is_some());
    }

    #[test]
    fn other_files_are_left_alone() {
        assert_eq!(changed("", 120, None), None);
        let empty = changed("WINE REGISTRY Version 2\n", 120, None).expect("changed");
        assert!(empty.ends_with("[Control Panel\\\\Desktop]\n\"LogPixels\"=dword:00000078\n"));
    }
}
