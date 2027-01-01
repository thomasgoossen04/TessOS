//! What the window asks before it changes a drive.

use g1::ui::{Cx, Element, TextField, column, label, row};
use g1::uic::{
    Size, Variant, btn, checkbox, current_theme, dialog_card, field, modal_backdrop, muted,
    radio_group, select_scrolling, slider, text_field, tr,
};
use tess_disks::size_text;

use super::Disks;
use crate::model::{Disk, MIB, Part, Volume};
use crate::ops::{self, Format, Fs, NewTable, Op, label_problem};

const GB: f64 = 1e9;

/// A size typed in GB, with a slider.
pub(super) struct SizeField {
    text: TextField,
    least: u64,
    most: u64,
}

impl SizeField {
    fn new(least: u64, most: u64, now: u64) -> SizeField {
        let mut size = SizeField {
            text: TextField::default(),
            least,
            most,
        };
        size.set(now);
        size
    }

    fn set(&mut self, bytes: u64) {
        self.text.set_text(gigabytes(bytes));
    }

    /// The bytes that are typed, in whole MiB. What reads like an end of the range is that end.
    fn bytes(&self) -> Option<u64> {
        let typed = self.text.text.trim().replace(',', ".");
        for end in [self.most, self.least] {
            if typed == gigabytes(end) {
                return Some(end);
            }
        }
        let bytes = (typed.parse::<f64>().ok()? * GB) as u64 / MIB * MIB;
        (self.least..=self.most).contains(&bytes).then_some(bytes)
    }

    fn render(&mut self, title: &str) -> Element {
        let hint = tr!(
            "Between {min} and {max} GB.",
            min = gigabytes(self.least),
            max = gigabytes(self.most),
        );
        let span = (self.most - self.least) as f64;
        let at = self.bytes().unwrap_or(self.most) - self.least;
        let was = if span > 0.0 {
            (at as f64 / span) as f32
        } else {
            1.0
        };
        let mut now = was;
        let bar = slider("disks-size", &mut now, 0.0, 1.0);
        if (now - was).abs() > f32::EPSILON {
            let bytes = self.least + (f64::from(now) * span) as u64 / MIB * MIB;
            self.set(if now >= 1.0 { self.most } else { bytes });
        }
        let input = text_field(&mut self.text).width(110.0);
        let line = row()
            .full_width()
            .gap(12.0)
            .align_center()
            .child(bar.grow(1.0))
            .child(input)
            .child(muted(&tr!("GB")));
        field(title, &hint, line)
    }
}

fn gigabytes(bytes: u64) -> String {
    let gb = bytes as f64 / GB;
    if gb >= 100.0 {
        format!("{gb:.0}")
    } else {
        format!("{gb:.2}")
    }
}

/// What a new volume is to be.
pub(super) struct Form {
    fs: usize,
    open: bool,
    label: TextField,
    encrypt: bool,
    passphrase: TextField,
    again: TextField,
}

fn secret(hint: String) -> TextField {
    TextField::default().with_placeholder(hint).with_secret()
}

impl Form {
    fn new(fs: Fs, label: &str) -> Form {
        let mut name = TextField::default().with_placeholder(tr!("Name"));
        name.set_text(label);
        Form {
            fs: Fs::ALL.iter().position(|f| *f == fs).unwrap_or(0),
            open: false,
            label: name,
            encrypt: false,
            passphrase: secret(tr!("Passphrase")),
            again: secret(tr!("Passphrase again")),
        }
    }

    fn fs(&self) -> Fs {
        Fs::ALL[self.fs]
    }

    fn format(&self) -> Format {
        Format {
            fs: self.fs(),
            label: self.label.text.trim().to_owned(),
            passphrase: self.encrypt.then(|| self.passphrase.text.clone()),
        }
    }

    fn problem(&self, room: u64) -> Option<String> {
        if room < self.fs().least() {
            let least = size_text(self.fs().least());
            return Some(tr!(
                "{fs} needs at least {least}.",
                fs = self.fs().name(),
                least = least,
            ));
        }
        let fs = self.fs().name().to_lowercase();
        let fs = if fs == "fat32" { "vfat" } else { &fs };
        if let Some(problem) = label_problem(fs, self.label.text.trim()) {
            return Some(problem);
        }
        if self.encrypt {
            return new_passphrase(&self.passphrase, &self.again);
        }
        None
    }

    fn render(&mut self) -> Element {
        let names = Fs::ALL.map(Fs::name);
        let kinds = select_scrolling("disks-fs", &names, &mut self.fs, &mut self.open, 5);
        let mut form = column()
            .full_width()
            .gap(12.0)
            .child(field(&tr!("Name"), "", text_field(&mut self.label)))
            .child(field(&tr!("File system"), &self.fs().hint(), kinds))
            .child(checkbox(
                &tr!("Encrypt it with a passphrase"),
                &mut self.encrypt,
            ));
        if self.encrypt {
            form = form
                .child(muted(&tr!(
                    "Only Linux opens it. Without the passphrase the files are lost."
                )))
                .child(text_field(&mut self.passphrase))
                .child(text_field(&mut self.again));
        }
        form
    }
}

fn new_passphrase(passphrase: &TextField, again: &TextField) -> Option<String> {
    if passphrase.text.chars().count() < 8 {
        Some(tr!("Use at least 8 characters for the passphrase."))
    } else if passphrase.text != again.text {
        Some(tr!("The two passphrases are not the same."))
    } else {
        None
    }
}

pub(super) enum Dialog {
    Create {
        disk: Box<Disk>,
        offset: u64,
        size: SizeField,
        form: Form,
    },
    Format {
        disk: Box<Disk>,
        volume: Box<Volume>,
        form: Form,
        sure: bool,
    },
    Erase {
        disk: Box<Disk>,
        form: Form,
        choice: usize,
        sure: bool,
    },
    Delete {
        disk: Box<Disk>,
        volume: Box<Volume>,
        sure: bool,
    },
    Resize {
        disk: Box<Disk>,
        volume: Box<Volume>,
        size: SizeField,
        passphrase: TextField,
    },
    Unlock(Box<Volume>, TextField),
    Passphrase {
        volume: Box<Volume>,
        old: TextField,
        new: TextField,
        again: TextField,
    },
    Rename(Box<Volume>, TextField),
    Repair(Box<Volume>),
}

impl Dialog {
    pub(super) fn create(disk: &Disk, part: &Part) -> Dialog {
        Dialog::Create {
            disk: Box::new(disk.clone()),
            offset: part.offset,
            size: SizeField::new((16 * MIB).min(part.size), part.size, part.size),
            form: Form::new(usual(disk), ""),
        }
    }

    pub(super) fn format(disk: &Disk, volume: &Volume) -> Dialog {
        Dialog::Format {
            form: Form::new(usual(disk), &volume.content().label),
            disk: Box::new(disk.clone()),
            volume: Box::new(volume.clone()),
            sure: false,
        }
    }

    pub(super) fn erase(disk: &Disk) -> Dialog {
        Dialog::Erase {
            form: Form::new(usual(disk), ""),
            disk: Box::new(disk.clone()),
            choice: 0,
            sure: false,
        }
    }

    #[cfg(test)]
    pub(super) fn encrypt(&mut self) {
        if let Dialog::Erase { form, .. } = self {
            form.encrypt = true;
        }
    }

    pub(super) fn delete(disk: &Disk, volume: &Volume) -> Dialog {
        Dialog::Delete {
            disk: Box::new(disk.clone()),
            volume: Box::new(volume.clone()),
            sure: false,
        }
    }

    pub(super) fn resize(disk: &Disk, volume: &Volume) -> Dialog {
        let most = volume.size + disk.room_behind(volume);
        let least = if ops::shrinkable(volume) {
            let used = volume.content().space.map_or(0, |(free, all)| all - free);
            // Room for the file system itself and for moving what is in the way.
            (used + used / 10 + 256 * MIB).min(volume.size) / MIB * MIB
        } else {
            volume.size
        };
        Dialog::Resize {
            size: SizeField::new(least, most, volume.size),
            disk: Box::new(disk.clone()),
            volume: Box::new(volume.clone()),
            passphrase: secret(tr!("Passphrase")),
        }
    }

    pub(super) fn unlock(volume: &Volume) -> Dialog {
        Dialog::Unlock(Box::new(volume.clone()), secret(tr!("Passphrase")))
    }

    pub(super) fn passphrase(volume: &Volume) -> Dialog {
        Dialog::Passphrase {
            volume: Box::new(volume.clone()),
            old: secret(tr!("Passphrase now")),
            new: secret(tr!("New passphrase")),
            again: secret(tr!("New passphrase again")),
        }
    }

    pub(super) fn rename(volume: &Volume) -> Dialog {
        let mut name = TextField::default().with_placeholder(tr!("Name"));
        name.set_text(volume.content().label.clone());
        Dialog::Rename(Box::new(volume.clone()), name)
    }
}

/// What most people want on such a drive: one that is carried around works everywhere.
fn usual(disk: &Disk) -> Fs {
    if disk.removable { Fs::Exfat } else { Fs::Btrfs }
}

/// What a dialog shows, and what it would do.
struct Shown {
    title: String,
    text: String,
    body: Element,
    word: String,
    danger: bool,
    /// Why it can't be done as it is filled in; empty while nothing was typed.
    problem: Option<String>,
    op: Option<Op>,
}

fn lost(what: &str, sure: &mut bool) -> Element {
    checkbox(
        &tr!("Everything on {what} may be lost for good", what = what),
        sure,
    )
}

fn show(dialog: &mut Dialog) -> Shown {
    match dialog {
        Dialog::Create {
            disk,
            offset,
            size,
            form,
        } => {
            let room = size.bytes();
            let body = column()
                .full_width()
                .gap(12.0)
                .child(size.render(&tr!("Size")))
                .child(form.render());
            let problem = match room {
                None => Some(tr!("That size doesn't fit.")),
                Some(room) => form.problem(room),
            };
            Shown {
                title: tr!("New partition"),
                text: tr!("In the free space on {disk}.", disk = disk.name),
                body,
                word: tr!("Create"),
                danger: false,
                op: room.filter(|_| problem.is_none()).map(|size| Op::Create {
                    disk: (**disk).clone(),
                    offset: *offset,
                    size,
                    format: form.format(),
                }),
                problem,
            }
        }
        Dialog::Format {
            disk,
            volume,
            form,
            sure,
        } => {
            let name = volume.name();
            let body = column()
                .full_width()
                .gap(12.0)
                .child(form.render())
                .child(lost(&name, sure));
            let problem = form.problem(volume.size);
            Shown {
                title: tr!("Format {name}?", name = name),
                text: about(disk, volume),
                body,
                word: tr!("Format"),
                danger: true,
                op: (*sure && problem.is_none())
                    .then(|| Op::Format((**disk).clone(), (**volume).clone(), form.format())),
                problem,
            }
        }
        Dialog::Erase {
            disk,
            form,
            choice,
            sure,
        } => {
            let c0 = tr!("One partition for everything");
            let c1 = tr!("No partitions yet (GPT)");
            let c2 = tr!("No partitions yet (MBR, for old devices)");
            let choices = [c0.as_str(), c1.as_str(), c2.as_str()];
            let mut body =
                column()
                    .full_width()
                    .gap(12.0)
                    .child(radio_group("disks-erase", &choices, choice));
            let mut problem = None;
            if *choice == 0 {
                body = body.child(form.render());
                problem = form.problem(disk.size.saturating_sub(2 * MIB));
            }
            body = body.child(lost(&disk.name, sure));
            let table = if *choice == 2 {
                NewTable::Dos
            } else {
                NewTable::Gpt
            };
            let format = (*choice == 0).then(|| form.format());
            let names: Vec<String> = disk.volumes().map(Volume::name).collect();
            let text = if names.is_empty() {
                format!("{}, {}.", size_text(disk.size), disk.device)
            } else {
                let names = names.join(", ");
                tr!(
                    "{size}, {device}. On it now: {names}.",
                    size = size_text(disk.size),
                    device = disk.device,
                    names = names,
                )
            };
            Shown {
                title: tr!("Erase {disk}?", disk = disk.name),
                text,
                body,
                word: tr!("Erase"),
                danger: true,
                op: (*sure && problem.is_none())
                    .then(|| Op::Erase((**disk).clone(), table, format)),
                problem,
            }
        }
        Dialog::Delete { disk, volume, sure } => {
            let name = volume.name();
            Shown {
                title: tr!("Delete {name}?", name = name),
                text: about(disk, volume),
                body: lost(&name, sure),
                word: tr!("Delete"),
                danger: true,
                problem: None,
                op: sure.then(|| Op::Delete((**disk).clone(), (**volume).clone())),
            }
        }
        Dialog::Resize {
            disk,
            volume,
            size,
            passphrase,
        } => {
            let mut body = column()
                .full_width()
                .gap(12.0)
                .child(size.render(&tr!("New size")));
            let bytes = size.bytes();
            let mut problem = bytes.is_none().then(|| tr!("That size isn't possible."));
            if volume.content().space.is_none() && ops::shrinkable(volume) {
                body = body.child(muted(&tr!(
                    "Mount it first to see how small it can get. It is refused when the files \
                     don't fit."
                )));
            }
            if volume.inner.is_some() {
                body = body.child(field(&tr!("Passphrase"), "", text_field(passphrase)));
                if passphrase.text.is_empty() {
                    problem.get_or_insert_with(|| tr!("Enter its passphrase."));
                }
            }
            let changed = bytes.filter(|b| b.abs_diff(volume.size) >= MIB);
            let shrinks = bytes.is_some_and(|b| b < volume.size);
            Shown {
                title: tr!("Resize {name}", name = volume.name()),
                text: if shrinks {
                    tr!(
                        "The files stay. Have a backup, keep the computer on, and expect it to \
                         take long on a full drive."
                    )
                } else {
                    tr!("The files stay. It can grow into the free space right behind it.")
                },
                body,
                word: tr!("Resize"),
                danger: false,
                op: changed
                    .filter(|_| problem.is_none())
                    .map(|size| Op::Resize {
                        disk: (**disk).clone(),
                        volume: (**volume).clone(),
                        size,
                        passphrase: passphrase.text.clone(),
                    }),
                problem,
            }
        }
        Dialog::Unlock(volume, passphrase) => Shown {
            title: tr!("Unlock {name}", name = volume.name()),
            text: format!("{}, {}.", size_text(volume.size), volume.device),
            body: text_field(passphrase),
            word: tr!("Unlock"),
            danger: false,
            problem: None,
            op: (!passphrase.text.is_empty())
                .then(|| Op::Unlock((**volume).clone(), passphrase.text.clone())),
        },
        Dialog::Passphrase {
            volume,
            old,
            new,
            again,
        } => {
            let problem = new_passphrase(new, again);
            Shown {
                title: tr!("Change the passphrase of {name}", name = volume.name()),
                text: tr!("What was encrypted stays as it is."),
                body: column()
                    .full_width()
                    .gap(10.0)
                    .child(text_field(old))
                    .child(text_field(new))
                    .child(text_field(again)),
                word: tr!("Change"),
                danger: false,
                op: (problem.is_none() && !old.text.is_empty()).then(|| Op::Passphrase {
                    volume: (**volume).clone(),
                    old: old.text.clone(),
                    new: new.text.clone(),
                }),
                problem: problem.filter(|_| !new.text.is_empty()),
            }
        }
        Dialog::Rename(volume, name) => {
            let problem = label_problem(&volume.content().fs, name.text.trim());
            Shown {
                title: tr!("Rename {name}", name = volume.name()),
                text: tr!("The name shows in the file browser, here and on other computers."),
                body: text_field(name),
                word: tr!("Rename"),
                danger: false,
                op: problem
                    .is_none()
                    .then(|| Op::Label((**volume).clone(), name.text.trim().to_owned())),
                problem,
            }
        }
        Dialog::Repair(volume) => Shown {
            title: tr!("Repair {name}?", name = volume.name()),
            text: tr!(
                "Copy what you need from it first, if you can. Repairing a drive that is badly \
                 damaged can lose files."
            ),
            body: column(),
            word: tr!("Repair"),
            danger: false,
            problem: None,
            op: Some(Op::Repair((**volume).clone())),
        },
    }
}

fn about(disk: &Disk, volume: &Volume) -> String {
    tr!(
        "{fs} of {size} ({device}) on {disk}.",
        fs = volume.fs_name(),
        size = size_text(volume.size),
        device = volume.device,
        disk = disk.name,
    )
}

impl Disks {
    pub(super) fn dialogs(&mut self, cx: &mut Cx) -> Option<Element> {
        let dialog = self.dialog.as_mut()?;
        let shown = show(dialog);
        let ready = shown.op.is_some();
        let cancel = btn(&tr!("Cancel"), Variant::Outline, Size::Md).id("disks-no");
        let variant = if shown.danger {
            Variant::Danger
        } else {
            Variant::Primary
        };
        let confirm = btn(&shown.word, variant, Size::Md)
            .id("disks-yes")
            .disabled(!ready);
        let entered = !shown.danger
            && cx
                .key_presses()
                .iter()
                .any(|press| press.key == g1::ui::Key::Enter);
        let go = ready && (confirm.clicked() || entered);
        let mut open = !cancel.clicked() && !go;
        let mut body = column().full_width().gap(12.0).child(shown.body);
        if let Some(problem) = shown.problem {
            let danger = current_theme().palette.danger;
            body = body.child(label(problem).text_size(12.5).text_color(danger));
        }
        let footer = row().gap(8.0).child(cancel).child(confirm);
        let card = dialog_card(&shown.title, &shown.text, body, footer);
        let overlay = modal_backdrop(card, &mut open);
        if !open {
            self.dialog = None;
            cx.request_redraw();
        }
        if go && let Some(op) = shown.op {
            self.start(cx, op);
        }
        Some(overlay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_typed_in_gigabytes() {
        let mut size = SizeField::new(MIB, 68_123 * MIB, 68_123 * MIB);
        assert_eq!(size.bytes(), Some(68_123 * MIB));
        size.text.set_text("20,5");
        let bytes = size.bytes().expect("a size");
        assert!(bytes.is_multiple_of(MIB) && 20_500_000_000 - bytes < MIB);
        for wrong in ["", "x", "-1", "500", "NaN"] {
            size.text.set_text(wrong);
            assert_eq!(size.bytes(), None, "{wrong}");
        }
    }

    #[test]
    fn a_form_says_what_is_wrong() {
        let mut form = Form::new(Fs::Fat, "HOLIDAY");
        assert_eq!(form.problem(100 * MIB), None);
        assert!(form.problem(MIB).is_some());
        form.label.set_text("a name that is too long");
        assert!(form.problem(100 * MIB).is_some());
        form.label.set_text("");
        form.encrypt = true;
        form.passphrase.set_text("long enough");
        assert!(form.problem(100 * MIB).is_some());
        form.again.set_text("long enough");
        assert_eq!(form.problem(100 * MIB), None);
        assert!(form.format().passphrase.is_some());
    }
}
