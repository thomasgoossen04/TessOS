//! The window without a display: clicks and keys go in, and the files on disk show what they did.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use g1::ui::{
    Cx, DropAction, Element, ElementId, FilesDropped, FilesOver, ImageRenderer, InputEvent, Key,
    MouseButton, Point, Rect, Size, Theme, Ui, View,
};
use g1::uic::ThemePreset;
use tess_ui::Appearance;

use super::archive::Then;
use super::dialogs::Dialog;
use super::menu::Menu;
use super::{Act, Files, Running, Where, list};
use crate::archive::Secret;
use crate::ops::{self, Op, Progress};
use crate::paths;
use crate::pick::{Filter, Pick, Request};
use crate::settings::Settings;

const SIZE: Size = Size::new(1100.0, 720.0);

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("tess-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Holiday/Rome")).expect("a folder");
        for (name, text) in [("a.txt", "one"), ("b.txt", "two"), ("notes.md", "three")] {
            fs::write(dir.join(name), text).expect("a file");
        }
        fs::write(dir.join(".secret"), "").expect("a file");
        Dir(dir)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Window {
    ui: Ui,
    app: Files,
    zoom: f32,
}

/// Tells how much the theme magnifies the window.
struct Probe<'a>(&'a mut Files, &'a mut f32);

impl View for Probe<'_> {
    fn render(&mut self, cx: &mut Cx) -> Element {
        *self.1 = cx.zoom();
        self.0.render(cx)
    }
}

impl Window {
    fn open(dir: &Path, request: Option<Request>) -> Window {
        let mut app = Files::new(dir, Vec::new(), request);
        app.settings = Settings::default();
        app.look = Appearance::default();
        app.meaning.on = false;
        let mut window = Window {
            ui: Ui::new(Theme::dark()),
            app,
            zoom: 1.0,
        };
        window.until(|app| !app.here().loading);
        window
    }

    fn desktop(dir: &Path) -> Window {
        let mut window = Window::open(dir, None);
        let mut app = Files::desktop(dir);
        app.look = Appearance::default();
        app.desk = Some(Default::default());
        window.app = app;
        window.until(|app| !app.here().loading);
        window
    }

    fn frame(&mut self) {
        self.ui.frame(
            &mut Probe(&mut self.app, &mut self.zoom),
            SIZE,
            1.0,
            1.0 / 60.0,
        );
    }

    fn until(&mut self, done: impl Fn(&Files) -> bool) {
        for _ in 0..500 {
            self.frame();
            if done(&self.app) {
                // One to show it and one to know where it is.
                self.frame();
                self.frame();
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("it never happened");
    }

    fn act(&mut self, act: Act) {
        self.app.acts.push(act);
        self.frame();
        self.frame();
    }

    fn rect(&self, id: ElementId) -> Rect {
        self.ui.rect_of(id).expect("it is on screen")
    }

    fn point(&mut self, id: ElementId) -> Point {
        let rect = self.rect(id);
        Point::new(rect.x + rect.width * 0.4, rect.y + rect.height * 0.5)
    }

    fn move_to(&mut self, at: Point) {
        let at = Point::new(at.x * self.zoom, at.y * self.zoom);
        self.mouse(InputEvent::MouseMoved(at));
    }

    fn mouse(&mut self, event: InputEvent) {
        self.ui.push_event(event);
        self.frame();
    }

    fn press(&mut self, at: Point) {
        self.move_to(at);
        self.mouse(InputEvent::MouseDown(MouseButton::Left));
    }

    fn click(&mut self, id: impl Into<ElementId>) {
        let at = self.point(id.into());
        self.press(at);
        self.mouse(InputEvent::MouseUp(MouseButton::Left));
        self.frame();
    }

    fn file(&self, name: &str) -> ElementId {
        let found = self.app.here().shown.iter().find(|e| e.name == name);
        list::item_id(found.expect("it is listed"))
    }

    fn drag(&mut self, from: Point, to: Point) {
        self.press(from);
        self.move_to(Point::new(from.x + 12.0, from.y));
        self.move_to(to);
        self.frame();
        self.mouse(InputEvent::MouseUp(MouseButton::Left));
        self.frame();
    }

    fn key(&mut self, key: Key) {
        self.ui
            .push_event(InputEvent::KeyDown { key, repeat: false });
        self.ui.push_event(InputEvent::KeyUp(key));
        self.frame();
        self.frame();
    }

    fn hold(&mut self, key: Key) {
        self.ui
            .push_event(InputEvent::KeyDown { key, repeat: false });
        self.frame();
    }

    fn release(&mut self, key: Key) {
        self.mouse(InputEvent::KeyUp(key));
    }

    fn with(&mut self, held: Key, key: Key) {
        self.hold(held);
        self.key(key);
        self.release(held);
    }

    fn text(&mut self, text: &str) {
        self.ui.push_event(InputEvent::Text(text.into()));
        self.frame();
        self.frame();
    }

    fn selected(&self) -> Vec<String> {
        self.app.here().chosen().map(|e| e.name.clone()).collect()
    }
}

#[test]
fn draws_everything_in_every_theme() {
    let dir = Dir::new("themes");
    for preset in ThemePreset::ALL {
        let mut window = Window::open(&dir.0, None);
        window.app.look = Appearance {
            preset,
            ..Default::default()
        };
        window.app.settings.preview = true;
        window.app.add_tab(dir.at("Holiday"));
        window.app.show_tab(0);
        for grid in [false, true] {
            window.app.settings.grid = grid;
            window.until(|app| !app.here().loading);
            window.app.point_at(1, false);
            window.frame();
            window.frame();
        }
        let path = dir.at("a.txt");
        for menu in [
            Menu::Files,
            Menu::Folder,
            Menu::Place(dir.0.clone()),
            Menu::TrashCan,
            Menu::Sort,
        ] {
            window.act(Act::Menu(menu));
            assert!(window.ui.rect_of("files-menu").is_some());
            window.app.menu = None;
        }
        for act in [
            Act::Rename,
            Act::NewFolder,
            Act::NewFile,
            Act::Compress,
            Act::Delete,
            Act::EmptyTrash,
            Act::Connect,
            Act::Meaning,
            Act::OpenWith(path.clone()),
            Act::Properties(path.clone()),
        ] {
            window.act(act);
            window.until(|app| app.dialog.is_some());
            assert!(window.ui.rect_of("files-dialog").is_some());
            window.app.dialog = None;
        }
    }
}

#[test]
fn folders_open_and_lead_back() {
    let dir = Dir::new("open");
    let mut window = Window::open(&dir.0, None);
    let names: Vec<&str> = window
        .app
        .here()
        .shown
        .iter()
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(names, ["Holiday", "a.txt", "b.txt", "notes.md"]);
    let holiday = window.file("Holiday");
    window.click(holiday);
    window.click(holiday);
    window.until(|app| !app.here().loading);
    assert_eq!(window.app.here().folder(), Some(&*dir.at("Holiday")));
    window.click("files-back");
    window.until(|app| !app.here().loading);
    assert_eq!(window.app.here().folder(), Some(&*dir.0));
    assert_eq!(window.selected(), ["Holiday"]);
}

#[test]
fn the_keys_choose_files() {
    let dir = Dir::new("keys");
    let mut window = Window::open(&dir.0, None);
    window.key(Key::Down);
    window.key(Key::Down);
    assert_eq!(window.selected(), ["a.txt"]);
    window.with(Key::Shift, Key::Down);
    assert_eq!(window.selected(), ["a.txt", "b.txt"]);
    window.text("no");
    assert_eq!(window.selected(), ["notes.md"]);
    window.with(Key::Ctrl, Key::A);
    assert_eq!(window.selected().len(), 4);
    window.with(Key::Ctrl, Key::I);
    assert!(window.selected().is_empty());
}

#[test]
fn a_new_name_is_typed_and_undone() {
    let dir = Dir::new("rename");
    let mut window = Window::open(&dir.0, None);
    let file = window.file("a.txt");
    window.click(file);
    window.key(Key::F2);
    window.text("first");
    window.key(Key::Enter);
    window.until(|app| app.here().shown.iter().any(|e| e.name == "first.txt"));
    assert_eq!(fs::read(dir.at("first.txt")).expect("the file"), b"one");
    window.with(Key::Ctrl, Key::Z);
    window.until(|app| app.here().shown.iter().any(|e| e.name == "a.txt"));
}

#[test]
fn files_are_dragged_into_folders() {
    let dir = Dir::new("drag");
    let mut window = Window::open(&dir.0, None);
    let file = window.file("a.txt");
    window.click(file);
    window.hold(Key::Ctrl);
    let other = window.file("b.txt");
    window.click(other);
    window.release(Key::Ctrl);
    assert_eq!(window.selected(), ["a.txt", "b.txt"]);
    let folder = window.file("Holiday");
    let (from, to) = (window.point(file), window.point(folder));
    window.drag(from, to);
    window.until(|app| app.here().shown.len() == 2);
    assert!(dir.at("Holiday/a.txt").exists() && dir.at("Holiday/b.txt").exists());
    assert!(!dir.at("a.txt").exists());
}

impl Window {
    /// Files of another program, or of this one once the system has them, over `at`.
    fn files_over(&mut self, at: Point, can_move: bool) {
        let at = Point::new(at.x * self.zoom, at.y * self.zoom);
        self.ui.push_event(InputEvent::FilesOver(FilesOver {
            at,
            can_copy: true,
            can_move,
        }));
        self.frame();
        self.frame();
    }

    fn files_dropped(&mut self, files: &[PathBuf], action: DropAction) {
        let uris = files.iter().map(|f| format!("{}\r\n", paths::uri(f)));
        self.ui.push_event(InputEvent::FilesDropped(FilesDropped {
            uri_list: uris.collect(),
            action,
        }));
        self.frame();
        self.frame();
    }
}

#[test]
fn files_of_another_window_are_taken_by_the_list_and_its_folders() {
    let (dir, other) = (Dir::new("taken"), Dir::new("taken-from"));
    for name in ["x.txt", "y.txt"] {
        fs::write(other.at(name), name).expect("a file");
    }
    let mut window = Window::open(&dir.0, None);
    let area = window.rect(ElementId::new(list::SCROLL));
    let empty = Point::new(area.x + 200.0, area.bottom() - 30.0);
    window.files_over(empty, true);
    assert_eq!(window.ui.accepted_files(), Some(DropAction::Move));
    window.hold(Key::Ctrl);
    assert_eq!(window.ui.accepted_files(), Some(DropAction::Copy));
    window.release(Key::Ctrl);
    window.files_dropped(&[other.at("x.txt")], DropAction::Move);
    window.until(|app| app.here().shown.iter().any(|e| e.name == "x.txt"));
    assert!(dir.at("x.txt").exists() && !other.at("x.txt").exists());
    // What can't be moved is copied, here into a folder.
    let folder = window.file("Holiday");
    let at = window.point(folder);
    window.files_over(at, false);
    assert_eq!(window.ui.accepted_files(), Some(DropAction::Copy));
    window.files_dropped(&[other.at("y.txt")], DropAction::Copy);
    window.until(|app| app.running.is_empty() && dir.at("Holiday/y.txt").exists());
    assert!(other.at("y.txt").exists());
    // Nothing is taken once they are gone, or where nothing can be.
    window.ui.push_event(InputEvent::FilesLeft);
    window.frame();
    assert_eq!(window.ui.accepted_files(), None);
    window.files_over(Point::new(area.x + 200.0, 5.0), true);
    assert_eq!(window.ui.accepted_files(), None);
}

#[test]
fn files_the_system_carries_come_back_into_a_folder() {
    let dir = Dir::new("carried");
    let mut window = Window::open(&dir.0, None);
    let (file, folder) = (window.file("a.txt"), window.file("Holiday"));
    let (from, to) = (window.point(file), window.point(folder));
    window.press(from);
    window.move_to(Point::new(from.x + 12.0, from.y));
    let drag = window.ui.take_drag_out().expect("the system is asked");
    assert_eq!(
        drag.uri_list,
        format!("{}\r\n", paths::uri(&dir.at("a.txt")))
    );
    assert!(drag.icon.is_some() && drag.can_move);
    window.ui.push_event(InputEvent::DragOutStarted);
    // Beside the folders is where the file is already.
    let area = window.rect(ElementId::new(list::SCROLL));
    window.files_over(Point::new(from.x, area.bottom() - 30.0), true);
    assert_eq!(window.ui.accepted_files(), None);
    window.files_over(to, true);
    assert_eq!(window.ui.accepted_files(), Some(DropAction::Move));
    // The button comes up before the list of files arrives.
    window.mouse(InputEvent::DragOutEnded);
    window.files_dropped(&[dir.at("a.txt")], DropAction::Move);
    window.until(|app| app.here().shown.len() == 3);
    assert!(dir.at("Holiday/a.txt").exists());
    // One that ends elsewhere leaves nothing held.
    let file = window.file("b.txt");
    let from = window.point(file);
    window.press(from);
    window.move_to(Point::new(from.x + 12.0, from.y));
    window.ui.push_event(InputEvent::DragOutStarted);
    window.frame();
    window.mouse(InputEvent::DragOutEnded);
    assert!(window.app.drag.is_none() && dir.at("b.txt").exists());
}

#[test]
fn icons_the_system_carries_are_moved_on_the_desktop() {
    let dir = Dir::new("desktop-carried");
    let other = Dir::new("desktop-other");
    let mut window = Window::desktop(&dir.0);
    let file = window.file("a.txt");
    let (before, from) = (window.rect(file), window.point(file));
    window.press(from);
    window.move_to(Point::new(from.x + 12.0, from.y));
    window.ui.push_event(InputEvent::DragOutStarted);
    let to = Point::new(from.x + 300.0, from.y);
    window.files_over(to, true);
    assert_eq!(window.ui.accepted_files(), Some(DropAction::Move));
    window.ui.push_event(InputEvent::DragOutEnded);
    window.files_dropped(&[dir.at("a.txt")], DropAction::Move);
    assert!(window.rect(file).x > before.x + 200.0);
    // Files of a window go into the desktop's folder.
    fs::write(other.at("new.txt"), "").expect("a file");
    window.files_over(to, true);
    window.files_dropped(&[other.at("new.txt")], DropAction::Move);
    window.until(|app| app.here().shown.iter().any(|e| e.name == "new.txt"));
    assert!(!other.at("new.txt").exists());
}

/// Skips itself without Vulkan.
#[test]
fn the_picture_of_dragged_files_shows_them() {
    let Ok(mut renderer) = ImageRenderer::new() else {
        return;
    };
    let dir = Dir::new("picture");
    let mut window = Window::open(&dir.0, None);
    let file = window.file("a.txt");
    let from = window.point(file);
    window.press(from);
    window.move_to(Point::new(from.x + 12.0, from.y));
    let out = window.ui.take_drag_out().expect("a drag");
    struct Picture(Element);
    impl View for Picture {
        fn render(&mut self, _: &mut Cx) -> Element {
            self.0.clone()
        }
    }
    let mut ui = Ui::new(window.ui.theme());
    let mut picture = Picture(out.icon.expect("a picture"));
    let image = renderer
        .render(&mut ui, &mut picture, out.icon_size, 1.0)
        .expect("drawn");
    let at = |x: u32, y: u32| {
        let start = ((y * image.width() + x) * 4) as usize;
        &image.pixels()[start..start + 4]
    };
    let colors = |left: u32, top: u32, width: u32, height: u32| {
        let all = (top..top + height).flat_map(|y| (left..left + width).map(move |x| (x, y)));
        let all: std::collections::HashSet<_> = all.map(|(x, y)| at(x, y).to_vec()).collect();
        all.len()
    };
    // The sheet with an icon on it and the name below, and nothing where the mouse is.
    assert_eq!((at(30, 20)[3], at(out.hotspot.x as u32, 4)[3]), (255, 0));
    assert!(colors(36, 24, 40, 40) > 4, "no icon");
    assert!(colors(26, 94, 30, 16) > 4, "no name");
}

#[test]
fn closing_while_files_are_copied_asks() {
    let dir = Dir::new("closing");
    let mut window = Window::open(&dir.0, None);
    assert!(window.app.on_close());
    let busy = |window: &mut Window| {
        let progress = std::sync::Arc::new(Progress::default());
        window.app.running.push(Running {
            id: 7,
            title: "Copying".into(),
            progress: std::sync::Arc::clone(&progress),
            since: std::time::Instant::now(),
        });
        assert!(!window.app.on_close());
        window.frame();
        progress
    };
    // Not after all, and the last tab asks like the window.
    busy(&mut window);
    window.click(ElementId::new("files-dialog-no"));
    assert!(window.app.dialog.is_none() && !window.app.closing);
    window.act(Act::CloseTab(0));
    assert!(matches!(window.app.dialog, Some(Dialog::Close)));
    // Done before there was an answer.
    window.app.running.clear();
    window.frame();
    assert!(window.app.dialog.is_none() && !window.ui.close_requested());
    // Once it is done, but not when it failed.
    busy(&mut window);
    window.click(ElementId::new("files-dialog-yes"));
    assert!(window.app.closing && !window.ui.close_requested());
    window.app.running.clear();
    let failed = ops::Done {
        failed: vec!["No space".into()],
        ..Default::default()
    };
    window.app.finished(failed, false);
    window.frame();
    assert!(!window.ui.close_requested());
    let progress = busy(&mut window);
    window.click(ElementId::new("files-dialog-stop"));
    assert!(progress.stop.load(std::sync::atomic::Ordering::Relaxed));
    assert!(!window.ui.close_requested());
    window.app.running.clear();
    window.frame();
    assert!(window.ui.close_requested());
}

#[test]
fn files_held_over_a_tab_open_it() {
    let dir = Dir::new("spring");
    let mut window = Window::open(&dir.0, None);
    window.act(Act::Tab(dir.at("Holiday")));
    window.until(|app| app.tabs.len() == 2 && app.tab == 1 && !app.here().loading);
    let first = ElementId::new(&format!("files-tab-{}", window.app.tabs[0].id));
    let at = window.point(first);
    window.files_over(at, true);
    assert_eq!(window.app.tab, 1);
    window.until(|app| app.tab == 0);
}

#[test]
fn a_rectangle_selects_what_it_touches() {
    let dir = Dir::new("band");
    let mut window = Window::open(&dir.0, None);
    let (first, second) = (window.file("a.txt"), window.file("b.txt"));
    let area = window.rect(ElementId::new(list::SCROLL));
    let (first, second) = (window.rect(first), window.rect(second));
    let from = Point::new(first.x + 40.0, area.bottom() - 20.0);
    window.press(from);
    let to = Point::new(first.x + 90.0, second.y + 4.0);
    window.move_to(to);
    window.frame();
    assert_eq!(window.selected(), ["b.txt", "notes.md"]);
    window.mouse(InputEvent::MouseUp(MouseButton::Left));
    window.frame();
    assert_eq!(window.selected(), ["b.txt", "notes.md"]);
}

#[test]
fn a_search_finds_names_below() {
    let dir = Dir::new("find");
    let mut window = Window::open(&dir.0, None);
    window.with(Key::Ctrl, Key::F);
    window.text("rome");
    window.until(|app| !app.here().searching && !app.here().shown.is_empty());
    assert_eq!(window.app.here().shown[0].path, dir.at("Holiday/Rome"));
    window.key(Key::Escape);
    window.frame();
    assert_eq!(window.app.here().shown.len(), 4);
}

#[test]
fn deleting_asks_first() {
    let dir = Dir::new("delete");
    let mut window = Window::open(&dir.0, None);
    let file = window.file("a.txt");
    window.click(file);
    window.act(Act::Delete);
    window.key(Key::Escape);
    window.frame();
    assert!(window.app.dialog.is_none() && dir.at("a.txt").exists());
    window.act(Act::Delete);
    window.click("files-dialog-yes");
    window.until(|app| app.here().shown.len() == 3);
    assert!(!dir.at("a.txt").exists() && dir.at("b.txt").exists());
}

fn request(pick: Pick) -> Request {
    Request {
        pick,
        title: "Pick one".into(),
        accept: String::new(),
        multiple: false,
        name: "a.txt".into(),
        folder: String::new(),
        filters: vec![Filter {
            name: "Text".into(),
            globs: vec!["*.txt".into()],
            mimes: Vec::new(),
        }],
        filter: 0,
        choices: Vec::new(),
        files: Vec::new(),
    }
}

#[test]
fn a_picker_gives_the_file_that_was_chosen() {
    let dir = Dir::new("pick");
    let mut window = Window::open(&dir.0, Some(request(Pick::Open)));
    // The notes don't fit the filter.
    assert_eq!(window.app.here().shown.len(), 3);
    let file = window.file("b.txt");
    window.click(file);
    window.click("files-accept");
    assert!(window.ui.close_requested());
    assert_eq!(
        window.app.answer.files,
        [crate::paths::uri(&dir.at("b.txt"))]
    );
}

#[test]
fn a_picker_asks_before_a_file_is_replaced() {
    let dir = Dir::new("save");
    let mut window = Window::open(&dir.0, Some(request(Pick::Save)));
    window.click("files-accept");
    window.frame();
    assert!(!window.ui.close_requested() && window.app.dialog.is_some());
    window.click("files-dialog-yes");
    assert!(window.ui.close_requested());
    assert_eq!(
        window.app.answer.files,
        [crate::paths::uri(&dir.at("a.txt"))]
    );
}

#[test]
fn the_trash_opens() {
    let dir = Dir::new("trash");
    let mut window = Window::open(&dir.0, None);
    window.act(Act::Go(Where::Trash));
    window.until(|app| !app.here().loading);
    assert!(window.ui.rect_of("files-empty").is_some());
}

#[test]
fn icons_are_moved_renamed_and_opened_on_the_desktop() {
    let dir = Dir::new("desktop");
    let mut window = Window::desktop(&dir.0);
    let (a, b) = (window.file("a.txt"), window.file("b.txt"));
    let before = window.rect(a);
    assert_eq!(window.rect(b).x, before.x, "they go down first");
    // Next to the others, where nothing is.
    let from = window.point(a);
    window.drag(from, Point::new(from.x + 300.0, from.y));
    let after = window.rect(a);
    assert!(after.x > before.x + 200.0 && after.y == before.y);
    assert!(dir.at("a.txt").exists());
    // The name changes, the place doesn't.
    window.key(Key::F2);
    window.text("first");
    window.key(Key::Enter);
    window.until(|app| app.here().shown.iter().any(|e| e.name == "first.txt"));
    let first = window.file("first.txt");
    assert_eq!(window.rect(first), after);
    // Onto a folder it goes into it.
    let holiday = window.file("Holiday");
    let (from, to) = (window.point(first), window.point(holiday));
    window.drag(from, to);
    window.until(|app| app.here().shown.len() == 3);
    assert!(dir.at("Holiday/first.txt").exists());
    // Keys of a window that has tabs do nothing.
    window.with(Key::Ctrl, Key::W);
    assert!(!window.ui.close_requested());
}

#[test]
fn a_shortcut_from_elsewhere_asks_before_it_starts() {
    use std::os::unix::fs::MetadataExt;
    let dir = Dir::new("shortcut");
    let (path, made) = (dir.at("game.desktop"), dir.at("started"));
    let text = format!(
        "[Desktop Entry]\nType=Application\nName=Game\nExec=touch \"{}\"\n",
        made.display()
    );
    fs::write(&path, text).expect("a shortcut");
    if fs::metadata(&path).expect("it").uid() == 0 {
        // Root's files are the system's, which start at once.
        return;
    }
    let mut window = Window::desktop(&dir.0);
    window.act(Act::Open(vec![path.clone()]));
    window.until(|app| app.dialog.is_some());
    assert!(!made.exists());
    window.click("files-dialog-yes");
    window.until(|_| made.exists());
    fs::remove_file(&made).expect("it ran");
    // It is trusted from now on.
    window.act(Act::Open(vec![path]));
    window.until(|_| made.exists());
    assert!(window.app.dialog.is_none());
}

#[test]
fn the_desktop_has_menus_and_a_rectangle() {
    let dir = Dir::new("desktop-menu");
    for preset in ThemePreset::ALL {
        let mut window = Window::desktop(&dir.0);
        window.app.look = Appearance {
            preset,
            ..Default::default()
        };
        window.frame();
        window.act(Act::Menu(Menu::Folder));
        assert!(window.ui.rect_of("files-menu").is_some());
        window.app.menu = None;
        window.press(Point::new(600.0, 600.0));
        window.move_to(Point::new(20.0, 20.0));
        window.frame();
        window.mouse(InputEvent::MouseUp(MouseButton::Left));
        assert_eq!(window.selected().len(), 4, "{preset:?}");
        window.act(Act::Menu(Menu::Files));
        assert!(window.ui.rect_of("files-menu").is_some());
    }
}

#[test]
fn multi_monitor_desktops_split_icons_and_allow_selection_on_every_screen() {
    let dir = Dir::new("multi-desk");
    let state = dir.at(".state-icons");
    let open = |monitor: &str| {
        let mut window = Window::desktop(&dir.0);
        let mut desk = super::desk::Desk::for_monitor(monitor, &["DP-6", "DP-5"], "");
        desk.file = Some(state.clone());
        window.app.desk = Some(desk);
        window.app.arrange(0);
        window.frame();
        window.frame();
        window
    };
    let mut primary = open("DP-6");
    let mut secondary = open("DP-5");
    assert_eq!(primary.app.here().shown.len(), 4);
    assert!(secondary.app.here().shown.is_empty());

    // Drag-select works on an empty secondary screen without panicking or losing focus.
    secondary.press(Point::new(400.0, 400.0));
    secondary.move_to(Point::new(100.0, 100.0));
    secondary.frame();
    secondary.mouse(InputEvent::MouseUp(MouseButton::Left));
    assert!(secondary.selected().is_empty());

    // Right-clicking an icon on the primary screen offers moving it to the secondary screen.
    let a = primary.file("a.txt");
    primary.click(a);
    primary.act(Act::Menu(Menu::Files));
    assert!(primary.ui.rect_of("files-menu-Move to DP-5").is_some());
    primary.click("files-menu-Move to DP-5");
    assert_eq!(primary.app.here().shown.len(), 3);

    // The secondary screen picks up the moved icon from the shared state file.
    secondary.until(|app| {
        if let Ok(text) = fs::read_to_string(&state) {
            let spots = super::desk::Desk::parse(&text).spots;
            if app.desk.as_ref().is_some_and(|d| d.spots != spots) {
                return true;
            }
        }
        false
    });
    let spots = super::desk::Desk::parse(&fs::read_to_string(&state).expect("state")).spots;
    secondary.app.reload_desk(spots);
    secondary.frame();
    secondary.frame();
    assert_eq!(secondary.app.here().shown.len(), 1);
    assert_eq!(secondary.app.here().shown[0].name, "a.txt");

    // Drag-selecting on the secondary screen selects its icon, and Arrange keeps it there.
    secondary.press(Point::new(300.0, 300.0));
    secondary.move_to(Point::new(5.0, 5.0));
    secondary.frame();
    secondary.mouse(InputEvent::MouseUp(MouseButton::Left));
    assert_eq!(secondary.selected(), ["a.txt"]);
    secondary.act(Act::Arrange);
    assert_eq!(secondary.app.here().shown.len(), 1);
    assert_eq!(secondary.app.here().shown[0].name, "a.txt");

    // Cut-pasting a desktop file onto the secondary screen moves it there without a clash dialog.
    secondary
        .app
        .paste_files(vec![dir.at("b.txt")], dir.0.clone(), true);
    secondary.frame();
    assert!(secondary.app.dialog.is_none());
    assert_eq!(secondary.app.here().shown.len(), 2);
}

/// Packs the text files and the folder of `dir` into `name`.
fn pack(dir: &Dir, name: &str, password: Option<&str>) -> PathBuf {
    fs::write(dir.at("Holiday/Rome/plan.txt"), "go").expect("a file");
    let done = ops::run(
        Op::Compress {
            from: vec![dir.at("a.txt"), dir.at("Holiday")],
            to: dir.at(name),
            password: password.map(|p| Secret(p.into())),
        },
        &Progress::default(),
    );
    assert!(done.failed.is_empty(), "{:?}", done.failed);
    dir.at(name)
}

fn shown(window: &Window) -> Vec<&str> {
    let shown = window.app.here().shown.iter();
    shown.map(|e| e.name.as_str()).collect()
}

#[test]
fn an_archive_opens_like_a_folder() {
    let dir = Dir::new("inside");
    let zip = pack(&dir, "pack.zip", None);
    let mut window = Window::open(&dir.0, None);
    let file = window.file("pack.zip");
    window.click(file);
    assert!(window.ui.rect_of("files-extract-all").is_some());
    window.key(Key::Enter);
    window.until(|app| !app.here().loading);
    assert_eq!(
        window.app.here().at,
        Where::Archive(zip.clone(), String::new())
    );
    assert_eq!(shown(&window), ["Holiday", "a.txt"]);
    assert!(window.ui.rect_of("files-extract-all").is_some());
    let holiday = window.file("Holiday");
    window.click(holiday);
    window.click(holiday);
    window.until(|app| !app.here().loading);
    assert_eq!(shown(&window), ["Rome"]);
    // Nothing in it can be changed.
    window.with(Key::Ctrl, Key::A);
    for act in [Act::Rename, Act::Delete, Act::NewFolder, Act::Trash] {
        window.act(act);
        assert!(window.app.dialog.is_none() && window.app.running.is_empty());
    }
    window.act(Act::Menu(Menu::Files));
    assert!(window.ui.rect_of("files-menu-copy").is_some());
    assert!(window.ui.rect_of("files-menu-rename").is_none());
    window.app.menu = None;
    window.key(Key::Backspace);
    window.until(|app| !app.here().loading);
    assert_eq!(window.selected(), ["Holiday"]);
    window.key(Key::Backspace);
    window.until(|app| !app.here().loading);
    assert_eq!(window.app.here().folder(), Some(&*dir.0));
    assert_eq!(window.selected(), ["pack.zip"]);
    window.click("files-back");
    window.until(|app| !app.here().loading);
    assert_eq!(shown(&window), ["Holiday", "a.txt"]);
}

#[test]
fn extract_all_asks_where_and_shows_the_files() {
    let dir = Dir::new("extract-all");
    pack(&dir, "pack.tar.gz", None);
    let mut window = Window::open(&dir.0, None);
    let file = window.file("pack.tar.gz");
    window.click(file);
    window.click("files-extract-all");
    window.until(|app| app.dialog.is_some());
    window.click("files-dialog-yes");
    window.until(|app| app.here().folder() == Some(&*dir.at("pack")) && !app.here().loading);
    assert_eq!(shown(&window), ["Holiday", "a.txt"]);
    assert_eq!(window.selected(), [] as [&str; 0]);
    // Again into the same folder, where the names are taken.
    window.act(Act::Go(Where::Folder(dir.0.clone())));
    window.until(|app| !app.here().loading);
    let file = window.file("pack.tar.gz");
    window.click(file);
    window.act(Act::ExtractAll);
    if let Some(Dialog::ExtractAll { dest, .. }) = &mut window.app.dialog {
        dest.set_text(dir.at("pack").display().to_string());
    }
    window.frame();
    window.click("files-dialog-yes");
    window.until(|app| matches!(app.dialog, Some(Dialog::Clash { .. })));
    window.click("files-dialog-yes");
    window.until(|app| app.here().folder() == Some(&*dir.at("pack")) && !app.here().loading);
    assert_eq!(
        shown(&window),
        ["Holiday", "Holiday (2)", "a (2).txt", "a.txt"]
    );
}

#[test]
fn files_are_dragged_out_of_an_archive() {
    let dir = Dir::new("drag-archive");
    let zip = pack(&dir, "pack.zip", None);
    let mut window = Window::open(&dir.0, None);
    let rome = Where::Archive(zip.clone(), "Holiday/Rome".into());
    window.act(Act::Go(rome));
    window.until(|app| !app.here().loading);
    let plan = window.file("plan.txt");
    let from = window.point(plan);
    // The system gets them once they are unpacked.
    window.press(from);
    window.move_to(Point::new(from.x + 12.0, from.y));
    window.until(|app| app.drag.as_ref().is_some_and(|d| !d.waits()));
    window.frame();
    let out = window.ui.take_drag_out().expect("a drag");
    assert!(!out.can_move);
    let file = paths::from_uri(out.uri_list.trim_end()).expect("a path");
    assert_eq!(fs::read_to_string(&file).expect("unpacked"), "go");
    window.frame();
    assert!(window.ui.take_drag_out().is_none());
    window.ui.push_event(InputEvent::DragOutStarted);
    // The archive itself takes nothing.
    window.files_over(from, false);
    assert_eq!(window.ui.accepted_files(), None);
    window.ui.push_event(InputEvent::FilesLeft);
    window.ui.push_event(InputEvent::DragOutEnded);
    window.frame();
    assert!(window.app.drag.is_none());
    let taken = file.ancestors().nth(3).expect("its own folder").to_owned();
    // A folder let go of at once over the one the archive is in.
    window.act(Act::Go(Where::Archive(zip, "Holiday".into())));
    window.until(|app| !app.here().loading);
    let rome = window.file("Rome");
    let from = window.point(rome);
    let crumb = |n: usize| ElementId::new(&format!("files-crumb-{n}"));
    let crumbs = (0..30).filter(|n| window.ui.rect_of(crumb(*n)).is_some());
    let folder = crumb(crumbs.max().expect("crumbs") - 2);
    let to = window.point(folder);
    window.press(from);
    window.move_to(to);
    window.mouse(InputEvent::MouseUp(MouseButton::Left));
    let copy = dir.at("Rome/plan.txt");
    window.until(|app| app.running.is_empty() && copy.exists());
    assert_eq!(fs::read_to_string(&copy).expect("copied"), "go");
    // Other tests have folders of their own beside these.
    let root = taken.parent().expect("the folder of all");
    for own in fs::read_dir(root).expect("a folder").flatten() {
        if own.path().join("Holiday/Rome/plan.txt").exists() && !own.path().join("a.txt").exists() {
            let _ = fs::remove_dir_all(own.path());
        }
    }
    let _ = fs::remove_dir(root);
}

#[test]
fn a_locked_archive_asks_until_the_password_is_right() {
    if crate::archive::tests::no_7z() {
        return;
    }
    let dir = Dir::new("password");
    let seven = pack(&dir, "pack.7z", Some("open"));
    let mut window = Window::open(&dir.0, None);
    let file = window.file("pack.7z");
    window.click(file);
    window.key(Key::Enter);
    window.until(|app| matches!(app.dialog, Some(Dialog::Password { .. })));
    window.text("shut");
    window.key(Key::Enter);
    window.until(|app| {
        matches!(&app.dialog, Some(Dialog::Password { busy: false, problem, .. })
            if !problem.is_empty())
    });
    window.click("files-show-password");
    let Some(Dialog::Password { field, .. }) = &mut window.app.dialog else {
        panic!("it asks");
    };
    assert!(!field.secret);
    field.set_text("open");
    window.frame();
    window.click("files-dialog-yes");
    window.until(|app| app.dialog.is_none() && !app.here().loading);
    assert_eq!(window.app.here().at, Where::Archive(seven, String::new()));
    assert_eq!(shown(&window), ["Holiday", "a.txt"]);
    // The password is kept for extracting.
    window.act(Act::Extract);
    window.until(|_| dir.at("pack/a.txt").exists());
}

#[test]
fn the_questions_of_archives_are_drawn_in_every_theme() {
    let dir = Dir::new("archive-themes");
    let zip = pack(&dir, "pack.zip", None);
    for preset in ThemePreset::ALL {
        let mut window = Window::open(&dir.0, None);
        window.app.look = Appearance {
            preset,
            ..Default::default()
        };
        window.app.ask_extract(vec![zip.clone()]);
        window.frame();
        window.frame();
        assert!(window.ui.rect_of("files-extract-browse").is_some());
        window
            .app
            .ask_password(zip.clone(), Then::Show(0), "Wrong.".into());
        window.frame();
        window.frame();
        assert!(window.ui.rect_of("files-show-password").is_some());
        window.app.dialog = None;
        window.act(Act::Go(Where::Archive(zip.clone(), String::new())));
        window.until(|app| !app.here().loading);
        window.act(Act::Menu(Menu::Folder));
        assert!(window.ui.rect_of("files-menu-extract-all").is_some());
    }
}

#[test]
fn one_selection_and_one_box_go_over_two_desktops() {
    let dir = Dir::new("two-desks");
    let sockets = dir.at(".desks");
    // The secondary screen is to the right, and has b.txt.
    let areas: super::across::Areas = [
        (
            "DP-6".to_owned(),
            Rect::new(0.0, 0.0, SIZE.width, SIZE.height),
        ),
        (
            "DP-5".to_owned(),
            Rect::new(SIZE.width, 0.0, SIZE.width, SIZE.height),
        ),
    ]
    .into();
    let open = |monitor: &str| {
        let mut window = Window::desktop(&dir.0);
        window.app.desk = Some(super::desk::Desk::for_monitor(
            monitor,
            &["DP-6", "DP-5"],
            "@DP-5 0 0 b.txt\n",
        ));
        window.app.across.areas = areas.clone();
        let reply = window.app.work.reply.clone();
        window.app.across.out = super::across::join(&sockets, monitor, reply).ok();
        assert!(window.app.across.out.is_some());
        window.app.arrange(0);
        window.frame();
        window.frame();
        window
    };
    let mut primary = open("DP-6");
    let mut secondary = open("DP-5");
    let selects = |app: &Files, names: &[&str]| {
        let mut selected: Vec<String> = app.here().chosen().map(|e| e.name.clone()).collect();
        selected.sort();
        selected == names
    };

    // A box from the primary screen onto the other one takes the icons of both.
    primary.press(Point::new(500.0, 500.0));
    primary.move_to(Point::new(SIZE.width + 200.0, 5.0));
    primary.frame();
    assert!(primary.app.across.band.is_some());
    secondary.until(|app| app.across.theirs().is_some() && selects(app, &["b.txt"]));
    primary.move_to(Point::new(5.0, 5.0));
    primary.frame();
    primary.move_to(Point::new(SIZE.width + 200.0, 5.0));
    primary.frame();
    primary.mouse(InputEvent::MouseUp(MouseButton::Left));
    secondary.until(|app| app.across.theirs().is_none() && selects(app, &["b.txt"]));

    // All are selected everywhere, so a key or a menu on either screen acts on all.
    secondary.act(Act::SelectAll);
    let all = ["Holiday", "a.txt", "b.txt", "notes.md"];
    primary.until(|app| selects(app, &all));

    // A click beside the icons on one screen clears both.
    secondary.press(Point::new(500.0, 500.0));
    secondary.mouse(InputEvent::MouseUp(MouseButton::Left));
    primary.until(|app| selects(app, &[]));

    // A desktop that goes in the middle of a box leaves neither box nor selection.
    primary.press(Point::new(500.0, 500.0));
    primary.move_to(Point::new(SIZE.width + 200.0, 5.0));
    primary.frame();
    secondary.until(|app| app.across.theirs().is_some());
    primary.app.across = Default::default();
    drop(primary);
    secondary.until(|app| app.across.theirs().is_none() && app.here().selected.is_empty());
}
