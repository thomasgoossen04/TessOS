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

use crate::virt::{self, NewVm, System, Vm};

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
        }
    }

    fn vm(&self) -> NewVm {
        NewVm {
            name: self.name.text.trim().into(),
            iso: self.iso.text.trim().into(),
            system: System::ALL[self.system],
            memory_gb: MEMORY_GB[self.memory],
            cpus: CPUS[self.cpus],
            disk_gb: DISK_GB[self.disk],
        }
    }
}

type Listed = Result<Vec<Vm>, String>;

pub(crate) struct Machines {
    home: Option<PathBuf>,
    look: Appearance,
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
            };
            vec![vm("arch-test", false), vm("windows", true)]
        } else {
            Vec::new()
        };
        Machines {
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
            drop(send.send((done, virt::list())));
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
        let name = vm.name.clone();
        if main.clicked() {
            let running = vm.running;
            self.run(format!("Opening {name}…"), move || {
                if !running {
                    virt::start(&name)?;
                }
                virt::open(&name)
            });
            self.simulate(&vm.name, true);
        } else if other.clicked() && vm.running {
            self.run(format!("Shutting down {name}…"), move || {
                virt::shut_down(&name)
            });
            self.simulate(&vm.name, false);
        } else if other.clicked() {
            self.deleting = Some(name);
        } else if vm.running && force.clicked() {
            self.run(format!("Turning off {name}…"), move || {
                virt::force_off(&name)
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
            .child(state)
            .child(spacer());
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

    fn confirm_delete(&mut self, name: &str) -> Element {
        let cancel = btn_outline("Keep it");
        let delete = btn_primary("Delete the machine and its disk");
        if cancel.clicked() {
            self.deleting = None;
        } else if delete.clicked() {
            self.deleting = None;
            if self.home.is_none() {
                self.vms.retain(|vm| vm.name != name);
            }
            let name = name.to_owned();
            self.run(format!("Deleting {name}…"), move || virt::delete(&name));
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

    fn new_machine(&mut self) -> Option<Element> {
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
        let vm = form.vm();
        let cancel = btn_outline("Cancel");
        let create = btn_primary("Create and start").disabled(!self.busy.is_empty());
        if cancel.clicked() {
            self.form = None;
            self.error.clear();
        } else if create.clicked() {
            if let Err(error) = vm.arguments() {
                self.error = error;
            } else if self.vms.iter().any(|known| known.name == vm.name) {
                self.error = format!("There is a machine called {} already.", vm.name);
            } else {
                self.form = None;
                if self.home.is_none() {
                    self.vms.push(Vm {
                        name: vm.name.clone(),
                        running: true,
                    });
                }
                self.run(format!("Creating {}…", vm.name), move || {
                    virt::create(&vm)?;
                    virt::open(&vm.name)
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
        if let Some(name) = self.deleting.clone() {
            body = body.child(self.confirm_delete(&name));
        }
        let vms = self.vms.clone();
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
