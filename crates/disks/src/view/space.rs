//! What takes up the space on a mounted volume, folder by folder.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

use g1::ui::{Color, Cx, Element, ElementId, Length, Visual, column, div, label, row};
use g1::uic::{
    Tone, UiIcon, Variant, callout, current_theme, heading, muted, select_scrolling, tr, trn,
    ui_icon, ui_icon_muted,
};
use tess_disks::size_text;

use super::{button, open_folder, panel};
use crate::model::Volume;
use crate::sample;
use crate::usage::{Item, Tree};
use crate::work::Scan;

/// The most lines a folder shows; the rest is only counted.
const MOST: usize = 150;

#[derive(Default)]
pub(super) struct Space {
    /// Where the volume shown is mounted.
    mount: Option<PathBuf>,
    scan: Option<Scan>,
    tree: Option<Tree>,
    /// The folder shown, in the tree.
    at: usize,
    list_open: bool,
    problem: Option<String>,
}

fn colors() -> [Color; 5] {
    let p = current_theme().palette;
    [p.accent, p.success, p.warning, p.secondary, p.danger]
}

impl Space {
    pub(super) fn choose(&mut self, mount: PathBuf) {
        if self.mount.as_ref() != Some(&mount) {
            *self = Space {
                mount: Some(mount),
                ..Space::default()
            };
        }
    }

    pub(super) fn poll(&mut self) {
        match self.scan.as_ref().map(|scan| scan.done.try_recv()) {
            Some(Ok(tree)) => {
                self.scan = None;
                self.tree = tree;
                self.at = 0;
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.scan = None;
                self.problem = Some(tr!("Counting the folders stopped halfway."));
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    pub(super) fn render(
        &mut self,
        cx: &mut Cx,
        simulate: bool,
        volumes: &[(String, Volume)],
    ) -> Element {
        let mut page = column()
            .full_width()
            .gap(18.0)
            .child(heading(&tr!("Disk usage"), 2));
        let known = |mount: &Path| {
            volumes
                .iter()
                .any(|(_, v)| v.mounts.iter().any(|m| m == mount))
        };
        if !self.mount.as_deref().is_some_and(known) {
            // The system's volume is what most people want to clean up.
            let root = volumes
                .iter()
                .find(|(_, v)| v.mounts.iter().any(|m| m == Path::new("/")));
            match root.or(volumes.first()).and_then(|(_, v)| v.mounts.first()) {
                Some(mount) => self.choose(mount.clone()),
                None => return page.child(muted(&tr!("No drive is mounted."))),
            }
        }
        let Some(mount) = self.mount.clone() else {
            return page;
        };
        let now = volumes
            .iter()
            .position(|(_, v)| v.mounts.contains(&mount))
            .unwrap_or(0);
        let names: Vec<String> = volumes
            .iter()
            .map(|(name, v)| format!("{name} ({})", v.mounts[0].display()))
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut chosen = now;
        let list = select_scrolling("space-volume", &names, &mut chosen, &mut self.list_open, 8)
            .width(300.0);
        if chosen != now {
            self.choose(volumes[chosen].1.mounts[0].clone());
            cx.request_redraw();
        }
        let again = button("space-again", &tr!("Count again"), Variant::Outline)
            .disabled(self.scan.is_some());
        if again.clicked() {
            self.tree = None;
        }
        page = page.child(row().gap(10.0).align_center().child(list).child(again));
        if self.tree.is_none() && self.scan.is_none() && self.problem.is_none() {
            if simulate {
                self.tree = Some(sample::tree(&mount.to_string_lossy()));
            } else {
                self.scan = Some(Scan::start(&cx.waker(), mount.clone()));
            }
        }
        if let Some(problem) = &self.problem {
            return page.child(callout(&tr!("That didn't work"), problem, Tone::Danger));
        }
        if let Some(scan) = &self.scan {
            cx.request_redraw_after(Duration::from_millis(200));
            let files = scan.progress.files.load(Ordering::Relaxed);
            let bytes = scan.progress.bytes.load(Ordering::Relaxed);
            return page.child(muted(&trn!(
                files,
                "Counting… {size} in {n} file so far.",
                "Counting… {size} in {n} files so far.",
                size = size_text(bytes),
            )));
        }
        let Some(tree) = self.tree.take() else {
            return page;
        };
        let space = volumes[now].1.space;
        let shown = self.folder(cx, &tree, space, simulate);
        // "Count again" may have asked for a new one meanwhile.
        self.tree = Some(tree);
        page.child(shown)
    }

    fn folder(
        &mut self,
        cx: &mut Cx,
        tree: &Tree,
        space: Option<(u64, u64)>,
        simulate: bool,
    ) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let Some(dir) = tree.dirs.get(self.at) else {
            self.at = 0;
            return div();
        };
        let mut path = Vec::new();
        let mut at = self.at;
        while at != 0 {
            path.push(at);
            at = tree.dirs[at].parent;
        }
        path.push(0);
        let mut crumbs = row().gap(4.0).align_center().grow(1.0).clip();
        for at in path.into_iter().rev() {
            let name = tree.dirs[at].path.file_name();
            let name = match name.filter(|_| at != 0) {
                Some(name) => name.to_string_lossy().into_owned(),
                None => tree.dirs[0].path.display().to_string(),
            };
            let crumb = button(&format!("crumb {at}"), &name, Variant::Ghost);
            if crumb.clicked() {
                self.at = at;
                cx.request_redraw();
            }
            if at != 0 {
                crumbs = crumbs.child(ui_icon_muted(UiIcon::ChevronRight, 14.0));
            }
            crumbs = crumbs.child(crumb);
        }
        let open = button("space-open", &tr!("Open folder"), Variant::Outline);
        if open.clicked() && !simulate {
            self.problem = open_folder(&dir.path).err();
        }
        let items = tree.items(self.at);
        let mut bar = row().full_width().height(18.0).gap(2.0).rounded(6.0).clip();
        for (n, (_, bytes)) in items.iter().take(colors().len()).enumerate() {
            let share = *bytes as f32 / dir.bytes.max(1) as f32;
            bar = bar.child(
                div()
                    .full_height()
                    .width(Length::Fraction(share * 0.98))
                    .background(colors()[n]),
            );
        }
        bar = bar.child(div().grow(1.0).full_height().background(p.field));

        let mut list = panel().clip();
        for (n, (item, bytes)) in items.iter().take(MOST).enumerate() {
            let (name, glyph, detail) = match item {
                Item::Dir(at) => {
                    let dir = &tree.dirs[*at];
                    let name = dir.path.file_name().unwrap_or(dir.path.as_os_str());
                    let detail = if dir.closed {
                        tr!("Only the administrator can look inside")
                    } else {
                        trn!(dir.files, "{n} file", "{n} files")
                    };
                    (name.to_string_lossy().into_owned(), UiIcon::Folder, detail)
                }
                Item::File(path, _) => {
                    let name = path.file_name().unwrap_or(path.as_os_str());
                    (
                        name.to_string_lossy().into_owned(),
                        UiIcon::File,
                        String::new(),
                    )
                }
                Item::Small(files, _) => (
                    trn!(*files, "{n} smaller file", "{n} smaller files"),
                    UiIcon::Files,
                    String::new(),
                ),
            };
            let share = *bytes as f32 / dir.bytes.max(1) as f32;
            let tint = colors().get(n).copied().unwrap_or(p.muted);
            let gauge = row()
                .width(140.0)
                .height(6.0)
                .rounded(3.0)
                .clip()
                .background(p.field)
                .child(
                    div()
                        .full_height()
                        .width(Length::Fraction(share.min(1.0)))
                        .background(tint),
                );
            let mut line = row()
                .id(ElementId::new(&format!("item {n}")))
                .full_width()
                .gap(12.0)
                .padding_xy(16.0, 10.0)
                .align_center()
                .child(ui_icon(glyph, 18.0))
                .child(
                    row()
                        .grow(1.0)
                        .gap(10.0)
                        .align_center()
                        .clip()
                        .child(label(name).text_size(13.5).truncate())
                        .child(muted(&detail).text_size(12.0).nowrap()),
                )
                .child(gauge)
                .child(label(size_text(*bytes)).text_size(13.0).width(76.0));
            if n > 0 {
                list = list.child(div().full_width().height(1.0).background(p.line));
            }
            if let Item::Dir(at) = item
                && !tree.dirs[*at].closed
            {
                line = line.focusable().hover(Visual::background(p.field));
                if line.clicked() {
                    self.at = *at;
                    cx.request_redraw();
                }
            }
            list = list.child(line);
        }
        if items.is_empty() {
            list = list.child(
                row()
                    .padding(16.0)
                    .child(muted(&tr!("This folder is empty."))),
            );
        } else if items.len() > MOST {
            let more = trn!(
                (items.len() - MOST) as u64,
                "And {n} smaller one.",
                "And {n} smaller ones."
            );
            list = list.child(row().padding(16.0).child(muted(&more)));
        }

        let mut summary = trn!(
            dir.files,
            "{size} in {n} file.",
            "{size} in {n} files.",
            size = size_text(dir.bytes),
        );
        if let Some((free, all)) = space.filter(|_| self.at == 0) {
            let used = all.saturating_sub(free);
            let hidden = used.saturating_sub(dir.bytes);
            let extra = if dir.bytes > used + used / 20 {
                tr!(
                    "The drive has {used} of {total} in use; compressed files and copies that \
                     share their contents take less than shown.",
                    used = size_text(used),
                    total = size_text(all),
                )
            } else if hidden > 1_000_000_000 {
                tr!(
                    "The drive has {used} of {total} in use; {hidden} is in snapshots or folders \
                     only the administrator can read.",
                    used = size_text(used),
                    total = size_text(all),
                    hidden = size_text(hidden),
                )
            } else {
                tr!(
                    "The drive has {used} of {total} in use.",
                    used = size_text(used),
                    total = size_text(all),
                )
            };
            summary.push(' ');
            summary.push_str(&extra);
        }
        column()
            .full_width()
            .gap(12.0)
            .child(
                row()
                    .full_width()
                    .gap(8.0)
                    .align_center()
                    .child(crumbs)
                    .child(open),
            )
            .child(bar)
            .child(muted(&summary))
            .child(list)
    }
}
