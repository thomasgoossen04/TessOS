//! The owner's optional Oh My Bash prompt, which `tess_ui::prompt` writes, and its interactive
//! shell startup hook.

use crate::choices::Choices;
use std::path::Path;
use tess_ui::Appearance;
use tess_ui::prompt::{MARKER, script};

const HOOK: &str = r#"if [[ $- == *i* && -r "$HOME/.config/tessos/prompt.bash" ]]; then source "$HOME/.config/tessos/prompt.bash"; fi"#;

pub(crate) fn apply(home: &Path, choices: &Choices) -> Result<(), String> {
    let config = tess_ui::prompt::file(home);
    match std::fs::read_to_string(&config) {
        Ok(text) if text.starts_with(MARKER) && !config.is_symlink() => {
            if choices.bash.is_empty() {
                return std::fs::remove_file(config)
                    .map_err(|e| format!("Could not disable the Bash prompt: {e}"));
            }
        }
        _ if choices.bash.is_empty() => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !config.is_symlink() => (),
        _ => {
            return Err(
                "Move your existing ~/.config/tessos/prompt.bash before enabling Oh My Bash."
                    .into(),
            );
        }
    }
    choices.check()?;
    let rc = home.join(".bashrc");
    let mut text = match std::fs::read_to_string(&rc) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !rc.is_symlink() => String::new(),
        Err(e) => return Err(format!("Could not read ~/.bashrc: {e}")),
    };
    let look = choices
        .bash_colors
        .then(|| Appearance::parse(&choices.theme));
    g1::fs::write_atomic(config, script(&choices.bash, look).as_bytes())
        .map_err(|e| e.to_string())?;
    if !text.lines().any(|line| line == HOOK) {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(HOOK);
        text.push('\n');
        g1::fs::write_atomic(rc, text.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::llm::{DeJson, SerJson};
    use std::fs;

    #[test]
    fn old_choices_skip_bash_and_only_known_themes_reach_the_shell() {
        let choices = Choices::new(Appearance::default());
        let json = choices.serialize_json();
        let old = format!(
            "{}}}",
            json.split(",\"bash\"").next().expect("checkpoint prefix")
        );
        assert_eq!(
            Choices::deserialize_json(&old).expect("older checkpoint"),
            choices
        );
        let mut choices = choices;
        choices.bash = "font; echo injected".into();
        assert!(choices.check().is_err());
    }

    #[test]
    fn switching_prompts_preserves_the_owners_shell_settings() {
        let home = std::env::temp_dir().join(format!("tess-bash-{}", std::process::id()));
        fs::create_dir(&home).expect("create home");
        let rc = home.join(".bashrc");
        let prompt = home.join(".config/tessos/prompt.bash");
        let mut choices = Choices::new(Appearance::default());
        apply(&home, &choices).expect("skip setup");
        assert!(!rc.exists());
        fs::write(&rc, "alias ll='ls -l'").expect("existing alias");
        for (theme, _) in tess_ui::prompt::themes() {
            choices.bash = theme.into();
            for colors in [false, true] {
                choices.bash_colors = colors;
                apply(&home, &choices).expect("apply prompt");
                let content = fs::read_to_string(&prompt).expect("generated script");
                assert!(content.contains(&format!("OSH_THEME={theme}\n")));
                assert_eq!(content.contains("38;2;"), colors);
            }
        }
        assert_eq!(
            fs::read_to_string(&rc).expect("read bashrc"),
            format!("alias ll='ls -l'\n{HOOK}\n")
        );
        choices.bash.clear();
        apply(&home, &choices).expect("disable prompt");
        assert!(!prompt.exists());
        fs::write(&prompt, "personal").expect("own script");
        apply(&home, &choices).expect("leave script alone");
        choices.bash = "font".into();
        assert!(apply(&home, &choices).is_err());
        assert_eq!(
            fs::read_to_string(prompt).expect("read personal script"),
            "personal"
        );
        fs::remove_dir_all(home).expect("remove home");
    }
}
