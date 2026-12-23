//! The window: the machines and the form for a new one. Commands run on a thread. Without a home
//! the machines are samples.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use g1::ui::{Cx, Element, ElementId, TextField, View, column, label, row, scroll_y, spacer};
use g1::uic::{
    Tone, UiIcon, badge, btn_outline, btn_primary, callout, card, empty_state, field, heading,
    muted, ornate, segmented, text_field, ui_icon,
};
use tess_ui::{Appearance, section_header};

use crate::cards::{self, Card, Stage};
use crate::virt::{self, NewVm, Screen, System, Vm};

const MEMORY_GB: [u32; 4] = [4, 8, 16, 32];
const CPUS: [u32; 4] = [2, 4, 8, 12];
const DISK_GB: [u32; 4] = [32, 64, 128, 256];
/// How often the list is read again, because machines also stop by themselves.
const REFRESH: Duration = Duration::from_secs(3);

/// The form for a new machine, with indices into the choices above.
struct Form {
    name: TextField,
    iso: TextField,
    found: Vec<PathBuf>,
    system: usize,
    memory: usize,
    cpus: usize,
    disk: usize,
    /// Whether it gets the graphics card.
    card: bool,
}

impl Form {
    fn new(found: Vec<PathBuf>) -> Form {
        Form {
            name: TextField::default().with_placeholder("windows"),
            iso: TextField::default().with_placeholder("/home/alex/Downloads/Win11.iso"),
            found,
            system: 0,
            memory: 1,
            cpus: 1,
            disk: 2,
            card: false,
        }
    }

    fn vm(&self, card: Option<&Card>) -> NewVm {
        NewVm {
            name: self.name.text.trim().into(),
            iso: self.iso.text.trim().into(),
            system: System::ALL[self.system],
            memory_gb: MEMORY_GB[self.memory],
            cpus: CPUS[self.cpus],
            disk_gb: DISK_GB[self.disk],
            card: card
                .filter(|_| self.card)
                .map(|card| card.functions.clone())
                .unwrap_or_default(),
        }
    }
}

type Listed = Result<Vec<Vm>, String>;
/// The second graphics card and how far it is, or why no machine can have it.
type Second = Option<Result<(Card, Stage), String>>;

fn second(home: Option<&PathBuf>) -> Second {
    let Some(home) = home else {
        let card = Card {
            address: "0000:01:00.0".into(),
            vendor: "0x10de".into(),
            name: "GeForce RTX 5070 Ti".into(),
            functions: vec!["0000:01:00.0".into()],
        };
        return Some(Ok((card, Stage::Desktop)));
    };
    let found = cards::find()?;
    Some(found.map(|card| {
        let stage = cards::stage(home, &card);
        (card, stage)
    }))
}

pub(crate) struct Machines {
    home: Option<PathBuf>,
    look: Appearance,
    second: Second,
    vms: Vec<Vm>,
    form: Option<Form>,
    /// The machine that is asked about before it is deleted.
    deleting: Option<String>,
    /// The result of the last action, then the list as it is after it.
    job: Option<Receiver<(Result<(), String>, Listed)>>,
    busy: String,
    error: String,
    checked: Option<Instant>,
}

impl Machines {
    pub(crate) fn new(home: Option<PathBuf>, look: Appearance) -> Machines {
        let vms = if home.is_none() {
            let vm = |name: &str, running| Vm {
                name: name.into(),
                running,
                screen: Screen::Window,
            };
            vec![vm("arch-test", false), vm("windows", true)]
        } else {
            Vec::new()
        };
        Machines {
            second: second(home.as_ref()),
            home,
            look,
            vms,
            form: None,
            deleting: None,
            job: None,
            busy: String::new(),
            error: String::new(),
            checked: None,
        }
    }

    /// Runs `task` on a thread and reads the list after it. `busy` is empty for a mere refresh.
    fn run(&mut self, busy: String, task: impl FnOnce() -> Result<(), String> + Send + 'static) {
        if self.home.is_none() {
            return;
        }
        let (send, receive) = mpsc::channel();
        if !busy.is_empty() {
            self.error.clear();
        }
        self.busy = busy;
        self.job = Some(receive);
        std::thread::spawn(move || {
            let done = task();
            drop(send.send((done, virt::list(cards::in_group()))));
        });
    }

    fn poll(&mut self, cx: &mut Cx) {
        if let Some(job) = &self.job {
            match job.try_recv() {
                Err(TryRecvError::Empty) => {
                    cx.request_redraw_after(Duration::from_millis(80));
                    return;
                }
                Err(TryRecvError::Disconnected) => self.error = "The command stopped.".into(),
                Ok((done, listed)) => {
                    match listed {
                        Ok(vms) => self.vms = vms,
                        Err(error) => self.error = error,
                    }
                    if let Err(error) = done {
                        self.error = error;
                    }
                    if !self.busy.is_empty() {
                        self.second = second(self.home.as_ref());
                    }
                }
            }
            self.job = None;
            self.busy.clear();
            self.checked = Some(Instant::now());
        }
        if self.home.is_some() {
            if self.checked.is_none_or(|at| at.elapsed() >= REFRESH) {
                self.look = Appearance::load();
                self.run(String::new(), || Ok(()));
            }
            cx.request_redraw_after(REFRESH);
        }
    }

    fn idle(&self) -> bool {
        self.busy.is_empty()
    }

    fn set_running(&mut self, name: &str, running: bool) {
        if let Some(vm) = self.vms.iter_mut().find(|vm| vm.name == name) {
            vm.running = running;
        }
    }

    fn machine(&mut self, vm: &Vm) -> Element {
        let idle = self.idle();
        let id = |action: &str| ElementId::new(&format!("{action} {}", vm.name));
        let (first, second) = if vm.running {
            ("Open", "Shut down")
        } else {
            ("Start", "Delete")
        };
        let main = btn_primary(first).id(id(first)).disabled(!idle);
        let other = btn_outline(second).id(id(second)).disabled(!idle);
        let force = btn_outline("Force off").id(id("Force off")).disabled(!idle);
        let looks = match vm.screen {
            Screen::Window => None,
            _ if vm.running => None,
            Screen::Setup => Some(("Use Looking Glass", Screen::LookingGlass)),
            Screen::LookingGlass => Some(("Use the setup window", Screen::Setup)),
        };
        let looks = looks.map(|(text, screen)| {
            let button = btn_outline(text).id(id(text)).disabled(!idle);
            (button, screen)
        });
        let name = vm.name.clone();
        let target = vm.clone();
        if let Some((button, screen)) = &looks
            && button.clicked()
        {
            let screen = *screen;
            self.run(format!("Changing {name}…"), move || {
                virt::set_screen(&target, screen)
            });
            if self.home.is_none()
                && let Some(vm) = self.vms.iter_mut().find(|vm| vm.name == name)
            {
                vm.screen = screen;
            }
        } else if main.clicked() {
            let running = vm.running;
            self.run(format!("Opening {name}…"), move || {
                if !running {
                    virt::start(&target)?;
                }
                virt::open(&target)
            });
            self.simulate(&vm.name, true);
        } else if other.clicked() && vm.running {
            self.run(format!("Shutting down {name}…"), move || {
                virt::shut_down(&target)
            });
            self.simulate(&vm.name, false);
        } else if other.clicked() {
            self.deleting = Some(name);
        } else if vm.running && force.clicked() {
            self.run(format!("Turning off {name}…"), move || {
                virt::force_off(&target)
            });
            self.simulate(&vm.name, false);
        }
        let state = if vm.running {
            badge("Running", Tone::Success)
        } else {
            badge("Off", Tone::Neutral)
        };
        let mut line = row()
            .gap(10.0)
            .align_center()
            .child(ui_icon(UiIcon::Monitor, 20.0))
            .child(heading(&vm.name, 3))
            .child(state);
        if vm.has_card() {
            line = line.child(badge("Graphics card", Tone::Accent));
        }
        line = line.child(spacer());
        if let Some((button, _)) = looks {
            line = line.child(button);
        }
        if vm.running {
            line = line.child(force);
        }
        card()
            .full_width()
            .shrink(0.0)
            .child(line.child(other).child(main))
    }

    fn simulate(&mut self, name: &str, running: bool) {
        if self.home.is_none() {
            self.set_running(name, running);
        }
    }

    fn confirm_delete(&mut self, vm: &Vm) -> Element {
        let name = vm.name.as_str();
        let cancel = btn_outline("Keep it");
        let delete = btn_primary("Delete the machine and its disk");
        if cancel.clicked() {
            self.deleting = None;
        } else if delete.clicked() {
            self.deleting = None;
            let target = vm.clone();
            if let Some(home) = self.home.clone() {
                self.run(format!("Deleting {name}…"), move || {
                    virt::delete(&target, &home)
                });
            } else {
                self.vms.retain(|vm| vm.name != name);
            }
        }
        card()
            .full_width()
            .shrink(0.0)
            .gap(12.0)
            .child(section_header(
                &format!("Delete {name}?"),
                "Everything on its disk is lost. The ISO stays.",
            ))
            .child(row().gap(8.0).child(cancel).child(delete))
    }

    /// Sets the card aside for machines, or gives it back to the desktop.
    fn move_card(&mut self, card: &Card, aside: bool) {
        let Some(home) = self.home.clone() else {
            let stage = if aside { Stage::Ready } else { Stage::Desktop };
            self.second = Some(Ok((card.clone(), stage)));
            return;
        };
        let card = card.clone();
        self.run("Changing the graphics card…".into(), move || {
            if aside {
                cards::set_aside(&home, &card)
            } else {
                cards::give_back(&home)
            }
        });
    }

    /// The choice of graphics, on a computer with a second card.
    fn graphics(&mut self) -> Option<Element> {
        let idle = self.idle();
        let (card, stage) = match self.second.clone()? {
            Ok(found) => found,
            Err(why) => return Some(field("Graphics card", &why, row())),
        };
        let form = self.form.as_mut()?;
        if stage != Stage::Ready {
            form.card = false;
        }
        let back = btn_outline("Give it back to the desktop").disabled(!idle);
        let (hint, control) = match stage {
            Stage::Desktop => {
                let aside = btn_outline("Set it aside for machines").disabled(!idle);
                if aside.clicked() {
                    self.move_card(&card, true);
                }
                let hint = format!(
                    "Windows runs games at nearly full speed with the {} for itself. For that the desktop stops using it from your next login: screens plugged into it stay dark, and programs draw with the other card.",
                    card.name
                );
                (hint, row().child(aside))
            }
            Stage::NextLogin => {
                if back.clicked() {
                    self.move_card(&card, false);
                }
                let hint = format!(
                    "Log out and in again to choose the {} here. If that doesn't help, run `tess-plugins install vm` in a terminal first.",
                    card.name
                );
                (hint, row().child(back))
            }
            Stage::Ready => {
                let control = segmented("vm-card", &["Shared", &card.name], form.card.into());
                if let Some(chosen) = control.selected() {
                    form.card = chosen == 1;
                }
                if back.clicked() {
                    self.move_card(&card, false);
                }
                let hint = "With the card it needs a screen or a dummy plug on that card, and its driver and Looking Glass in Windows.";
                (hint.into(), row().gap(8.0).child(control).child(back))
            }
        };
        Some(field("Graphics card", &hint, control))
    }

    fn new_machine(&mut self) -> Option<Element> {
        self.form.as_ref()?;
        let graphics = self.graphics();
        let form = self.form.as_mut()?;
        let mut files = column().gap(6.0).child(text_field(&mut form.iso));
        for path in form.found.clone().iter().take(5) {
            let name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            let pick = btn_outline(&name).id(ElementId::new(&format!("iso {name}")));
            if pick.clicked() {
                form.iso.set_text(path.to_string_lossy());
                let guess = System::guess(&name);
                form.system = System::ALL
                    .iter()
                    .position(|s| *s == guess)
                    .unwrap_or_default();
            }
            files = files.child(row().child(pick));
        }
        let choose = |id: &str, names: &[&str], index: &mut usize| {
            let control = segmented(id, names, *index);
            if let Some(chosen) = control.selected() {
                *index = chosen;
            }
            row().child(control)
        };
        let system = choose("vm-system", &System::NAMES, &mut form.system);
        let memory = choose(
            "vm-memory",
            &["4 GB", "8 GB", "16 GB", "32 GB"],
            &mut form.memory,
        );
        let cpus = choose("vm-cpus", &["2", "4", "8", "12"], &mut form.cpus);
        let disk = choose(
            "vm-disk",
            &["32 GB", "64 GB", "128 GB", "256 GB"],
            &mut form.disk,
        );
        let name = text_field(&mut form.name);
        let found = self.second.as_ref().and_then(|found| found.as_ref().ok());
        let vm = form.vm(found.map(|(card, _)| card));
        let cancel = btn_outline("Cancel");
        let create = btn_primary("Create and start").disabled(!self.busy.is_empty());
        if cancel.clicked() {
            self.form = None;
            self.error.clear();
        } else if create.clicked() {
            let home = self.home.clone().unwrap_or_default();
            if let Err(error) = vm.arguments(&home) {
                self.error = error;
            } else if self.vms.iter().any(|known| known.name == vm.name) {
                self.error = format!("There is a machine called {} already.", vm.name);
            } else {
                self.form = None;
                if self.home.is_none() {
                    self.vms.push(Vm {
                        name: vm.name.clone(),
                        running: true,
                        screen: if vm.card.is_empty() {
                            Screen::Window
                        } else {
                            Screen::Setup
                        },
                    });
                }
                self.run(format!("Creating {}…", vm.name), move || {
                    let vm = virt::create(&vm, &home)?;
                    virt::open(&vm)
                });
            }
        }
        Some(
            card()
                .full_width()
                .shrink(0.0)
                .gap(12.0)
                .child(section_header(
                    "New machine",
                    "It starts from the ISO, and its window opens for the installer.",
                ))
                .child(field("Name", "", name))
                .child(field(
                    "ISO of the system",
                    "Microsoft offers the one of Windows on its website.",
                    files,
                ))
                .child(field("System", "", system))
                .child(field(
                    "Memory",
                    "Taken from this computer while it runs.",
                    memory,
                ))
                .child(field("Processor cores", "", cpus))
                .child(field(
                    "Disk",
                    "The most it can grow to. It starts small.",
                    disk,
                ))
                .children(graphics)
                .child(row().gap(8.0).child(cancel).child(create)),
        )
    }

    fn draw(&mut self) -> Element {
        let new = btn_primary("New machine").disabled(self.form.is_some());
        if new.clicked() {
            let downloads = self.home.as_ref().map(|home| home.join("Downloads"));
            let found = downloads.map_or_else(
                || vec!["/home/alex/Downloads/Win11.iso".into()],
                |dir| virt::isos(&dir),
            );
            self.form = Some(Form::new(found));
            if self.home.is_some() {
                self.second = second(self.home.as_ref());
            }
        }
        let mut body = column().padding(20.0).gap(12.0).child(
            row()
                .gap(10.0)
                .align_center()
                .child(heading("Virtual machines", 1))
                .child(spacer())
                .child(muted(&self.busy))
                .child(new),
        );
        if self.home.is_some() && !std::path::Path::new("/dev/kvm").exists() {
            body = body.child(callout(
                "This computer's virtualization is off",
                "Turn on SVM (AMD) or VT-x (Intel) in the firmware settings. Machines can't start without it.",
                Tone::Warning,
            ));
        }
        if !self.error.is_empty() {
            body = body.child(callout("That didn't work", &self.error, Tone::Danger));
        }
        body = body.children(self.new_machine());
        let vms = self.vms.clone();
        if let Some(vm) = vms
            .iter()
            .find(|vm| Some(&vm.name) == self.deleting.as_ref())
        {
            body = body.child(self.confirm_delete(vm));
        }
        for vm in &vms {
            body = body.child(self.machine(vm));
        }
        if vms.is_empty() && self.form.is_none() {
            body = body.child(if self.checked.is_none() {
                label("Looking for machines…")
            } else {
                empty_state(
                    "No machines",
                    "Download the ISO of a system and choose New machine.",
                    None,
                )
            });
        }
        scroll_y("machines").full_size().child(body)
    }
}

impl View for Machines {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.poll(cx);
        tess_ui::use_theme(cx, self.look.theme());
        let before = (
            self.vms.clone(),
            self.form.is_some(),
            self.deleting.clone(),
            self.job.is_some(),
            self.error.clone(),
        );
        let root = ornate(|| self.draw());
        let after = (
            self.vms.clone(),
            self.form.is_some(),
            self.deleting.clone(),
            self.job.is_some(),
            self.error.clone(),
        );
        if before != after {
            cx.request_redraw();
        }
        column()
            .full_size()
            .background(self.look.window_fill())
            .child(root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{InputEvent, MouseButton, Point, Size, Theme, Ui};
    use g1::uic::ThemePreset;

    const WINDOW: Size = Size::new(860.0, 1400.0);

    struct Zoomed<'a>(&'a mut Machines, f32);

    impl View for Zoomed<'_> {
        fn render(&mut self, cx: &mut Cx) -> Element {
            let root = self.0.render(cx);
            self.1 = cx.zoom();
            root
        }
    }

    fn click(ui: &mut Ui, app: &mut Machines, id: &str) {
        let mut zoomed = Zoomed(app, 1.0);
        for _ in 0..3 {
            ui.frame(&mut zoomed, WINDOW, 1.0, 1.0 / 60.0);
        }
        let zoom = zoomed.1;
        let r = ui
            .rect_of(ElementId::new(id))
            .or_else(|| ui.rect_of(ElementId::new(id).child(1)))
            .or_else(|| ui.rect_of(ElementId::new(id).child(0)))
            .unwrap_or_else(|| panic!("missing {id}"));
        ui.push_event(InputEvent::MouseMoved(Point::new(
            (r.x + r.width / 2.0) * zoom,
            (r.y + r.height / 2.0) * zoom,
        )));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        for _ in 0..2 {
            ui.frame(app, WINDOW, 1.0, 1.0 / 60.0);
        }
    }

    #[test]
    fn a_simulated_machine_is_created_stopped_and_deleted() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = Machines::new(None, Appearance::default());
        click(&mut ui, &mut app, "New machine");
        click(&mut ui, &mut app, "iso Win11.iso");
        click(&mut ui, &mut app, "Create and start");
        assert!(!app.error.is_empty(), "it has no name");
        let form = app.form.as_mut().expect("form stays");
        form.name.set_text("office");
        click(&mut ui, &mut app, "Create and start");
        assert!(app.form.is_none());
        click(&mut ui, &mut app, "Shut down office");
        assert!(app.vms.iter().any(|vm| vm.name == "office" && !vm.running));
        click(&mut ui, &mut app, "Delete office");
        assert_eq!(app.vms.len(), 3, "it asks first");
        click(&mut ui, &mut app, "Delete the machine and its disk");
        assert_eq!(app.vms.len(), 2);
    }

    #[test]
    fn a_card_is_set_aside_and_goes_to_a_machine() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = Machines::new(None, Appearance::default());
        click(&mut ui, &mut app, "New machine");
        click(&mut ui, &mut app, "Set it aside for machines");
        let (card, stage) = app.second.clone().expect("a card").expect("fits");
        assert_eq!(stage, Stage::Ready);
        let form = app.form.as_mut().expect("form");
        assert!(form.vm(Some(&card)).card.is_empty(), "it isn't chosen");
        form.card = true;
        form.name.set_text("office");
        form.iso.set_text("/home/alex/win.iso");
        click(&mut ui, &mut app, "Create and start");
        click(&mut ui, &mut app, "Shut down office");
        click(&mut ui, &mut app, "Use Looking Glass office");
        let screen = |app: &Machines| {
            let vm = app.vms.iter().find(|vm| vm.name == "office");
            vm.expect("office").screen
        };
        assert_eq!(screen(&app), Screen::LookingGlass);
        click(&mut ui, &mut app, "New machine");
        click(&mut ui, &mut app, "Give it back to the desktop");
        let (_, stage) = app.second.clone().expect("a card").expect("fits");
        assert_eq!(stage, Stage::Desktop);
    }

    #[test]
    fn draws_in_every_theme() {
        for preset in ThemePreset::ALL {
            let look = Appearance {
                preset,
                ..Default::default()
            };
            let mut ui = Ui::new(Theme::dark());
            let mut app = Machines::new(None, look);
            click(&mut ui, &mut app, "New machine");
        }
    }
}
