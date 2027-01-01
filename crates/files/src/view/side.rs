//! The sidebar: the owner's folders, bookmarks, drives and shares, and the work under way.

use std::path::Path;
use std::sync::atomic::Ordering;

use g1::ui::{Color, Cx, Element, ElementId, Visual, column, label, row, scroll_y};
use g1::uic::{
    Size, Tone, UiIcon, Variant, current_theme, muted, overline, progress_bar, tr, ui_icon,
    ui_icon_button, ui_icon_muted,
};

use super::{Act, Files, Where, menu::Menu, selection};
use crate::{drives::Drive, entry};

pub(super) const WIDTH: f32 = 208.0;

struct Item<'a> {
    id: String,
    icon: UiIcon,
    name: &'a str,
    /// The folder files can be dropped on.
    path: Option<&'a Path>,
    open: bool,
    /// The id of a button that ejects or disconnects it.
    eject: bool,
}

impl Files {
    pub(super) fn sidebar(&mut self, cx: &mut Cx) -> Element {
        let t = current_theme();
        let mut list = scroll_y("files-sidebar")
            .grow(1.0)
            .min_height(0.0)
            .padding(8.0)
            .gap(2.0);
        let here = self.here().folder().map(Path::to_owned);
        let at = |path: &Path| here.as_deref() == Some(path);

        for place in self.places.clone() {
            let item = Item {
                id: format!("place-{}", place.path.display()),
                icon: place.icon,
                name: &place.name,
                path: Some(&place.path),
                open: at(&place.path),
                eject: false,
            };
            let menu = Menu::Place(place.path.clone());
            let go = Act::Go(Where::Folder(place.path.clone()));
            list = list.child(self.item(cx, &item, go, Some(menu), None));
        }
        if self.picker.is_none() {
            let trash_name = tr!("Trash");
            let item = Item {
                id: "place-trash".into(),
                icon: UiIcon::Trash,
                name: &trash_name,
                path: None,
                open: self.here().at == Where::Trash,
                eject: false,
            };
            let go = Act::Go(Where::Trash);
            list = list.child(self.item(cx, &item, go, Some(Menu::TrashCan), None));
        }

        if !self.bookmarks.is_empty() {
            list = list.child(section(&tr!("Bookmarks")));
        }
        for place in self.bookmarks.clone() {
            let item = Item {
                id: format!("bookmark-{}", place.path.display()),
                icon: place.icon,
                name: &place.name,
                path: Some(&place.path),
                open: at(&place.path),
                eject: false,
            };
            let menu = Menu::Place(place.path.clone());
            let go = Act::Go(Where::Folder(place.path.clone()));
            list = list.child(self.item(cx, &item, go, Some(menu), None));
        }

        list = list.child(section(&tr!("Drives")));
        let computer = tr!("Computer");
        let root = Item {
            id: "place-root".into(),
            icon: UiIcon::HardDrive,
            name: &computer,
            path: None,
            open: at(Path::new("/")),
            eject: false,
        };
        let go = Act::Go(Where::Folder("/".into()));
        list = list.child(self.item(cx, &root, go, None, None));
        for drive in self.drives.clone() {
            let inside = drive
                .mount
                .as_deref()
                .is_some_and(|m| here.as_deref().is_some_and(|h| h.starts_with(m)));
            let item = Item {
                id: format!("drive-{}", drive.object),
                icon: drive_icon(&drive),
                name: &drive.name,
                path: drive.mount.as_deref(),
                open: inside,
                eject: drive.mount.is_some(),
            };
            let (go, menu) = (Act::Drive(drive.clone()), Menu::Drive(drive.clone()));
            let eject = Act::Eject(drive.clone());
            list = list.child(self.item(cx, &item, go, Some(menu), Some(eject)));
        }

        list = list.child(section(&tr!("Network")));
        for share in self.shares.clone() {
            let item = Item {
                id: format!("share-{}", share.path.display()),
                icon: UiIcon::Server,
                name: &share.name,
                path: Some(&share.path),
                open: here.as_deref().is_some_and(|h| h.starts_with(&share.path)),
                eject: true,
            };
            let go = Act::Go(Where::Folder(share.path.clone()));
            let menu = Menu::Share(share.path.clone());
            let eject = Act::Disconnect(share.path.clone());
            list = list.child(self.item(cx, &item, go, Some(menu), Some(eject)));
        }
        let connect_name = tr!("Connect to a server");
        let connect = Item {
            id: "place-connect".into(),
            icon: UiIcon::Plus,
            name: &connect_name,
            path: None,
            open: false,
            eject: false,
        };
        list = list.child(self.item(cx, &connect, Act::Connect, None, None));

        column()
            .width(WIDTH)
            .full_height()
            .background(t.surface_fill())
            .backdrop_blur(t.surface_blur())
            .child(list)
            .children(self.under_way())
    }

    fn item(
        &mut self,
        cx: &Cx,
        item: &Item,
        go: Act,
        menu: Option<Menu>,
        eject: Option<Act>,
    ) -> Element {
        let t = current_theme();
        let id = ElementId::new(&item.id);
        let dropping = match item.path {
            Some(path) => self.drop_here(cx, id, path),
            None => matches!(go, Act::Go(Where::Trash)) && self.trash_here(cx, id),
        };
        let fill = if item.open || dropping {
            selection(&t)
        } else {
            Color::TRANSPARENT
        };
        let icon = if item.open {
            ui_icon(item.icon, 16.0)
        } else {
            ui_icon_muted(item.icon, 16.0)
        };
        let mut line = row()
            .id(id)
            .height(t.dense(30.0))
            .padding_xy(8.0, 0.0)
            .gap(9.0)
            .align_center()
            .shrink(0.0)
            .rounded(t.style.radius.min(8.0))
            .background(fill)
            .hover(Visual::background(if fill.a > 0.0 {
                fill
            } else {
                t.palette.field
            }))
            .interactive()
            .child(icon)
            .child(
                label(item.name)
                    .text_size(13.0)
                    .text_color(t.palette.text)
                    .truncate()
                    .min_width(0.0)
                    .grow(1.0),
            );
        if line.clicked() {
            self.acts.push(go);
        }
        if line.right_clicked()
            && let Some(menu) = menu
        {
            self.acts.push(Act::Menu(menu));
        }
        if item.eject
            && let Some(act) = eject
        {
            let button = ui_icon_button(
                &format!("{}-eject", item.id),
                UiIcon::LogOut,
                Variant::Ghost,
                Size::Sm,
            )
            .size(22.0, 22.0)
            .shrink(0.0);
            if button.clicked() {
                self.acts.push(act);
            }
            line = line.child(button);
        }
        line
    }

    /// How far each longer operation is, with a button to stop it.
    fn under_way(&self) -> Option<Element> {
        let t = current_theme();
        // What is done in a moment needs no bar.
        let long = self
            .running
            .iter()
            .filter(|r| r.since.elapsed().as_millis() > 400);
        let mut panel = column().padding(10.0).gap(10.0).shrink(0.0);
        let mut any = false;
        for work in long {
            any = true;
            let progress = &work.progress;
            let done = progress.done.load(Ordering::Relaxed);
            let stop = ui_icon_button(
                &format!("files-stop-{}", work.id),
                UiIcon::Close,
                Variant::Ghost,
                Size::Sm,
            )
            .size(22.0, 22.0)
            .shrink(0.0);
            if stop.clicked() {
                progress.stop.store(true, Ordering::Relaxed);
            }
            let name = progress.name.lock().clone();
            let far = match progress.fraction() {
                Some(far) => {
                    let total = progress.total.load(Ordering::Relaxed);
                    let text = tr!(
                        "{done} of {total}",
                        done = entry::size_text(done),
                        total = entry::size_text(total)
                    );
                    column()
                        .gap(4.0)
                        .child(progress_bar(far, Tone::Accent))
                        .child(muted(&text).text_size(11.0))
                }
                None => g1::ui::progress(None),
            };
            panel = panel.child(
                column()
                    .gap(4.0)
                    .child(
                        row()
                            .align_center()
                            .child(
                                label(&work.title)
                                    .text_size(12.0)
                                    .text_color(t.palette.text)
                                    .truncate()
                                    .min_width(0.0)
                                    .grow(1.0),
                            )
                            .child(stop),
                    )
                    .child(muted(&name).text_size(11.0).truncate())
                    .child(far),
            );
        }
        any.then_some(panel)
    }
}

fn section(title: &str) -> Element {
    row()
        .padding_xy(8.0, 0.0)
        .margin_edges(g1::ui::Edges {
            top: 12.0,
            bottom: 4.0,
            ..Default::default()
        })
        .shrink(0.0)
        .child(overline(title))
}

fn drive_icon(drive: &Drive) -> UiIcon {
    if drive.locked {
        UiIcon::Lock
    } else if drive.removable {
        UiIcon::Plug
    } else {
        UiIcon::HardDrive
    }
}
