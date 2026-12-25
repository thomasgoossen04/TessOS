//! `tess-fans`: the service that drives the fans as the owner chose, and what turns it on and finds
//! the motherboard's fan chip. The Fans page of Settings uses it. See `docs/settings/fans.md`.

#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::collections::{BTreeMap, HashMap};
use std::os::unix::fs::{PermissionsExt, chown};
use std::path::Path;
use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use g1::app::{Notice, Signal, Signals, log_error, log_info, log_warn, notify};
use g1::cli::{Args, Commands};
use g1::ipc::{Conn, Listener};

use tess_settings::fans::engine::{Engine, Order, sensors_of};
use tess_settings::fans::hardware::{self, HWMON, Place, Which};
use tess_settings::fans::{
    Config, FILE, FIND_SECONDS, FanReading, HOT, Mode, Readings, Request, SOCKET, TROUBLE,
};

const EVERY: Duration = Duration::from_secs(1);
/// How the fans were before the service took them, for [`release`].
const TAKEN: &str = "/run/tess-fans/taken";
/// How often a speed that didn't change is set again: a graphics card forgets it when the computer
/// sleeps.
const AGAIN: Duration = Duration::from_secs(10);
/// Drivers of fan chips that nothing loads by itself, since such a chip can't announce itself. Each
/// looks for its own chips and gives up when there is none.
const CHIPS: [&str; 5] = ["nct6775", "nct6683", "it87", "f71882fg", "dell-smm-hwmon"];
const MODULES: &str = "/etc/modules-load.d/tessos-fans.conf";
/// Exists in a system started from a snapshot, where nothing written to `/etc` stays.
const IN_SNAPSHOT: &str = "/run/tessos-snapshot";

/// Drives the fans by the temperatures.
#[derive(Args)]
struct Cli {
    #[command]
    command: Action,
}

#[derive(Commands)]
enum Action {
    /// Print the fans and temperatures.
    Report,
    /// Drive the fans; the service runs this.
    Run,
    /// Give the fans back to the hardware.
    Release,
    /// Start the service now and with the computer.
    On,
    /// Stop the service, which gives the fans back to the hardware.
    Off,
    /// Look for the motherboard's fan chip and load its driver.
    Detect,
}

fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    Err(if said.is_empty() {
        format!("{program} {} failed", args.join(" "))
    } else {
        said
    })
}

fn write(path: &str, text: &str) -> Result<(), String> {
    g1::fs::write_atomic(Path::new(path), text.as_bytes())
        .map_err(|e| format!("can't write {path}: {e}"))
}

fn remove(path: &str) {
    drop(std::fs::remove_file(path));
}

/// The text of [`TAKEN`]: a fan's id with its `pwm_enable` and `pwm` before.
fn taken_text(taken: &BTreeMap<String, (String, String)>) -> String {
    taken
        .iter()
        .map(|(id, (enable, pwm))| format!("{id}\t{enable}\t{pwm}\n"))
        .collect()
}

fn read_taken(text: &str) -> BTreeMap<String, (String, String)> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let (id, enable, pwm) = (parts.next()?, parts.next()?, parts.next()?);
            Some((id.to_owned(), (enable.to_owned(), pwm.to_owned())))
        })
        .collect()
}

/// The fans the service holds, and what was last set.
#[derive(Default)]
struct Hold {
    taken: BTreeMap<String, (String, String)>,
    set: HashMap<String, (u32, Instant)>,
}

impl Hold {
    fn save(&self) -> Result<(), String> {
        write(TAKEN, &taken_text(&self.taken))
    }

    fn follow(&mut self, fan: &FanReading, speed: Option<u32>) -> Result<(), String> {
        let Some(speed) = speed else {
            let Some((enable, pwm)) = self.taken.get(&fan.id) else {
                return Ok(());
            };
            hardware::release(&fan.place, (enable, pwm))?;
            self.taken.remove(&fan.id);
            self.set.remove(&fan.id);
            return self.save();
        };
        if !self.taken.contains_key(&fan.id) {
            self.taken
                .insert(fan.id.clone(), hardware::before(&fan.place));
            // First, so that a crash from here on still gives the fan back.
            self.save()?;
        }
        // The files of `hwmon` are compared with what they should hold instead.
        if matches!(fan.place, Place::Nvidia(..))
            && let Some((last, at)) = self.set.get(&fan.id)
            && *last == speed
            && at.elapsed() < AGAIN
        {
            return Ok(());
        }
        hardware::set(&fan.place, speed)?;
        self.set.insert(fan.id.clone(), (speed, Instant::now()));
        Ok(())
    }
}

type Finding = Arc<Mutex<HashMap<String, Instant>>>;

fn answer(request: Request, finding: &Finding) -> Result<(), String> {
    match request {
        Request::Set(text) => write(FILE, &Config::parse(&text)?.text()),
        Request::Find(id) => {
            let until = Instant::now() + Duration::from_secs(FIND_SECONDS);
            let mut finding = finding.lock().unwrap_or_else(PoisonError::into_inner);
            if finding.len() >= 64 {
                return Err("Too many fans are being looked for.".into());
            }
            finding.insert(id, until);
            Ok(())
        }
    }
}

fn serve(conn: &Conn, finding: &Finding) {
    while let Some(call) = conn.next_call() {
        if let Ok(Some(request)) = call.recv::<Request>() {
            drop(call.reply(&answer(request, finding)));
        }
    }
}

/// Listens on [`SOCKET`], which only root and administrators can open.
fn listen(finding: Finding) -> Result<(), String> {
    let listener = Listener::bind(SOCKET).map_err(|e| format!("can't listen: {e}"))?;
    let groups = std::fs::read_to_string("/etc/group").unwrap_or_default();
    let wheel = groups
        .lines()
        .find_map(|line| line.strip_prefix("wheel:")?.split(':').nth(1)?.parse().ok());
    let set = std::fs::Permissions::from_mode;
    std::fs::set_permissions(SOCKET, set(0o600))
        .and_then(|()| chown(SOCKET, None, wheel))
        .and_then(|()| std::fs::set_permissions(SOCKET, set(0o660)))
        .map_err(|e| format!("can't protect {SOCKET}: {e}"))?;
    std::thread::spawn(move || {
        loop {
            match listener.accept() {
                Ok(conn) => {
                    let finding = finding.clone();
                    std::thread::spawn(move || serve(&conn, &finding));
                }
                Err(e) => {
                    log_warn!("a connection failed: {e}");
                    std::thread::sleep(EVERY);
                }
            }
        }
    });
    Ok(())
}

/// The fans being found run at full speed, whatever else they should do.
fn find(orders: &mut Vec<Order>, finding: &Finding) {
    let mut finding = finding.lock().unwrap_or_else(PoisonError::into_inner);
    finding.retain(|_, until| *until > Instant::now());
    for id in finding.keys() {
        orders.retain(|order| order.fan != *id);
        orders.push(Order {
            fan: id.clone(),
            speed: Some(100),
            trouble: String::new(),
        });
    }
}

/// The page's file at `path` with `text`, written when it changed.
fn tell(path: &str, text: String, last: &mut String) {
    if text == *last {
        return;
    }
    if text.is_empty() {
        remove(path);
    } else if let Err(e) = write(path, &text) {
        log_warn!("{e}");
    }
    *last = text;
}

/// Reads what `config` needs and the fans that are `taken`; nothing while every fan is automatic.
fn read_for(config: &Config, taken: &BTreeMap<String, (String, String)>) -> Readings {
    let chosen = config.fans.iter().any(|fan| fan.mode != Mode::Automatic);
    if !chosen && taken.is_empty() {
        return Readings::default();
    }
    let ids = sensors_of(config);
    let nvidia = ids.iter().any(|id| id.starts_with("nvidia@"))
        || taken.keys().any(|id| id.starts_with("nvidia@"))
        || config
            .fans
            .iter()
            .any(|fan| fan.mode != Mode::Automatic && fan.id.starts_with("nvidia@"));
    hardware::read(Path::new(HWMON), Which::Only(&ids, nvidia))
}

fn service() -> Result<(), String> {
    let signals = Signals::listen().map_err(|e| e.to_string())?;
    // One that ended without giving them back.
    release();
    let mut text = String::new();
    let mut config = Config::default();
    let finding = Finding::default();
    listen(finding.clone())?;
    notify(Notice::Ready).map_err(|e| e.to_string())?;
    let mut engine = Engine::default();
    let mut hold = Hold::default();
    let (mut trouble, mut hot) = (String::new(), String::new());
    let mut last = Instant::now();
    loop {
        let new = std::fs::read_to_string(FILE).unwrap_or_default();
        if new != text {
            match chosen_in(&new) {
                Ok(new) => config = new,
                Err(e) => log_error!("{FILE} is left aside: {e}"),
            }
            text = new;
        }
        let looking = !finding
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty();
        let chosen = config.fans.iter().any(|fan| fan.mode != Mode::Automatic);
        let mut readings = read_for(&config, &hold.taken);
        if looking {
            readings.fans = hardware::read(Path::new(HWMON), Which::All).fans;
        }
        // Asleep, no time passed for the fans.
        let passed = last.elapsed().as_secs_f32().min(3.0);
        last = Instant::now();
        let mut orders = engine.step(&config, &readings.sensors, &readings.fans, passed);
        find(&mut orders, &finding);
        // A fan that was found, or left the file, is nobody's any more.
        for id in hold.taken.keys() {
            if !orders.iter().any(|order| order.fan == *id) {
                orders.push(Order {
                    fan: id.clone(),
                    speed: None,
                    trouble: String::new(),
                });
            }
        }
        let mut said = String::new();
        for mut order in orders {
            let Some(fan) = readings.fans.iter().find(|fan| fan.id == order.fan) else {
                continue;
            };
            if let Err(e) = hold.follow(fan, order.speed) {
                order.trouble = format!("Can't be set: {e}.");
            }
            if !order.trouble.is_empty() {
                said += &format!("{}\t{}\n", order.fan, order.trouble);
            }
        }
        if said != trouble && !said.is_empty() {
            log_warn!("{}", said.trim().replace('\t', ": "));
        }
        tell(TROUBLE, said, &mut trouble);
        let too_hot = chosen && engine.hot();
        let hot_text = if too_hot { "hot\n" } else { "" };
        tell(HOT, hot_text.into(), &mut hot);
        drop(notify(Notice::Watchdog));
        if let Some(Signal::Interrupt | Signal::Terminate) = signals.wait_timeout(EVERY) {
            break;
        }
    }
    drop(notify(Notice::Stopping));
    release();
    remove(SOCKET);
    log_info!("the hardware controls the fans again");
    Ok(())
}

/// The choices in the text of [`FILE`], which is empty when there is none.
fn chosen_in(text: &str) -> Result<Config, String> {
    if text.trim().is_empty() {
        return Ok(Config::default());
    }
    Config::parse(text)
}

/// Gives back every fan in [`TAKEN`].
fn release() {
    let taken = read_taken(&std::fs::read_to_string(TAKEN).unwrap_or_default());
    if !taken.is_empty() {
        let fans = hardware::read(Path::new(HWMON), Which::All).fans;
        for (id, (enable, pwm)) in &taken {
            let Some(fan) = fans.iter().find(|fan| fan.id == *id) else {
                log_warn!("{id} is gone");
                continue;
            };
            if let Err(e) = hardware::release(&fan.place, (enable, pwm)) {
                log_error!("can't give {id} back to the hardware: {e}");
                // Loud, and safe.
                drop(hardware::set(&fan.place, 100));
            }
        }
    }
    for file in [TAKEN, TROUBLE, HOT] {
        remove(file);
    }
}

fn report() {
    let readings = hardware::read(Path::new(HWMON), Which::All);
    for sensor in readings.sensors {
        println!("{:>6.1} °C  {}  [{}]", sensor.value, sensor.name, sensor.id);
    }
    for fan in readings.fans {
        let number = |n: Option<u32>| n.map_or("?".into(), |n| n.to_string());
        println!(
            "{:>4} rpm {:>3}%  {}  [{}]",
            number(fan.rpm),
            number(fan.percent),
            fan.name,
            fan.id
        );
    }
}

/// The chip that the driver `it87` found and doesn't know, from the text of the kernel's log.
fn unknown_chip(log: &str) -> Option<String> {
    let id = log.rsplit_once("DEVID=0x")?.1;
    let id: String = id.chars().take_while(char::is_ascii_hexdigit).collect();
    (id.len() == 4).then(|| format!("IT{id}E"))
}

/// Whether the log says that the firmware holds the chip.
fn held_by_firmware(log: &str) -> bool {
    log.contains("resource conflict") || log.contains("ACPI region")
}

fn count_fans() -> usize {
    let readings = hardware::read(Path::new(HWMON), Which::All);
    let board = |fan: &&FanReading| matches!(fan.place, Place::Hwmon(..));
    readings.fans.iter().filter(board).count()
}

fn detect() -> Result<(), String> {
    let before = count_fans();
    let mut found = Vec::new();
    for module in CHIPS {
        let folder = format!("/sys/module/{}", module.replace('-', "_"));
        if Path::new(&folder).exists() {
            continue;
        }
        let had = count_fans();
        if run("/usr/bin/modprobe", &[module]).is_err() {
            continue;
        }
        // The driver makes its device a moment later.
        std::thread::sleep(Duration::from_millis(500));
        if count_fans() > had {
            found.push(module);
        } else {
            drop(run("/usr/bin/modprobe", &["-r", module]));
        }
    }
    if !found.is_empty() {
        let mut text = std::fs::read_to_string(MODULES).unwrap_or_default();
        if text.is_empty() {
            text = "# The drivers of the motherboard's fan chip, found by tess-fans.\n".into();
        }
        for module in found {
            if !text.lines().any(|line| line == module) {
                text += &format!("{module}\n");
            }
        }
        write(MODULES, &text)?;
        println!(
            "Found {} more. They are there after a restart too.",
            match count_fans().saturating_sub(before) {
                1 => "1 fan".into(),
                n => format!("{n} fans"),
            }
        );
        return Ok(());
    }
    let log = run("/usr/bin/journalctl", &["-k", "-b", "-o", "cat"]).unwrap_or_default();
    if let Some(chip) = unknown_chip(&log) {
        return Err(format!(
            "This motherboard's fan chip is an {chip}, which the kernel's own driver doesn't know. \
             The package it87-dkms-git from the AUR has a driver for more of these chips: install \
             it, then look again."
        ));
    }
    if held_by_firmware(&log) {
        return Err(
            "The motherboard's firmware keeps its fan chip to itself, so the kernel leaves it \
             alone. Its fans can be set in the firmware's setup."
                .into(),
        );
    }
    Err(
        "No other fans were found. Fans that aren't listed can be set in the setup of the \
         computer's firmware."
            .into(),
    )
}

fn act(action: Action) -> Result<(), String> {
    if matches!(action, Action::Report) {
        report();
        return Ok(());
    }
    if run("/usr/bin/id", &["-u"])? != "0" {
        return Err("this needs root".into());
    }
    let systemctl = |verb| {
        if Path::new(IN_SNAPSHOT).exists() {
            return Err(
                "This system was started from a snapshot, where changes don't stay.".into(),
            );
        }
        run("/usr/bin/systemctl", &[verb, "--now", "tess-fans.service"]).map(drop)
    };
    match action {
        Action::Report => Ok(()),
        Action::Run => service(),
        Action::Release => {
            release();
            Ok(())
        }
        Action::On => systemctl("enable"),
        Action::Off => systemctl("disable"),
        Action::Detect => detect(),
    }
}

fn main() -> ExitCode {
    match act(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taken_fans_are_written_and_read() {
        let taken = BTreeMap::from([
            ("nct6799/fan2".to_owned(), ("5".into(), "128".into())),
            ("nvidia@0000:01:00.0/fan0".to_owned(), Default::default()),
        ]);
        assert_eq!(read_taken(&taken_text(&taken)), taken);
    }

    #[test]
    fn a_fan_that_is_being_found_runs_at_full_speed() {
        let order = |fan: &str, speed| Order {
            fan: fan.into(),
            speed,
            trouble: String::new(),
        };
        let mut orders = vec![order("a", Some(20)), order("b", None)];
        let finding = Finding::default();
        answer(Request::Find("a".into()), &finding).expect("found");
        let ended = Instant::now();
        finding.lock().expect("lock").insert("b".into(), ended);
        find(&mut orders, &finding);
        assert_eq!(orders, [order("b", None), order("a", Some(100))]);
    }

    #[test]
    fn the_kernel_names_a_chip_it_does_not_know() {
        let log = "usb 1-1: new device\nit87: Unsupported chip (DEVID=0x8696)\nother";
        assert_eq!(unknown_chip(log).as_deref(), Some("IT8696E"));
        assert_eq!(unknown_chip("it87: Found IT8689E chip at 0xa40"), None);
        assert!(held_by_firmware(
            "ACPI Warning: SystemIO range conflicts with OpRegion; ACPI region does not cover"
        ));
    }
}
