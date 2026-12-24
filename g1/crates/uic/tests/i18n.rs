//! The process-wide catalog, in a test binary of its own as it changes every component's text.

use g1_ui::{Cx, DrawCommand, Element, Size, Ui, View, column, label};
use g1_uic::{Catalog, pagination, set_catalog, tr, trn, untranslated};

struct Pages(usize);

impl View for Pages {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        column().child(pagination("pages", &mut self.0, 3))
    }
}

struct Word(&'static str);

impl View for Word {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        label(self.0)
    }
}

fn glyphs(view: &mut dyn View) -> Vec<u16> {
    let mut ui = Ui::new(g1_ui::Theme::default());
    let list = ui.frame(view, Size::new(800.0, 600.0), 1.0, 0.016);
    let glyph = |command: &DrawCommand| match command {
        DrawCommand::Glyph { glyph, .. } => Some(*glyph),
        _ => None,
    };
    list.commands.iter().filter_map(glyph).collect()
}

fn pagination_shows(word: &'static str) -> bool {
    let word = glyphs(&mut Word(word));
    glyphs(&mut Pages(0))
        .windows(word.len())
        .any(|run| run == word)
}

#[test]
fn the_catalog_in_use_translates_app_and_component_text() {
    assert_eq!(tr!("Save"), "Save");
    assert!(untranslated().is_empty());

    let json = r#"{
        "Prev": "Zurück",
        "menu|Open": "Öffnen",
        "Hello {name}": "Hallo {name}",
        "{n} files": {"one": "{n} Datei", "other": "{n} Dateien"}
    }"#;
    set_catalog(Catalog::parse_json("de", json).expect("valid catalog"));
    assert_eq!(tr!("Hello {name}", name = "Ada"), "Hallo Ada");
    assert_eq!(tr!(in "menu", "Open"), "Öffnen");
    assert_eq!(tr!("Open"), "Open");
    assert_eq!(trn!(1, "{n} file", "{n} files"), "1 Datei");
    assert_eq!(trn!(0, "{n} file", "{n} files"), "0 Dateien");
    assert_eq!(
        std::thread::spawn(|| tr!("Prev")).join().expect("joins"),
        "Zurück"
    );
    assert!(pagination_shows("Zurück"));
    assert_eq!(untranslated(), ["Next", "Open"]);

    set_catalog(Catalog::default());
    assert_eq!(tr!(in "menu", "Open"), "Open");
    assert!(pagination_shows("Prev"));
}
