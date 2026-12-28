//! The window: the machines and the form for a new one. Commands run on a thread. Without a home
//! the machines are samples.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use g1::ui::{Cx, Element, ElementId, TextField, View, column, label, row, scroll_y, spacer};
use g1::uic::{
    Tone, UiIcon, badge, btn_outline, btn_primary, callout, card, empty_state, field, heading,
    muted, ornate, segmented, text_field, tr, ui_icon,
};
use tess_ui::{Appearance, section_header};

use crate::cards::{self, Card, Stage};
use crate::virt::{self, NewVm, Screen, Source, System, Vm};
use crate::windows::{self, Installed};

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
    /// The Windows it runs instead of an ISO.
    installed: Option<Installed>,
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
            installed: None,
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
            source: match &self.installed {
                Some(windows) => Source::Installed(windows.clone()),
                None => Source::Iso(self.iso.text.trim().into(), DISK_GB[self.disk]),
            },
            system: System::ALL[self.system],
            memory_gb: MEMORY_GB[self.memory],
            cpus: CPUS[self.cpus],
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

fn installed(home: Option<&PathBuf>) -> Vec<Result<Installed, String>> {
    if home.is_some() {
        return windows::find();
    }
    vec![Ok(Installed {
        device: "/dev/disk/by-id/ata-Samsung_SSD_870_EVO".into(),
        name: "Samsung SSD 870 EVO".into(),
        nvme: false,
        own_loader: false,
    })]
}

pub(crate) struct Machines {
    home: Option<PathBuf>,
    look: Appearance,
    second: Second,
    /// The Windows on disks of this computer, or why a machine can't have one.
    installed: Vec<Result<Installed, String>>,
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
                installed: None,
            };
            vec![vm("arch-test", false), vm("windows", true)]
        } else {
            Vec::new()
        };
        Machines {
            second: second(home.as_ref()),
            installed: installed(home.as_ref()),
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
                Err(TryRecvError::Disconnected) => self.error = tr!("The command stopped."),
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
                        self.installed = installed(self.home.as_ref());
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
        let ((first_id, first), (second_id, second)) = if vm.running {
            (("Open", tr!("Open")), ("Shut down", tr!("Shut down")))
        } else {
            (("Start", tr!("Start")), ("Delete", tr!("Delete")))
        };
        let main = btn_primary(&first).id(id(first_id)).disabled(!idle);
        let other = btn_outline(&second).id(id(second_id)).disabled(!idle);
        let force = btn_outline(&tr!("Force off"))
            .id(id("Force off"))
            .disabled(!idle);
        let looks = match vm.screen {
            Screen::Window => None,
            _ if vm.running => None,
            Screen::Setup => Some((
                "Use Looking Glass",
                tr!("Use Looking Glass"),
                Screen::LookingGlass,
            )),
            Screen::LookingGlass => Some((
                "Use the setup window",
                tr!("Use the setup window"),
                Screen::Setup,
            )),
        };
        let looks = looks.map(|(key, text, screen)| {
            let button = btn_outline(&text).id(id(key)).disabled(!idle);
            (button, screen)
        });
        let name = vm.name.clone();
        let target = vm.clone();
        if let Some((button, screen)) = &looks
            && button.clicked()
        {
            let screen = *screen;
            self.run(tr!("Changing {name}…", name = name), move || {
                virt::set_screen(&target, screen)
            });
            if self.home.is_none()
                && let Some(vm) = self.vms.iter_mut().find(|vm| vm.name == name)
            {
                vm.screen = screen;
            }
        } else if main.clicked() {
            let running = vm.running;
            self.run(tr!("Opening {name}…", name = name), move || {
                if !running {
                    virt::start(&target)?;
                }
                virt::open(&target)
            });
            self.simulate(&vm.name, true);
        } else if other.clicked() && vm.running {
            self.run(tr!("Shutting down {name}…", name = name), move || {
                virt::shut_down(&target)
            });
            self.simulate(&vm.name, false);
        } else if other.clicked() {
            self.deleting = Some(name);
        } else if vm.running && force.clicked() {
            self.run(tr!("Turning off {name}…", name = name), move || {
                virt::force_off(&target)
            });
            self.simulate(&vm.name, false);
        }
        let state = if vm.running {
            badge(&tr!("Running"), Tone::Success)
        } else {
            badge(&tr!("Off"), Tone::Neutral)
        };
        let mut line = row()
            .gap(10.0)
            .align_center()
            .child(ui_icon(UiIcon::Monitor, 20.0))
            .child(heading(&vm.name, 3))
            .child(state);
        if vm.installed.is_some() {
            line = line.child(badge(&tr!("Installed Windows"), Tone::Accent));
        }
        if vm.has_card() {
            line = line.child(badge(&tr!("Graphics card"), Tone::Accent));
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
        let cancel = btn_outline(&tr!("Keep it"));
        let (button, lost) = if vm.installed.is_some() {
            (
                tr!("Delete the machine"),
                tr!("Windows stays on its disk with everything in it."),
            )
        } else {
            (
                tr!("Delete the machine and its disk"),
                tr!("Everything on its disk is lost. The ISO stays."),
            )
        };
        let delete = btn_primary(&button);
        if cancel.clicked() {
            self.deleting = None;
        } else if delete.clicked() {
            self.deleting = None;
            let target = vm.clone();
            if let Some(home) = self.home.clone() {
                self.run(tr!("Deleting {name}…", name = name), move || {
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
            .child(section_header(&tr!("Delete {name}?", name = name), &lost))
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
        self.run(tr!("Changing the graphics card…"), move || {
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
            Err(why) => return Some(field(&tr!("Graphics card"), &why, row())),
        };
        let form = self.form.as_mut()?;
        if stage != Stage::Ready {
            form.card = false;
        }
        let back = btn_outline(&tr!("Give it back to the desktop")).disabled(!idle);
        let (hint, control) = match stage {
            Stage::Desktop => {
                let aside = btn_outline(&tr!("Set it aside for machines")).disabled(!idle);
                if aside.clicked() {
                    self.move_card(&card, true);
                }
                let hint = tr!(
                    "Windows runs games at nearly full speed with the {card} for itself. For that the desktop stops using it from your next login: screens plugged into it stay dark, and programs draw with the other card.",
                    card = card.name
                );
                (hint, row().child(aside))
            }
            Stage::NextLogin => {
                if back.clicked() {
                    self.move_card(&card, false);
                }
                let hint = tr!(
                    "Log out and in again to choose the {card} here. If that doesn't help, run `tess-plugins install vm` in a terminal first.",
                    card = card.name
                );
                (hint, row().child(back))
            }
            Stage::Ready => {
                let shared = tr!("Shared");
                let control =
                    segmented("vm-card", &[shared.as_str(), &card.name], form.card.into());
                if let Some(chosen) = control.selected() {
                    form.card = chosen == 1;
                }
                if back.clicked() {
                    self.move_card(&card, false);
                }
                let hint = tr!(
                    "With the card it needs a screen or a dummy plug on that card, and its driver and Looking Glass in Windows."
                );
                (hint, row().gap(8.0).child(control).child(back))
            }
        };
        Some(field(&tr!("Graphics card"), &hint, control))
    }

    /// Offers the Windows on a disk of this computer, unless a machine runs it already.
    fn offers(&mut self) -> Vec<Element> {
        let allowed = self.home.is_none() || cards::in_group();
        let mut offers = Vec::new();
        for found in self.installed.clone() {
            let windows = match found {
                Ok(windows) => windows,
                Err(why) => {
                    offers.push(muted(&why));
                    continue;
                }
            };
            let device = Some(&windows.device);
            if self.vms.iter().any(|vm| vm.installed.as_ref() == device) {
                continue;
            }
            let title = tr!("Windows on {disk}", disk = windows.name);
            let hint = if allowed {
                tr!(
                    "The Windows of this computer can run in a window here, with its programs and files."
                )
            } else {
                tr!(
                    "To run it in a window here, run `tess-plugins install vm` in a terminal, then log out and in."
                )
            };
            let run = btn_primary(&tr!("Run in a window"))
                .id(ElementId::new(&format!("run {}", windows.name)))
                .disabled(!allowed || self.form.is_some() || !self.idle());
            if run.clicked() {
                let mut form = Form::new(Vec::new());
                form.name.set_text("windows");
                form.installed = Some(windows);
                self.form = Some(form);
            }
            let line = row().gap(12.0).align_center();
            offers.push(
                card().full_width().shrink(0.0).child(
                    line.child(column().grow(1.0).child(section_header(&title, &hint)))
                        .child(run),
                ),
            );
        }
        offers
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
        let systems = if form.installed.is_some() {
            &System::NAMES[..2]
        } else {
            &System::NAMES[..]
        };
        let system = choose("vm-system", systems, &mut form.system);
        let memory_labels: Vec<String> = MEMORY_GB.iter().map(|gb| tr!("{n} GB", n = gb)).collect();
        let memory_refs: Vec<&str> = memory_labels.iter().map(String::as_str).collect();
        let memory = choose("vm-memory", &memory_refs, &mut form.memory);
        let cpus = choose("vm-cpus", &["2", "4", "8", "12"], &mut form.cpus);
        let disk_labels: Vec<String> = DISK_GB.iter().map(|gb| tr!("{n} GB", n = gb)).collect();
        let disk_refs: Vec<&str> = disk_labels.iter().map(String::as_str).collect();
        let disk = choose("vm-disk", &disk_refs, &mut form.disk);
        let name = text_field(&mut form.name);
        let found = self.second.as_ref().and_then(|found| found.as_ref().ok());
        let vm = form.vm(found.map(|(card, _)| card));
        let cancel = btn_outline(&tr!("Cancel"));
        let create = btn_primary(&tr!("Create and start")).disabled(!self.busy.is_empty());
        if cancel.clicked() {
            self.form = None;
            self.error.clear();
        } else if create.clicked() {
            let home = self.home.clone().unwrap_or_default();
            if let Err(error) = vm.arguments(&home) {
                self.error = error;
            } else if self.vms.iter().any(|known| known.name == vm.name) {
                self.error = tr!("There is a machine called {name} already.", name = vm.name);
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
                        installed: match &vm.source {
                            Source::Installed(windows) => Some(windows.device.clone()),
                            Source::Iso(..) => None,
                        },
                    });
                }
                self.run(tr!("Creating {name}…", name = vm.name), move || {
                    let vm = virt::create(&vm, &home)?;
                    virt::open(&vm)
                });
            }
        }
        let mut body = card().full_width().shrink(0.0).gap(12.0);
        let mut size = None;
        body = if let Some(windows) = &self.form.as_ref()?.installed {
            body.child(section_header(
                &tr!("Windows on {disk}", disk = windows.name),
                &tr!("A password dialog may ask to copy its boot files."),
            ))
            .child(callout(
                &tr!("It is the same Windows, not a copy"),
                &tr!(
                    "What you change or delete in the window is changed when it starts by itself too. Turn off Fast Startup in Windows first, and sign in with your password in the window, since the PIN belongs to this computer's TPM."
                ),
                Tone::Warning,
            ))
            .child(field(&tr!("Name"), "", name))
        } else {
            size = Some(field(
                &tr!("Disk"),
                &tr!("The most it can grow to. It starts small."),
                disk,
            ));
            body.child(section_header(
                &tr!("New machine"),
                &tr!("It starts from the ISO, and its window opens for the installer."),
            ))
            .child(field(&tr!("Name"), "", name))
            .child(field(
                &tr!("ISO of the system"),
                &tr!("Microsoft offers the one of Windows on its website."),
                files,
            ))
        };
        Some(
            body.child(field(&tr!("System"), "", system))
                .child(field(
                    &tr!("Memory"),
                    &tr!("Taken from this computer while it runs."),
                    memory,
                ))
                .child(field(&tr!("Processor cores"), "", cpus))
                .children(size)
                .children(graphics)
                .child(row().gap(8.0).child(cancel).child(create)),
        )
    }

    fn draw(&mut self) -> Element {
        let new = btn_primary(&tr!("New machine")).disabled(self.form.is_some());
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
                .child(heading(&tr!("Virtual machines"), 1))
                .child(spacer())
                .child(muted(&self.busy))
                .child(new),
        );
        if self.home.is_some() && !std::path::Path::new("/dev/kvm").exists() {
            body = body.child(callout(
                &tr!("This computer's virtualization is off"),
                &tr!(
                    "Turn on SVM (AMD) or VT-x (Intel) in the firmware settings. Machines can't start without it."
                ),
                Tone::Warning,
            ));
        }
        if !self.error.is_empty() {
            body = body.child(callout(&tr!("That didn't work"), &self.error, Tone::Danger));
        }
        body = body.children(self.new_machine());
        if self.form.is_none() {
            body = body.children(self.offers());
        }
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
                label(tr!("Looking for machines…"))
            } else {
                empty_state(
                    &tr!("No machines"),
                    &tr!("Download the ISO of a system and choose New machine."),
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
    fn the_windows_of_this_computer_gets_one_machine() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = Machines::new(None, Appearance::default());
        click(&mut ui, &mut app, "run Samsung SSD 870 EVO");
        click(&mut ui, &mut app, "Create and start");
        assert_eq!(app.error, "There is a machine called windows already.");
        let form = app.form.as_mut().expect("form stays");
        form.name.set_text("mine");
        click(&mut ui, &mut app, "Create and start");
        let vm = app.vms.iter().find(|vm| vm.name == "mine").expect("made");
        assert!(vm.installed.is_some());
        assert!(app.offers().is_empty());
        click(&mut ui, &mut app, "Shut down mine");
        click(&mut ui, &mut app, "Delete mine");
        click(&mut ui, &mut app, "Delete the machine");
        assert_eq!(app.vms.len(), 2);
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
