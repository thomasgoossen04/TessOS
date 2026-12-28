//! A drive: a map of what is on it, and the chosen part with what can be done with it.

use g1::ui::{Color, Cx, Element, ElementId, Visual, column, div, label, row};
use g1::uic::{
    Tone, UiIcon, Variant, badge, callout, current_theme, heading, kv_text, muted, switch_toggle,
    tr, trn, ui_icon, ui_icon_button, ui_icon_styled,
};
use tess_disks::size_text;

use super::dialogs::Dialog;
use super::{Disks, button, drive_icon, meter, open_folder, panel};
use crate::model::{Disk, Health, Holds, Kind, Medium, Part, Table, Volume};
use crate::ops::{self, Op};

fn color(volume: &Volume) -> Color {
    let p = current_theme().palette;
    match volume.holds {
        _ if !volume.protected.is_empty() => p.accent,
        Holds::Secret => p.warning,
        Holds::Files => p.success,
        _ => p.muted,
    }
}

fn icon(volume: &Volume) -> UiIcon {
    match volume.holds {
        _ if volume.locked() => UiIcon::Lock,
        Holds::Secret => UiIcon::Unlock,
        _ => UiIcon::Database,
    }
}

fn health_text(health: &Health) -> (String, Tone) {
    let mut facts = Vec::new();
    if health.celsius > 0 {
        facts.push(tr!("{celsius} °C", celsius = health.celsius));
    }
    if health.hours > 0 {
        let days = health.hours / 24;
        facts.push(trn!(days, "{n} day in use", "{n} days in use"));
    }
    if let Some(worn) = health.worn {
        facts.push(tr!("{worn}% worn", worn = worn));
    }
    if let Some(written) = health.written {
        facts.push(tr!("{size} written", size = size_text(written)));
    }
    if health.bad_sectors > 0 {
        facts.push(trn!(
            health.bad_sectors,
            "{n} bad sector",
            "{n} bad sectors"
        ));
    }
    let tone = if health.failing {
        Tone::Danger
    } else if health.bad_sectors > 0 || health.worn.is_some_and(|w| w >= 90) {
        Tone::Warning
    } else {
        Tone::Success
    };
    (facts.join(" · "), tone)
}

impl Disks {
    pub(super) fn drive(&mut self, cx: &mut Cx, disk: &Disk) -> Element {
        let mut page = column().full_width().gap(18.0).child(self.header(cx, disk));
        if let Some(health) = disk.health.as_ref().filter(|h| h.failing) {
            let (facts, _) = health_text(health);
            page = page.child(callout(
                &tr!("This drive is about to fail"),
                &tr!("Copy what you need from it now. {facts}", facts = facts),
                Tone::Danger,
            ));
        }
        page = page.child(self.map(disk));
        match self.chosen_part(disk).cloned() {
            Some(part) => page.child(self.part(cx, disk, &part)),
            None => page,
        }
    }

    fn header(&mut self, cx: &mut Cx, disk: &Disk) -> Element {
        let busy = self.running.is_some();
        let kind = match (disk.medium, disk.bus.as_str()) {
            (Medium::Ssd, _) => tr!("SSD"),
            (Medium::HardDisk, _) => tr!("Hard disk"),
            (Medium::Usb, _) => tr!("USB drive"),
            (Medium::Card, _) => tr!("Memory card"),
            (Medium::Other, _) => tr!("Drive"),
        };
        let table = match &disk.table {
            Table::None => tr!("No partitions"),
            Table::Gpt => "GPT".into(),
            Table::Dos => "MBR".into(),
            Table::Other(kind) => kind.clone(),
        };
        let facts = format!(
            "{kind} · {} · {} · {table}",
            size_text(disk.size),
            disk.device
        );
        let mut text = column()
            .grow(1.0)
            .gap(4.0)
            .child(heading(&disk.name, 2).truncate())
            .child(muted(&facts));
        if let Some(health) = &disk.health {
            let (facts, tone) = health_text(health);
            let word = match tone {
                Tone::Danger => tr!("Failing"),
                Tone::Warning => tr!("Wearing out"),
                _ => tr!("Healthy"),
            };
            text = text.child(
                row()
                    .gap(8.0)
                    .align_center()
                    .child(badge(&word, tone))
                    .child(muted(&facts).text_size(12.0)),
            );
        }
        let mut actions = row().gap(8.0);
        if disk.removable && !disk.protected() {
            let eject = button("eject", &tr!("Eject"), Variant::Outline).disabled(busy);
            if eject.clicked() && !busy {
                self.start(cx, Op::Eject(disk.clone()));
            }
            actions = actions.child(eject);
        }
        let stuck = busy || disk.protected() || disk.read_only;
        let erase = button("erase", &tr!("Erase drive"), Variant::Outline).disabled(stuck);
        if erase.clicked() && !stuck {
            self.dialog = Some(Dialog::erase(disk));
        }
        row()
            .full_width()
            .gap(14.0)
            .align_center()
            .child(ui_icon(drive_icon(disk.medium), 34.0))
            .child(text)
            .child(actions.child(erase))
    }

    /// The parts side by side, as wide as they are large. A small one stays wide enough to click.
    fn map(&mut self, disk: &Disk) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let mut bar = row().full_width().gap(4.0).height(96.0);
        for part in &disk.parts {
            let active = self.part == Some(part.offset);
            let share = part.size as f32 / disk.size.max(1) as f32;
            let (name, tint, used) = match &part.kind {
                Kind::Free => (tr!("Free"), p.muted, None),
                Kind::Volume(volume) => (volume.name(), color(volume), volume.content().space),
            };
            let mut inside = column()
                .grow(1.0)
                .gap(2.0)
                .child(label(name).text_size(12.5).medium().truncate())
                .child(muted(&size_text(part.size)).text_size(11.5).truncate())
                .child(div().grow(1.0));
            if let Some((free, all)) = used {
                inside = inside.child(meter(all.saturating_sub(free), all));
            }
            let mut block = column()
                .id(ElementId::new(&format!("part {}", part.offset)))
                .width(0.0)
                .min_width(64.0)
                .grow(share.max(0.001))
                .full_height()
                .padding(10.0)
                .clip()
                .rounded(t.style.radius.min(10.0))
                .hover(Visual::default().with_border(p.accent.with_alpha(0.7)))
                .focusable()
                .child(inside);
            block = if part.kind == Kind::Free {
                block
                    .border(1.5, if active { p.accent } else { p.border })
                    .dashed()
            } else {
                block
                    .background(tint.with_alpha(if active { 0.24 } else { 0.12 }))
                    .border(
                        1.5,
                        if active {
                            p.accent
                        } else {
                            tint.with_alpha(0.4)
                        },
                    )
            };
            if block.clicked() {
                self.part = Some(part.offset);
            }
            bar = bar.child(block);
        }
        bar
    }

    fn part(&mut self, cx: &mut Cx, disk: &Disk, part: &Part) -> Element {
        match &part.kind {
            Kind::Free => self.free(disk, part),
            Kind::Volume(volume) => self.volume(cx, disk, volume),
        }
    }

    fn free(&mut self, disk: &Disk, part: &Part) -> Element {
        let blank = disk.table == Table::None;
        let stuck = self.running.is_some() || disk.read_only;
        let (text, word) = if blank {
            (
                tr!("Nothing is on this drive. Set it up to put files on it."),
                tr!("Set up drive"),
            )
        } else {
            (
                tr!(
                    "No partition uses this space. A new one can take it, or the partition in \
                     front of it can grow into it."
                ),
                tr!("New partition"),
            )
        };
        let make = button("create", &word, Variant::Primary).disabled(stuck);
        if make.clicked() && !stuck {
            self.dialog = Some(if blank {
                Dialog::erase(disk)
            } else {
                Dialog::create(disk, part)
            });
        }
        panel().padding(18.0).gap(12.0).children([
            heading(&tr!("{size} free", size = size_text(part.size)), 3),
            muted(&text),
            row().child(make),
        ])
    }

    fn volume(&mut self, cx: &mut Cx, disk: &Disk, volume: &Volume) -> Element {
        let busy = self.running.is_some();
        let content = volume.content();
        let mut head = row()
            .gap(10.0)
            .align_center()
            .child(ui_icon_styled(icon(volume), 20.0, color(volume)))
            .child(heading(&volume.name(), 3).truncate());
        if content.holds == Holds::Files && !volume.locked() {
            let edit = ui_icon_button("rename", UiIcon::Edit, Variant::Ghost, g1::uic::Size::Sm)
                .disabled(busy);
            if edit.clicked() && !busy {
                self.dialog = Some(Dialog::rename(volume));
            }
            head = head.child(edit);
        }
        let mut card = panel().padding(18.0).gap(14.0).child(head);
        if let Some((free, all)) = content.space {
            let used = all.saturating_sub(free);
            card = card.child(
                column()
                    .full_width()
                    .gap(6.0)
                    .child(meter(used, all))
                    .child(muted(&tr!(
                        "{used} used, {free} free of {total}",
                        used = size_text(used),
                        free = size_text(free),
                        total = size_text(all),
                    ))),
            );
        }
        card = card.child(facts(volume));
        card = card.child(self.main_actions(cx, volume, busy));
        if content.holds == Holds::Files
            && volume.inner.is_none()
            && volume.protected.is_empty()
            && !disk.removable
        {
            card = card.child(self.at_start(cx, volume, busy));
        }
        let mut page = column().full_width().gap(14.0).child(card);
        if !volume.protected.is_empty() {
            let text = tr!(
                "{reason} So it can't be erased, unmounted or made smaller.",
                reason = volume.protected
            );
            page = page.child(callout(&tr!("Protected"), &text, Tone::Neutral));
        }
        page.child(self.changes(cx, disk, volume, busy))
    }

    /// Opening the volume and closing it.
    fn main_actions(&mut self, cx: &mut Cx, volume: &Volume, busy: bool) -> Element {
        let mut actions = row().gap(8.0);
        let free = volume.protected.is_empty();
        if volume.locked() {
            let unlock = button("unlock", &tr!("Unlock"), Variant::Primary).disabled(busy);
            if unlock.clicked() && !busy {
                self.dialog = Some(Dialog::unlock(volume));
            }
            return actions.child(unlock);
        }
        if let Some(mount) = volume.mounted() {
            let open = button("open", &tr!("Open folder"), Variant::Primary);
            if open.clicked() && !self.simulate {
                self.problem = open_folder(mount).err();
            }
            let look = button("usage", &tr!("Show disk usage"), Variant::Outline);
            if look.clicked() {
                self.show_space(mount.to_owned());
            }
            actions = actions.child(open).child(look);
            if free {
                let unmount = button("unmount", &tr!("Unmount"), Variant::Outline).disabled(busy);
                if unmount.clicked() && !busy {
                    self.start(cx, Op::Unmount(volume.clone()));
                }
                actions = actions.child(unmount);
            }
        } else if volume.content().holds == Holds::Files {
            let mount = button("mount", &tr!("Mount"), Variant::Primary).disabled(busy);
            if mount.clicked() && !busy {
                self.start(cx, Op::Mount(volume.clone()));
            }
            actions = actions.child(mount);
        } else if volume.holds == Holds::Swap {
            let word = if volume.swap_on {
                tr!("Stop using it")
            } else {
                tr!("Use as swap")
            };
            let swap = button("swap", &word, Variant::Outline).disabled(busy);
            if swap.clicked() && !busy {
                self.start(cx, Op::Swap(volume.clone(), !volume.swap_on));
            }
            actions = actions.child(swap);
        }
        if volume.inner.is_some() && free {
            let lock = button("lock", &tr!("Lock"), Variant::Outline).disabled(busy);
            if lock.clicked() && !busy {
                self.start(cx, Op::Lock(volume.clone()));
            }
            actions = actions.child(lock);
        }
        actions
    }

    fn at_start(&mut self, cx: &mut Cx, volume: &Volume, busy: bool) -> Element {
        let was = !volume.configured.is_empty();
        let mut on = was;
        let toggle = row()
            .id(ElementId::new("at-start"))
            .child(switch_toggle("", &mut on))
            .disabled(busy);
        if on != was && !busy {
            self.start(cx, Op::AtStart(volume.clone(), on));
        }
        row()
            .full_width()
            .gap(12.0)
            .align_center()
            .child(
                column()
                    .grow(1.0)
                    .gap(2.0)
                    .child(label(tr!("Mount when the computer starts")).text_size(13.5))
                    .child(muted(&tr!(
                        "The drive gets a fixed folder in /mnt, for games and backups."
                    ))),
            )
            .child(toggle)
    }

    /// What changes the drive, with what each would do.
    fn changes(&mut self, cx: &mut Cx, disk: &Disk, volume: &Volume, busy: bool) -> Element {
        let free = volume.protected.is_empty();
        let stuck = busy || disk.read_only;
        let room = disk.room_behind(volume);
        let mut actions = row().full_width().gap(8.0);
        let files = volume.content().holds == Holds::Files && !volume.locked();
        if volume.partition && ops::resizable(volume) {
            let can = !stuck && (room > 0 || ops::shrinkable(volume));
            let resize = button("resize", &tr!("Resize"), Variant::Outline).disabled(!can);
            if resize.clicked() && can {
                self.dialog = Some(Dialog::resize(disk, volume));
            }
            actions = actions.child(resize);
        }
        if files && (free || volume.mounted().is_none()) {
            let check = button("check", &tr!("Check"), Variant::Outline).disabled(stuck);
            if check.clicked() && !stuck {
                self.start(cx, Op::Check(volume.clone()));
            }
            let repair = button("repair", &tr!("Repair"), Variant::Outline).disabled(stuck);
            if repair.clicked() && !stuck {
                self.dialog = Some(Dialog::Repair(Box::new(volume.clone())));
            }
            actions = actions.child(check).child(repair);
        }
        if volume.holds == Holds::Secret {
            let change =
                button("passphrase", &tr!("Change passphrase"), Variant::Outline).disabled(stuck);
            if change.clicked() && !stuck {
                self.dialog = Some(Dialog::passphrase(volume));
            }
            actions = actions.child(change);
        }
        if free {
            let format = button("format", &tr!("Format"), Variant::Outline).disabled(stuck);
            if format.clicked() && !stuck {
                self.dialog = Some(Dialog::format(disk, volume));
            }
            actions = actions.child(format);
            if volume.partition {
                let delete = button("delete", &tr!("Delete"), Variant::Danger).disabled(stuck);
                if delete.clicked() && !stuck {
                    self.dialog = Some(Dialog::delete(disk, volume));
                }
                actions = actions.child(delete);
            }
        }
        actions
    }
}

fn facts(volume: &Volume) -> Element {
    let mut list = column()
        .full_width()
        .gap(6.0)
        .child(kv_text(&tr!("Contents"), &volume.fs_name()))
        .child(kv_text(&tr!("Size"), &size_text(volume.size)))
        .child(kv_text(&tr!("Device"), &volume.device));
    let mounts = &volume.content().mounts;
    if let Some(first) = mounts.first() {
        let text = match mounts.len() {
            1 => first.display().to_string(),
            n => trn!(
                (n - 1) as u64,
                "{path} and one more folder",
                "{path} and {n} more folders",
                path = first.display(),
            ),
        };
        list = list.child(kv_text(&tr!("Mounted at"), &text));
    } else if volume.holds == Holds::Files {
        list = list.child(kv_text(&tr!("Mounted at"), &tr!("Not mounted")));
    }
    if !volume.title.is_empty() && volume.title != volume.name() {
        list = list.child(kv_text(&tr!("Partition name"), &volume.title));
    }
    list
}
