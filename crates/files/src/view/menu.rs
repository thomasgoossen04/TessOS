//! The menus of a right click.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use g1::ui::{Cx, Element, ElementId, OverlayOptions, Point, div};
use g1::uic::{menu_item, popover_menu, separator, tr};

use super::{Act, Files, Where};
use crate::drives::Drive;
use crate::entry::{Kind, SortBy};
use crate::paths;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Menu {
    /// Of the selected files.
    Files,
    /// Of the open folder.
    Folder,
    /// Of a folder in the sidebar.
    Place(PathBuf),
    Drive(Drive),
    Share(PathBuf),
    TrashCan,
    Sort,
}

/// A line of a menu: its id, its text, its keys and what it does, or a line between groups.
struct Line(Cow<'static, str>, String, &'static str, Option<Act>);

const GAP: Line = Line(Cow::Borrowed(""), String::new(), "", None);

fn line(id: &'static str, text: String, keys: &'static str, act: Act) -> Line {
    Line(Cow::Borrowed(id), text, keys, Some(act))
}

impl Files {
    fn lines(&self, menu: &Menu) -> Vec<Line> {
        if let Some(lines) = self.archive_menu(menu) {
            let lines = lines.into_iter();
            return lines
                .map(|l| l.map_or(GAP, |(id, text, keys, act)| line(id, text, keys, act)))
                .collect();
        }
        match menu {
            Menu::Folder if self.desk.is_some() => self.desk_lines(),
            Menu::Files if self.desk.is_some() => {
                let mut lines = self.file_lines();
                // Folders open in windows here anyway.
                lines.retain(|line| !matches!(line.3, Some(Act::Tab(_))));
                let others = self.other_desk_monitors();
                if !others.is_empty() {
                    lines.push(GAP);
                    for monitor in others {
                        lines.push(Line(
                            Cow::Owned(tr!("Move to {monitor}", monitor = monitor)),
                            tr!("Move to {monitor}", monitor = monitor),
                            "",
                            Some(Act::MoveToMonitor(monitor)),
                        ));
                    }
                }
                lines
            }
            Menu::Files if self.here().at == Where::Trash => vec![
                line("restore", tr!("Restore"), "", Act::Restore),
                GAP,
                line("delete", tr!("Delete forever"), "Del", Act::Delete),
            ],
            Menu::Files => self.file_lines(),
            Menu::Folder => self.folder_lines(),
            Menu::Place(path) => {
                let mut lines = vec![
                    line("tab", tr!("Open in a new tab"), "", Act::Tab(path.clone())),
                    line(
                        "window",
                        tr!("Open in a new window"),
                        "",
                        Act::Window(path.clone()),
                    ),
                    line(
                        "terminal",
                        tr!("Open a terminal here"),
                        "",
                        Act::Terminal(path.clone()),
                    ),
                ];
                if self.bookmarks.iter().any(|b| b.path == *path) {
                    lines.push(GAP);
                    lines.push(line(
                        "unbookmark",
                        tr!("Remove the bookmark"),
                        "",
                        Act::Bookmark(path.clone()),
                    ));
                }
                lines.push(GAP);
                lines.push(line(
                    "properties",
                    tr!("Properties"),
                    "",
                    Act::Properties(path.clone()),
                ));
                lines
            }
            Menu::Drive(drive) => {
                let mut lines = vec![line("open", tr!("Open"), "", Act::Drive(drive.clone()))];
                if let Some(mount) = &drive.mount {
                    lines.push(line(
                        "tab",
                        tr!("Open in a new tab"),
                        "",
                        Act::Tab(mount.clone()),
                    ));
                    let (id, text) = if drive.removable {
                        ("eject", tr!("Eject"))
                    } else {
                        ("unmount", tr!("Unmount"))
                    };
                    lines.push(GAP);
                    lines.push(line(id, text, "", Act::Eject(drive.clone())));
                }
                lines
            }
            Menu::Share(path) => vec![
                line("tab", tr!("Open in a new tab"), "", Act::Tab(path.clone())),
                GAP,
                line(
                    "disconnect",
                    tr!("Disconnect"),
                    "",
                    Act::Disconnect(path.clone()),
                ),
            ],
            Menu::TrashCan => vec![
                line("open", tr!("Open"), "", Act::Go(Where::Trash)),
                GAP,
                line("empty", tr!("Empty the trash"), "", Act::EmptyTrash),
            ],
            Menu::Sort => {
                let mut lines: Vec<Line> = SortBy::ALL
                    .into_iter()
                    .map(|by| {
                        let on = self.settings.sort == by;
                        let arrow = if self.settings.descending {
                            "▼"
                        } else {
                            "▲"
                        };
                        line(
                            by.label(),
                            by.title(),
                            if on { arrow } else { "" },
                            Act::Sort(by),
                        )
                    })
                    .collect();
                let text = if self.settings.hidden {
                    tr!("Leave out hidden files")
                } else {
                    tr!("Show hidden files")
                };
                let preview = if self.settings.preview {
                    tr!("Close the preview")
                } else {
                    tr!("Show a preview")
                };
                lines.push(GAP);
                lines.push(line("hidden", text, "Ctrl+H", Act::Hidden));
                lines.push(line("preview", preview, "Space", Act::Preview));
                lines.push(line("meaning", tr!("Search by meaning"), "", Act::Meaning));
                lines
            }
        }
    }

    fn file_lines(&self) -> Vec<Line> {
        let tab = self.here();
        let paths = tab.chosen_paths();
        let Some(first) = tab.chosen().next() else {
            return Vec::new();
        };
        let one = paths.len() == 1;
        let path = first.path.clone();
        let mut lines = vec![line("open", tr!("Open"), "Enter", Act::Open(paths))];
        if self.picker.is_some() {
            return lines;
        }
        if one && first.dir {
            lines.push(line(
                "tab",
                tr!("Open in a new tab"),
                "",
                Act::Tab(path.clone()),
            ));
            lines.push(line(
                "terminal",
                tr!("Open a terminal here"),
                "",
                Act::Terminal(path.clone()),
            ));
            let known = self.bookmarks.iter().any(|b| b.path == path);
            let text = if known {
                tr!("Remove the bookmark")
            } else {
                tr!("Bookmark")
            };
            lines.push(line("bookmark", text, "", Act::Bookmark(path.clone())));
        } else if one {
            lines.push(line(
                "open-with",
                tr!("Open with"),
                "",
                Act::OpenWith(path.clone()),
            ));
            if tess_preview::kind::Kind::of(&first.name).is_some() {
                lines.push(line(
                    "show",
                    tr!("Open in Preview"),
                    "",
                    Act::Show(path.clone()),
                ));
            }
        }
        if one && tab.finding() {
            let folder = super::list::parent_of(&path).to_owned();
            lines.push(line(
                "show-folder",
                tr!("Show in its folder"),
                "",
                Act::Tab(folder),
            ));
        }
        lines.push(GAP);
        lines.push(line("cut", tr!("Cut"), "Ctrl+X", Act::Cut));
        lines.push(line("copy", tr!("Copy"), "Ctrl+C", Act::Copy));
        if one && first.dir {
            lines.push(line(
                "paste-into",
                tr!("Paste into it"),
                "",
                Act::Paste(path.clone()),
            ));
        }
        lines.push(line(
            "copy-path",
            tr!("Copy the path"),
            "Ctrl+Shift+C",
            Act::CopyPath,
        ));
        lines.push(line(
            "duplicate",
            tr!("Duplicate"),
            "Ctrl+D",
            Act::Duplicate,
        ));
        lines.push(GAP);
        if one {
            lines.push(line("rename", tr!("Rename"), "F2", Act::Rename));
        }
        lines.push(line("compress", tr!("Compress"), "", Act::Compress));
        if tab.chosen().all(|e| e.kind == Kind::Archive) {
            let all = tr!("Extract all…");
            lines.push(line("extract-all", all, "", Act::ExtractAll));
            lines.push(line("extract", tr!("Extract here"), "", Act::Extract));
        }
        lines.push(GAP);
        lines.push(line("trash", tr!("Move to the trash"), "Del", Act::Trash));
        lines.push(line(
            "delete",
            tr!("Delete forever"),
            "Shift+Del",
            Act::Delete,
        ));
        if one {
            lines.push(GAP);
            lines.push(line(
                "properties",
                tr!("Properties"),
                "Alt+Enter",
                Act::Properties(path),
            ));
        }
        lines
    }

    fn folder_lines(&self) -> Vec<Line> {
        let Some(dir) = self.here().folder().map(Path::to_owned) else {
            return vec![line("empty", tr!("Empty the trash"), "", Act::EmptyTrash)];
        };
        let mut lines = vec![line(
            "new-folder",
            tr!("New folder"),
            "Ctrl+Shift+N",
            Act::NewFolder,
        )];
        if self.picker.is_some() {
            return lines;
        }
        lines.push(line("new-file", tr!("New file"), "", Act::NewFile));
        lines.push(GAP);
        lines.push(line(
            "paste",
            tr!("Paste"),
            "Ctrl+V",
            Act::Paste(dir.clone()),
        ));
        lines.push(line(
            "paste-links",
            tr!("Paste as links"),
            "",
            Act::PasteLink(dir.clone()),
        ));
        if !self.undo.is_empty() {
            lines.push(line("undo", tr!("Undo"), "Ctrl+Z", Act::Undo));
        }
        lines.push(GAP);
        lines.push(line(
            "select-all",
            tr!("Select everything"),
            "Ctrl+A",
            Act::SelectAll,
        ));
        lines.push(line(
            "invert",
            tr!("Invert the selection"),
            "Ctrl+I",
            Act::Invert,
        ));
        lines.push(GAP);
        let known = self.bookmarks.iter().any(|b| b.path == dir);
        if dir != paths::home() {
            let text = if known {
                tr!("Remove the bookmark")
            } else {
                tr!("Bookmark this folder")
            };
            lines.push(line("bookmark", text, "", Act::Bookmark(dir.clone())));
        }
        lines.push(line(
            "terminal",
            tr!("Open a terminal here"),
            "",
            Act::Terminal(dir.clone()),
        ));
        lines.push(line(
            "properties",
            tr!("Properties"),
            "",
            Act::Properties(dir),
        ));
        lines
    }

    /// The menu of the empty desktop.
    fn desk_lines(&self) -> Vec<Line> {
        let Some(dir) = self.here().folder().map(Path::to_owned) else {
            return Vec::new();
        };
        let mut lines = vec![
            line(
                "new-folder",
                tr!("New folder"),
                "Ctrl+Shift+N",
                Act::NewFolder,
            ),
            line("new-file", tr!("New file"), "", Act::NewFile),
            GAP,
            line("paste", tr!("Paste"), "Ctrl+V", Act::Paste(dir.clone())),
            line(
                "paste-links",
                tr!("Paste as links"),
                "",
                Act::PasteLink(dir.clone()),
            ),
        ];
        if !self.undo.is_empty() {
            lines.push(line("undo", tr!("Undo"), "Ctrl+Z", Act::Undo));
        }
        lines.extend([
            GAP,
            line(
                "select-all",
                tr!("Select everything"),
                "Ctrl+A",
                Act::SelectAll,
            ),
            line("arrange", tr!("Arrange by name"), "", Act::Arrange),
            GAP,
            line(
                "open-files",
                tr!("Open in Files"),
                "",
                Act::Window(dir.clone()),
            ),
            line(
                "terminal",
                tr!("Open a terminal here"),
                "",
                Act::Terminal(dir),
            ),
            GAP,
            line("wallpaper", tr!("Wallpaper and icons"), "", Act::Wallpaper),
        ]);
        lines
    }

    /// The open menu, which any click or Escape closes.
    pub(super) fn menu_layer(&mut self, cx: &mut Cx) -> Option<Element> {
        let (menu, Point { x, y }) = self.menu.clone()?;
        let mut chosen = None;
        let items = self
            .lines(&menu)
            .into_iter()
            .map(|Line(key, text, keys, act)| {
                let Some(act) = act else {
                    return div().padding_xy(6.0, 3.0).child(separator());
                };
                let danger = matches!(act, Act::Delete | Act::EmptyTrash);
                let id = format!("files-menu-{key}");
                let item = menu_item(&id, &text, keys, danger).id(ElementId::new(&id));
                if item.clicked() {
                    chosen = Some(act);
                }
                item
            })
            .collect();
        let panel = ElementId::new("files-menu");
        let outside = !cx
            .rect_of(panel)
            .is_some_and(|r| r.contains(cx.mouse_position()));
        // The press that opened it came before it was measured.
        if chosen.is_some() || cx.mouse_just_pressed() && outside && cx.rect_of(panel).is_some() {
            self.menu = None;
            cx.blur();
            cx.request_redraw();
        }
        self.acts.extend(chosen);
        let anchor = ElementId::new("files-menu-at");
        let options = OverlayOptions {
            gap: 2.0,
            viewport_margin: 8.0,
            ..Default::default()
        };
        Some(
            div()
                .absolute(0.0, 0.0)
                .full_size()
                .child(div().absolute(x, y).size(1.0, 1.0).id(anchor))
                .child(
                    popover_menu(248.0, items)
                        .id(panel)
                        .overlay(anchor, options),
                ),
        )
    }
}
