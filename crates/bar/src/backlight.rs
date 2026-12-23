//! The brightness of a built-in screen, through `brightnessctl`, which asks logind and so needs no
//! password. Monitors on a cable have no backlight here.

use std::process::Command;

fn brightnessctl(args: &[&str]) -> Result<String, String> {
    let output = Command::new("brightnessctl")
        .args(["-m", "-c", "backlight"])
        .args(args)
        .output()
        .map_err(|e| format!("can't run brightnessctl: {e}"))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(format!("The brightness didn't change. {said}"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The percentage in `intel_backlight,backlight,32,40%,80`.
fn parse(output: &str) -> Option<u32> {
    let line = output.lines().next()?;
    line.split(',').nth(3)?.strip_suffix('%')?.parse().ok()
}

/// The brightness in percent, or `None` without a backlight. Blocks, so apps call it off their UI
/// thread.
pub fn read() -> Option<u32> {
    parse(&brightnessctl(&["info"]).ok()?)
}

/// Sets the brightness, at least 1% so that the screen stays readable.
pub fn set(percent: u32) -> Result<(), String> {
    brightnessctl(&["set", &format!("{}%", percent.clamp(1, 100))]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_percentage() {
        assert_eq!(parse("intel_backlight,backlight,32,40%,80\n"), Some(40));
        assert_eq!(parse(""), None);
    }
}
