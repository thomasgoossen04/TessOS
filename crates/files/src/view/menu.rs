//! The menus of a right click.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use g1::ui::{Cx, Element, ElementId, OverlayOptions, Point, div};
use g1::uic::{menu_item, popover_menu, separator};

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

/// A line of a menu: its text, its keys and what it does, or a line between groups.
struct Line(Cow<'static, str>, &'static str, Option<Act>);

const GAP: Line = Line(Cow::Borrowed(""), "", None);

fn line(text: &'static str, keys: &'static str, act: Act) -> Line {
    Line(Cow::Borrowed(text), keys, Some(act))
}

impl Files {
    fn lines(&self, menu: &Menu) -> Vec<Line> {
        match menu {
            Menu::Folder if self.desk.is_some() => self.desk_lines(),
            Menu::Files if self.desk.is_some() => {
                let mut lines = self.file_lines();
                // Folders open in windows here anyway.
                lines.retain(|line| !matches!(line.2, Some(Act::Tab(_))));
                let others = self.other_desk_monitors();
                if !others.is_empty() {
                    lines.push(GAP);
                    for monitor in others {
                        lines.push(Line(
                            Cow::Owned(format!("Move to {monitor}")),
                            "",
                            Some(Act::MoveToMonitor(monitor)),
                        ));
                    }
                }
                lines
            }
            Menu::Files if self.here().at == Where::Trash => vec![
                line("Restore", "", Act::Restore),
                GAP,
                line("Delete forever", "Del", Act::Delete),
            ],
            Menu::Files => self.file_lines(),
            Menu::Folder => self.folder_lines(),
            Menu::Place(path) => {
                let mut lines = vec![
                    line("Open in a new tab", "", Act::Tab(path.clone())),
                    line("Open in a new window", "", Act::Window(path.clone())),
                    line("Open a terminal here", "", Act::Terminal(path.clone())),
                ];
                if self.bookmarks.iter().any(|b| b.path == *path) {
                    lines.push(GAP);
                    lines.push(line("Remove the bookmark", "", Act::Bookmark(path.clone())));
                }
                lines.push(GAP);
                lines.push(line("Properties", "", Act::Properties(path.clone())));
                lines
            }
            Menu::Drive(drive) => {
                let mut lines = vec![line("Open", "", Act::Drive(drive.clone()))];
                if let Some(mount) = &drive.mount {
                    lines.push(line("Open in a new tab", "", Act::Tab(mount.clone())));
                    let text = if drive.removable { "Eject" } else { "Unmount" };
                    lines.push(GAP);
                    lines.push(line(text, "", Act::Eject(drive.clone())));
                }
                lines
            }
            Menu::Share(path) => vec![
                line("Open in a new tab", "", Act::Tab(path.clone())),
                GAP,
                line("Disconnect", "", Act::Disconnect(path.clone())),
            ],
            Menu::TrashCan => vec![
                line("Open", "", Act::Go(Where::Trash)),
                GAP,
                line("Empty the trash", "", Act::EmptyTrash),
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
                        line(by.label(), if on { arrow } else { "" }, Act::Sort(by))
                    })
                    .collect();
                let text = if self.settings.hidden {
                    "Leave out hidden files"
                } else {
                    "Show hidden files"
                };
                let preview = if self.settings.preview {
                    "Close the preview"
                } else {
                    "Show a preview"
                };
                lines.push(GAP);
                lines.push(line(text, "Ctrl+H", Act::Hidden));
                lines.push(line(preview, "Space", Act::Preview));
                lines.push(line("Search by meaning", "", Act::Meaning));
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
        let mut lines = vec![line("Open", "Enter", Act::Open(paths))];
        if self.picker.is_some() {
            return lines;
        }
        if one && first.dir {
            lines.push(line("Open in a new tab", "", Act::Tab(path.clone())));
            lines.push(line(
                "Open a terminal here",
                "",
                Act::Terminal(path.clone()),
            ));
            let known = self.bookmarks.iter().any(|b| b.path == path);
            let text = if known {
                "Remove the bookmark"
            } else {
                "Bookmark"
            };
            lines.push(line(text, "", Act::Bookmark(path.clone())));
        } else if one {
            lines.push(line("Open with", "", Act::OpenWith(path.clone())));
            if tess_preview::kind::Kind::of(&first.name).is_some() {
                lines.push(line("Open in Preview", "", Act::Show(path.clone())));
            }
        }
        if one && tab.finding() {
            let folder = super::list::parent_of(&path).to_owned();
            lines.push(line("Show in its folder", "", Act::Tab(folder)));
        }
        lines.push(GAP);
        lines.push(line("Cut", "Ctrl+X", Act::Cut));
        lines.push(line("Copy", "Ctrl+C", Act::Copy));
        if one && first.dir {
            lines.push(line("Paste into it", "", Act::Paste(path.clone())));
        }
        lines.push(line("Copy the path", "Ctrl+Shift+C", Act::CopyPath));
        lines.push(line("Duplicate", "Ctrl+D", Act::Duplicate));
        lines.push(GAP);
        if one {
            lines.push(line("Rename", "F2", Act::Rename));
        }
        lines.push(line("Compress", "", Act::Compress));
        if tab.chosen().all(|e| e.kind == Kind::Archive) {
            lines.push(line("Extract here", "", Act::Extract));
        }
        lines.push(GAP);
        lines.push(line("Move to the trash", "Del", Act::Trash));
        lines.push(line("Delete forever", "Shift+Del", Act::Delete));
        if one {
            lines.push(GAP);
            lines.push(line("Properties", "Alt+Enter", Act::Properties(path)));
        }
        lines
    }

    fn folder_lines(&self) -> Vec<Line> {
        let Some(dir) = self.here().folder().map(Path::to_owned) else {
            return vec![line("Empty the trash", "", Act::EmptyTrash)];
        };
        let mut lines = vec![line("New folder", "Ctrl+Shift+N", Act::NewFolder)];
        if self.picker.is_some() {
            return lines;
        }
        lines.push(line("New file", "", Act::NewFile));
        lines.push(GAP);
        lines.push(line("Paste", "Ctrl+V", Act::Paste(dir.clone())));
        lines.push(line("Paste as links", "", Act::PasteLink(dir.clone())));
        if !self.undo.is_empty() {
            lines.push(line("Undo", "Ctrl+Z", Act::Undo));
        }
        lines.push(GAP);
        lines.push(line("Select everything", "Ctrl+A", Act::SelectAll));
        lines.push(line("Invert the selection", "Ctrl+I", Act::Invert));
        lines.push(GAP);
        let known = self.bookmarks.iter().any(|b| b.path == dir);
        if dir != paths::home() {
            let text = if known {
                "Remove the bookmark"
            } else {
                "Bookmark this folder"
            };
            lines.push(line(text, "", Act::Bookmark(dir.clone())));
        }
        lines.push(line("Open a terminal here", "", Act::Terminal(dir.clone())));
        lines.push(line("Properties", "", Act::Properties(dir)));
        lines
    }

    /// The menu of the empty desktop.
    fn desk_lines(&self) -> Vec<Line> {
        let Some(dir) = self.here().folder().map(Path::to_owned) else {
            return Vec::new();
        };
        let mut lines = vec![
            line("New folder", "Ctrl+Shift+N", Act::NewFolder),
            line("New file", "", Act::NewFile),
            GAP,
            line("Paste", "Ctrl+V", Act::Paste(dir.clone())),
            line("Paste as links", "", Act::PasteLink(dir.clone())),
        ];
        if !self.undo.is_empty() {
            lines.push(line("Undo", "Ctrl+Z", Act::Undo));
        }
        lines.extend([
            GAP,
            line("Select everything", "Ctrl+A", Act::SelectAll),
            line("Arrange by name", "", Act::Arrange),
            GAP,
            line("Open in Files", "", Act::Window(dir.clone())),
            line("Open a terminal here", "", Act::Terminal(dir)),
            GAP,
            line("Wallpaper and icons", "", Act::Wallpaper),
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
            .map(|Line(text, keys, act)| {
                let Some(act) = act else {
                    return div().padding_xy(6.0, 3.0).child(separator());
                };
                let danger = matches!(act, Act::Delete | Act::EmptyTrash);
                let id = format!("files-menu-{text}");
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
