//! Runs the program on this repository.

use std::path::Path;
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_g1"))
        .args(args)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")))
        .output()
        .expect("the program runs")
}

fn answer(args: &[&str]) -> String {
    let output = run(args);
    let text = String::from_utf8(output.stdout).expect("the answer is text");
    assert!(output.status.success(), "{args:?} failed");
    text
}

#[test]
fn an_item_is_shown_without_its_private_parts() {
    let text = answer(&["docs", "ui::TextField"]);
    assert!(text.starts_with("g1::ui::TextField (struct) crates/ui/src/controls.rs:"));
    assert!(text.contains("    pub text: String,"));
    assert!(text.contains("fn cursor(&self) -> usize;"));
    assert!(text.contains("// and private fields"));
    assert!(!text.contains("anchor"));
}

#[test]
fn a_block_lists_its_items_and_guides() {
    let text = answer(&["docs", "fs"]);
    assert!(text.contains("features = [\"fs\"]"));
    assert!(text.contains("g1 docs fs/index"));
    assert!(text.contains("fn walk(root: impl Into<PathBuf>) -> Walk"));
}

#[test]
fn error_enums_and_re_exports_are_found() {
    assert!(answer(&["docs", "http::Error"]).contains("InvalidUrl { detail: String }"));
    assert!(answer(&["docs", "ui::WindowOptions"]).contains("crates/gpu/"));
}

#[test]
fn source_is_one_item() {
    let text = answer(&["src", "ui::TextField::new"]);
    assert!(text.contains("in impl TextField"));
    assert!(text.contains("pub fn new("));
    assert!(!text.contains("fn cursor"));
}

#[test]
fn searching_for_another_crate_finds_what_replaces_it() {
    for (name, skill) in [
        ("clap", "g1-cli"),
        ("walkdir", "g1-fs"),
        ("rayon", "g1-core"),
    ] {
        assert!(answer(&["search", name]).contains(skill), "{name}");
    }
}

#[test]
fn examples_show_the_code_around_a_use() {
    let text = answer(&["example", "fs::Watcher"]);
    assert!(text.starts_with("examples/fs/src/main.rs:"));
    assert!(text.contains("Watcher::new("));
}

#[test]
fn a_wrong_name_gets_suggestions() {
    let output = run(&["docs", "ui::TextFeild"]);
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(text.contains("  ui::TextField\n"), "{text}");
}

#[test]
fn the_session_skill_lists_every_command_and_block() {
    let text = answer(&["skill"]);
    assert!(text.starts_with("---\nname: g1\n"));
    for part in [
        "g1 docs",
        "g1 search",
        "g1 example",
        "g1 src",
        "g1 skill",
        "- `store`:",
    ] {
        assert!(text.contains(part), "{part}");
    }
    assert!(!text.contains("{blocks}") && !text.contains("{note}"));
    assert!(answer(&["skill", "ui"]).contains("name: g1-ui"));
}
