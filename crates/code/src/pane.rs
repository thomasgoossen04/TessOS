//! An agent that is open: its terminal, and announcing messages from others in its prompt.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use g1::terminal::{Colors, Rgb, Screen, Terminal, TerminalOptions};
use g1::ui::{Color, InputEvent, Key, KeyPress};
use g1::uic::{Mode, tr};
use tess_ui::Appearance;

use crate::away::Failure;
use crate::devices::lock;
use crate::kind::{Kind, token};
use crate::plugin::Beside;

/// How long a program gets to draw its prompt before anything is typed into it.
const SETTLE: Duration = Duration::from_secs(4);
/// How long after a paste Enter follows. Programs take a quick Enter as part of the paste.
const PAUSE: Duration = Duration::from_millis(400);
/// How long a paste may take to show up, and the time to the next try.
const PATIENCE: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(8);
/// A conversation that can't be resumed ends the program within this time.
const QUICK: Duration = Duration::from_secs(10);

/// How long a lone character counts towards a draft. Later it was the answer to a dialog.
const ANSWERED: Duration = Duration::from_secs(2);
/// How long a program gets to show what was typed.
const ECHO: Duration = Duration::from_secs(1);

/// A message on its way into the prompt.
#[derive(Debug, Clone, PartialEq)]
enum Notice {
    Idle,
    /// Pasted, with the mark to look for on the screen.
    Pasted {
        mark: String,
        at: Instant,
    },
    /// It didn't show up: a dialog has the keyboard.
    Refused {
        at: Instant,
    },
}

/// What announcing a message needs next.
#[derive(Debug, PartialEq)]
pub(crate) enum Step {
    Nothing,
    Wait(Duration),
    Paste(String),
    Enter,
}

pub(crate) struct Pane {
    pub terminal: Option<Terminal>,
    /// Why there is no program, or how it ended.
    pub ended: Option<String>,
    pub resumed: bool,
    pub started: Instant,
    /// Why its device can't run it.
    pub failure: Option<Failure>,
    /// The owner's own terminal below the agent.
    pub shell: Option<Shell>,
    /// The pages beside the agent.
    pub beside: Beside,
    /// It rang the bell while the owner was elsewhere.
    pub attention: bool,
    /// What the owner typed since the last Enter, and when.
    draft: String,
    typed: Instant,
    notice: Notice,
    /// The number of the last message that was announced.
    announced: u64,
}

/// An ordinary terminal in an agent's folder. It runs on while it is hidden.
pub(crate) struct Shell {
    /// `None` in a simulation.
    pub terminal: Option<Terminal>,
    pub folder: PathBuf,
    pub shown: bool,
    /// The agent's share of the column's height.
    pub ratio: f32,
}

impl Shell {
    /// The owner's shell in `folder`.
    pub(crate) fn open(folder: &Path, look: Appearance, font_size: i64) -> Result<Shell, String> {
        let program = std::env::var_os("SHELL").filter(|shell| !shell.is_empty());
        let command = Command::new(program.unwrap_or_else(|| "/bin/sh".into()));
        Shell::run(command, folder, look, font_size)
    }

    fn run(
        mut command: Command,
        folder: &Path,
        look: Appearance,
        font_size: i64,
    ) -> Result<Shell, String> {
        command.current_dir(folder).env_remove("CLAUDECODE");
        let terminal = Terminal::spawn(command, options(look, font_size))
            .map_err(|e| tr!("The terminal doesn't start: {error}", error = e))?;
        Ok(Shell::with(terminal, folder))
    }

    pub(crate) fn with(terminal: Terminal, folder: &Path) -> Shell {
        Shell {
            terminal: Some(terminal),
            ..Shell::sample(folder)
        }
    }

    pub(crate) fn sample(folder: &Path) -> Shell {
        Shell {
            terminal: None,
            folder: folder.into(),
            shown: true,
            ratio: 0.6,
        }
    }

    fn has_ended(&mut self) -> bool {
        let terminal = self.terminal.as_mut();
        terminal.is_some_and(|terminal| terminal.exit_status().is_some())
    }

    /// Whether the shell runs a program, which ends with it.
    pub(crate) fn is_busy(&self) -> bool {
        self.terminal.as_ref().is_some_and(|terminal| {
            terminal.id().is_some_and(|id| {
                std::fs::read_to_string(format!("/proc/{id}/task/{id}/children"))
                    .is_ok_and(|children| !children.trim().is_empty())
            })
        })
    }
}

impl Pane {
    pub(crate) fn new(resumed: bool, terminal: Result<Option<Terminal>, String>) -> Pane {
        let (terminal, ended) = match terminal {
            Ok(terminal) => (terminal, None),
            Err(error) => (None, Some(error)),
        };
        Pane {
            terminal,
            ended,
            resumed,
            started: Instant::now(),
            failure: None,
            shell: None,
            beside: Beside::default(),
            attention: false,
            draft: String::new(),
            typed: Instant::now(),
            notice: Notice::Idle,
            announced: 0,
        }
    }

    /// Notices that the program ended. True when that was right after trying to resume.
    pub(crate) fn check(&mut self) -> bool {
        if self.shell.as_mut().is_some_and(Shell::has_ended) {
            self.shell = None;
        }
        let Some(terminal) = &mut self.terminal else {
            return false;
        };
        self.attention |= terminal.take_bell();
        let Some(status) = terminal.exit_status().filter(|_| self.ended.is_none()) else {
            return false;
        };
        let failure = self.failure.as_ref().map(|failure| lock(failure).clone());
        if let Some(why) = failure.filter(|why| !why.is_empty()) {
            self.ended = Some(why);
            return false;
        }
        self.ended = Some(if status.success() {
            tr!("It ended.")
        } else {
            tr!("It ended with an error ({status}).", status = status)
        });
        self.resumed && !status.success() && self.started.elapsed() < QUICK
    }

    /// Follows what the owner types, so that a message doesn't end up in the middle of it. One
    /// character is an answer to a dialog and not a draft.
    pub(crate) fn follow(&mut self, events: &[InputEvent], keys: &[KeyPress], now: Instant) {
        for event in events {
            if let InputEvent::Text(text) | InputEvent::Paste(text) = event {
                if !self.has_draft() && now.duration_since(self.typed) > ANSWERED {
                    self.draft.clear();
                }
                self.draft += text;
                self.typed = now;
            }
        }
        for press in keys {
            let held = press.modifiers;
            match press.key {
                Key::Enter if !held.shift && !held.alt => self.draft.clear(),
                Key::C | Key::U if held.ctrl => self.draft.clear(),
                Key::W if held.ctrl => self.erase_word(),
                Key::Backspace if held.ctrl || held.alt => self.erase_word(),
                Key::Backspace => drop(self.draft.pop()),
                _ => {}
            }
        }
    }

    fn erase_word(&mut self) {
        let rest = self.draft.trim_end();
        let end = rest.rfind(char::is_whitespace).map_or(0, |at| at + 1);
        self.draft.truncate(end);
    }

    pub(crate) fn has_draft(&self) -> bool {
        self.draft.chars().nth(1).is_some()
    }

    /// Forgets a draft that left the prompt in a way `follow` doesn't see, such as Escape or the
    /// answers of dialogs: none of its words are on the `screen`. What can't be told stays a draft.
    fn check_draft(&mut self, screen: &Screen, now: Instant) {
        let bar = &screen.scrollbar;
        let is_scrolled_back = bar.offset + bar.visible < bar.total;
        if !self.has_draft() || is_scrolled_back || now.duration_since(self.typed) < ECHO {
            return;
        }
        fn words(text: &str) -> impl Iterator<Item = &str> {
            text.split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|word| !word.is_empty())
        }
        // Long pastes show as a placeholder, long words wrap, and other scripts can have gaps.
        let is_plain = self.draft.is_ascii()
            && self.draft.len() < 200
            && !self.draft.contains('\n')
            && words(&self.draft).next().is_some()
            && words(&self.draft).all(|word| word.len() < 20);
        let shows = |word: &str| {
            (0..screen.rows).any(|row| words(&screen.line(row)).any(|shown| shown == word))
        };
        if is_plain && !words(&self.draft).any(shows) {
            self.draft.clear();
        }
    }

    /// Puts `text` in the prompt as if the owner had typed it, for them to go on with.
    pub(crate) fn mention(&mut self, text: &str, now: Instant) -> Result<(), String> {
        // The Enter of an announcement that is on its way would send it.
        if matches!(self.notice, Notice::Pasted { .. }) {
            return Err(tr!("A message is being announced. Try again in a moment."));
        }
        let Some(terminal) = self.terminal.as_ref().filter(|_| self.ended.is_none()) else {
            return Err(tr!("The agent doesn't run."));
        };
        let text = format!("{text} ");
        terminal.paste(&text);
        self.follow(&[InputEvent::Paste(text)], &[], now);
        Ok(())
    }

    /// Lets messages through although something was typed.
    pub(crate) fn forget_draft(&mut self) {
        self.draft.clear();
        self.notice = Notice::Idle;
    }

    /// What to do about the `waiting` messages, each with its number and sender, given what the screen
    /// shows. Enter is only pressed once the announcement is on the screen: in a dialog it would
    /// choose an answer the owner never gave.
    pub(crate) fn announce(
        &mut self,
        waiting: &[(u64, String)],
        kind: &Kind,
        now: Instant,
        shows: impl FnOnce(&str) -> bool,
    ) -> Step {
        let last = waiting.last().map_or(0, |(number, _)| *number);
        if last <= self.announced && !matches!(self.notice, Notice::Pasted { .. }) {
            self.notice = Notice::Idle;
            return Step::Nothing;
        }
        let wait = |from: Instant, time: Duration| time.saturating_sub(now.duration_since(from));
        match &self.notice {
            Notice::Pasted { mark, at } => {
                if !wait(*at, PAUSE).is_zero() {
                    return Step::Wait(wait(*at, PAUSE));
                }
                if shows(mark) {
                    self.notice = Notice::Idle;
                    self.announced = self.announced.max(last);
                    return Step::Enter;
                }
                if !wait(*at, PATIENCE).is_zero() {
                    return Step::Wait(PAUSE);
                }
                self.notice = Notice::Refused { at: now };
                Step::Wait(RETRY)
            }
            Notice::Refused { at } if !wait(*at, RETRY).is_zero() => Step::Wait(wait(*at, RETRY)),
            _ if self.has_draft() => Step::Nothing,
            _ if !wait(self.started, SETTLE).is_zero() => Step::Wait(wait(self.started, SETTLE)),
            _ => {
                let mark = format!("[msg-{}]", token().chars().take(6).collect::<String>());
                let mut from: Vec<&str> = waiting
                    .iter()
                    .filter(|(number, _)| *number > self.announced)
                    .map(|(_, sender)| sender.as_str())
                    .collect();
                from.dedup();
                let how = if kind.has_tools() {
                    "read it with read_messages"
                } else {
                    "read it by running `tess-code inbox`"
                };
                let text = format!("{mark} Message from {}: {how}.", from.join(", "));
                self.notice = Notice::Pasted { mark, at: now };
                Step::Paste(text)
            }
        }
    }

    /// Announces waiting messages in the terminal. Returns when to look again.
    pub(crate) fn deliver(&mut self, waiting: &[(u64, String)], kind: &Kind) -> Option<Duration> {
        if self.ended.is_some() {
            return None;
        }
        let terminal = self.terminal.take()?;
        if !waiting.is_empty()
            && self.has_draft()
            && let Ok(screen) = terminal.screen()
        {
            self.check_draft(&screen, Instant::now());
        }
        let shows = |mark: &str| {
            terminal
                .screen()
                .is_ok_and(|screen| (0..screen.rows).any(|row| screen.line(row).contains(mark)))
        };
        let step = self.announce(waiting, kind, Instant::now(), shows);
        let again = match step {
            Step::Nothing => None,
            Step::Wait(time) => Some(time),
            Step::Paste(text) => {
                terminal.paste(&text);
                Some(PAUSE)
            }
            Step::Enter => {
                terminal.send("\r");
                None
            }
        };
        self.terminal = Some(terminal);
        again
    }
}

/// `color` as it looks on `canvas`.
fn rgb(canvas: Color, color: Color) -> Rgb {
    let color = canvas.lerp(color, color.a);
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    Rgb {
        r: byte(color.r),
        g: byte(color.g),
        b: byte(color.b),
    }
}

/// The colors of the theme for a terminal, as `tess-ui` gives them to Ghostty.
pub(crate) fn colors(look: Appearance) -> Colors {
    let c = look.theme().colors();
    let (black, white, bright) = match look.mode {
        Mode::Dark => (c.field, c.text, c.text),
        Mode::Light => (c.text, c.muted, c.muted),
    };
    let rgb = |color| rgb(c.canvas.with_alpha(1.0), color);
    let ansi = [
        black, c.danger, c.success, c.warning, c.emphasis, c.syntax, c.literal, white, c.muted,
        c.danger, c.success, c.warning, c.emphasis, c.syntax, c.literal, bright,
    ];
    Colors {
        foreground: rgb(c.text),
        background: rgb(c.canvas.with_alpha(1.0)),
        cursor: rgb(c.accent.with_alpha(1.0)),
        selection: rgb(c.selection),
        ansi: ansi.map(rgb),
    }
}

pub fn options(look: Appearance, font_size: i64) -> TerminalOptions {
    TerminalOptions {
        font_size: font_size as f32,
        colors: colors(look),
        ..TerminalOptions::default()
    }
}

/// `path` with the owner's home as `~`.
pub(crate) fn short(path: &Path) -> String {
    let home = std::env::var_os("HOME").unwrap_or_default();
    match path.strip_prefix(&home) {
        Ok(rest) if !home.is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::Scratch;
    use crate::project::Settings;
    use g1::ui::Modifiers;

    fn pane() -> Pane {
        Pane::new(false, Ok(None))
    }

    fn typed(text: &str) -> [InputEvent; 1] {
        [InputEvent::Text(text.into())]
    }

    const ENTER: KeyPress = KeyPress {
        key: Key::Enter,
        modifiers: Modifiers {
            ctrl: false,
            shift: false,
            alt: false,
            meta: false,
        },
        repeat: false,
    };

    #[test]
    fn enter_follows_only_a_message_that_shows() {
        let mut pane = pane();
        let from = [(7, "two".to_owned())];
        let start = pane.started;
        let time = |seconds: u64| start + Duration::from_secs(seconds);
        let mut go = |seconds, shows| pane.announce(&from, &Kind::Claude, time(seconds), |_| shows);
        assert!(matches!(go(1, true), Step::Wait(_)), "it is still starting");
        let Step::Paste(text) = go(5, false) else {
            panic!("no paste");
        };
        assert!(text.contains("two") && text.contains("read_messages"));
        assert!(matches!(go(5, true), Step::Wait(_)), "not right away");
        assert!(matches!(go(6, false), Step::Wait(_)));
        assert!(matches!(go(8, false), Step::Wait(_)), "a dialog is open");
        assert!(
            matches!(go(10, true), Step::Wait(_)),
            "it waits before the next try"
        );
        assert!(matches!(go(17, false), Step::Paste(_)));
        assert_eq!(go(18, true), Step::Enter);
        assert_eq!(go(19, true), Step::Nothing, "it is announced once");
    }

    #[test]
    fn a_draft_holds_messages_back() {
        let mut pane = pane();
        let later = pane.started + Duration::from_secs(60);
        let from = [(7, "two".to_owned())];
        pane.follow(&typed("y"), &[], later);
        assert!(!pane.has_draft(), "an answer to a dialog");
        pane.follow(&typed("es"), &[], later);
        assert_eq!(
            pane.announce(&from, &Kind::Codex, later, |_| false),
            Step::Nothing
        );
        pane.follow(&[], &[ENTER], later);
        assert!(matches!(
            pane.announce(&from, &Kind::Antigravity, later, |_| false),
            Step::Paste(text) if text.contains("tess-code inbox")
        ));
    }

    #[test]
    fn an_erased_draft_and_answers_to_dialogs_hold_nothing_back() {
        let mut pane = pane();
        let start = pane.started;
        let press = |key, ctrl| KeyPress {
            key,
            modifiers: Modifiers {
                ctrl,
                ..ENTER.modifiers
            },
            ..ENTER
        };
        pane.follow(&typed("abc"), &[], start);
        pane.follow(&[], &[press(Key::Backspace, false); 2], start);
        assert!(!pane.has_draft());
        pane.follow(&typed("bc some words"), &[], start);
        pane.follow(&[], &[press(Key::W, true)], start);
        assert_eq!(pane.draft, "abc some ");
        pane.follow(&[], &[press(Key::Backspace, true); 2], start);
        assert!(!pane.has_draft());
        for minute in 1..5 {
            pane.follow(&typed("1"), &[], start + Duration::from_secs(60 * minute));
        }
        assert!(!pane.has_draft(), "each answered a dialog");
    }

    #[test]
    fn what_is_mentioned_is_a_draft_and_never_meets_an_enter() {
        let mut pane = pane();
        let now = pane.started + Duration::from_secs(60);
        assert!(pane.mention("Lid", now).is_err(), "nothing runs");
        let Some(terminal) = terminal(Command::new("cat")) else {
            return;
        };
        pane.terminal = Some(terminal);
        pane.notice = Notice::Pasted {
            mark: "[msg-1]".into(),
            at: now,
        };
        assert!(pane.mention("Lid", now).is_err());
        pane.notice = Notice::Idle;
        pane.mention("Lid", now).expect("mentioned");
        assert!(pane.has_draft());
        assert_eq!(
            pane.announce(&[(7, "two".into())], &Kind::Codex, now, |_| false),
            Step::Nothing
        );
    }

    #[test]
    fn a_draft_that_left_the_screen_is_forgotten() {
        let mut command = Command::new("sh");
        command.args(["-c", "stty -echo; printf 'fix the parser'; read -r line"]);
        let Some(terminal) = terminal(command) else {
            return;
        };
        std::thread::sleep(Duration::from_millis(300));
        let screen = terminal.screen().expect("screen");
        let mut pane = pane();
        let start = pane.started;
        let mut holds = |text: &str, after: Duration| {
            pane.forget_draft();
            pane.follow(&typed(text), &[], start);
            pane.check_draft(&screen, start + after);
            pane.has_draft()
        };
        let later = Duration::from_secs(5);
        assert!(holds("rewrite the lexer", later), "a word of it shows");
        assert!(!holds("escaped", later));
        assert!(holds("escaped", Duration::from_millis(100)), "no echo yet");
        for unsure in ["één twee", "??", "two\nlines", &"x".repeat(40)] {
            assert!(holds(unsure, later), "{unsure}");
        }
    }

    #[test]
    fn a_read_message_makes_room_for_the_next() {
        let mut pane = pane();
        let later = pane.started + Duration::from_secs(60);
        pane.announced = 7;
        assert_eq!(
            pane.announce(&[], &Kind::Claude, later, |_| false),
            Step::Nothing
        );
        let step = pane.announce(&[(8, "two".into())], &Kind::Claude, later, |_| false);
        assert!(matches!(step, Step::Paste(_)));
    }

    /// Runs `command`; `None` where libghostty-vt isn't installed.
    fn terminal(command: std::process::Command) -> Option<Terminal> {
        match Terminal::spawn(command, options(Appearance::default(), 13)) {
            Ok(terminal) => Some(terminal),
            Err(g1::terminal::Error::Library { .. }) => None,
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn a_running_terminal_takes_another_theme() {
        let Some(mut terminal) = terminal(Command::new("cat")) else {
            return;
        };
        let mut look = Appearance::default();
        look.mode = match look.mode {
            Mode::Dark => Mode::Light,
            Mode::Light => Mode::Dark,
        };
        let other = colors(look);
        assert_ne!(
            terminal.screen().expect("screen").background,
            other.background
        );
        terminal.set_colors(other).expect("colors");
        assert_eq!(
            terminal.screen().expect("screen").background,
            other.background
        );
    }

    fn deliver_for(pane: &mut Pane, kind: &Kind, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end && pane.announced == 0 {
            pane.deliver(&[(1, "two".into())], kind);
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn a_shell_starts_in_its_folder_says_when_it_is_busy_and_goes_when_it_ends() {
        if terminal(Command::new("true")).is_none() {
            return;
        }
        let folder = std::env::temp_dir().canonicalize().expect("folder");
        let look = Appearance::default();
        let shell = Shell::run(Command::new("sh"), &folder, look, 13).expect("shell");
        let mut pane = pane();
        pane.shell = Some(shell);
        let until = |pane: &mut Pane, what: &str, done: &dyn Fn(&mut Pane) -> bool| {
            for _ in 0..500 {
                if done(pane) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("{what}");
        };
        let send = |pane: &Pane, text: &str| {
            let shell = pane
                .shell
                .as_ref()
                .and_then(|shell| shell.terminal.as_ref());
            shell.expect("shell").send(text);
        };
        assert!(!pane.shell.as_ref().is_some_and(Shell::is_busy));
        send(&pane, "pwd; sleep 60\n");
        until(&mut pane, "busy", &|pane| {
            pane.shell.as_ref().is_some_and(Shell::is_busy)
        });
        until(&mut pane, "the folder", &|pane| {
            let shell = pane
                .shell
                .as_ref()
                .and_then(|shell| shell.terminal.as_ref());
            let screen = shell.and_then(|shell| shell.screen().ok()).expect("screen");
            (0..5).any(|row| screen.line(row) == folder.to_string_lossy())
        });
        send(&pane, "\x03");
        until(&mut pane, "idle", &|pane| {
            !pane.shell.as_ref().is_some_and(Shell::is_busy)
        });
        send(&pane, "exit\n");
        until(&mut pane, "gone", &|pane| {
            pane.check();
            pane.shell.is_none()
        });
    }

    #[test]
    fn a_program_gets_the_announcement_and_enter() {
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "read -r line; echo \"got ${#line}\"; read -r line"]);
        let Some(terminal) = terminal(command) else {
            return;
        };
        let mut pane = Pane::new(false, Ok(Some(terminal)));
        pane.started = Instant::now().checked_sub(SETTLE).expect("uptime");
        deliver_for(&mut pane, &Kind::Claude, Duration::from_secs(5));
        assert_eq!(pane.announced, 1);
        let end = Instant::now() + Duration::from_secs(5);
        let shows = |pane: &Pane| {
            let screen = pane.terminal.as_ref().expect("terminal").screen();
            let screen = screen.expect("screen");
            (0..screen.rows).any(|row| screen.line(row).starts_with("got "))
        };
        while !shows(&pane) {
            assert!(Instant::now() < end, "Enter didn't arrive");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_program_that_shows_nothing_gets_no_enter() {
        let mut command = std::process::Command::new("sh");
        command.args([
            "-c",
            "stty -echo; echo ready; read -r line; echo chosen; read -r line",
        ]);
        let Some(terminal) = terminal(command) else {
            return;
        };
        std::thread::sleep(Duration::from_millis(300));
        let mut pane = Pane::new(false, Ok(Some(terminal)));
        pane.started = Instant::now().checked_sub(SETTLE).expect("uptime");
        deliver_for(&mut pane, &Kind::Claude, Duration::from_secs(3));
        assert!(matches!(pane.notice, Notice::Refused { .. }));
        let screen = pane.terminal.as_ref().expect("terminal").screen();
        let screen = screen.expect("screen");
        assert!((0..screen.rows).all(|row| !screen.line(row).contains("chosen")));
    }

    /// Starts each installed program in the folder `TESS_CODE_TRY`, which they have to trust,
    /// and the command in `TESS_CODE_PROGRAM`, and says whether it starts the tools and shows a pasted announcement. Nothing is sent to a model.
    #[test]
    #[ignore = "starts the installed agents"]
    fn installed_programs_take_the_tools_and_show_a_paste() {
        let folder = std::path::PathBuf::from(std::env::var("TESS_CODE_TRY").expect("a folder"));
        let folder = &folder;
        let mut settings = Settings::default();
        if let Ok(command) = std::env::var("TESS_CODE_PROGRAM") {
            settings.add_own("own", &command, "");
        }
        let own = settings.own.iter().map(|own| own.id.clone());
        let settings = &settings;
        let scratch = Scratch::new("try-pages");
        let pages = scratch.0.as_path();
        let try_one = move |kind: Kind| {
            let (program, extra) = settings.program(&kind, false).ok()?;
            let name = format!("tess-code-try-{}-{}", kind.id(), std::process::id());
            let log = std::env::temp_dir().join(name);
            let script = format!("cat > '{}'", log.display());
            let tools_cmd = ["sh".into(), "-c".into(), script];
            let command = kind.command(&crate::kind::Launch {
                program: &program,
                extra: &extra,
                model: "",
                folders: std::slice::from_ref(folder),
                session: &kind.new_session(),
                resume: false,
                tools: &tools_cmd,
                config_dir: None,
                pages: Some(pages),
            });
            let terminal = terminal(command).expect("libghostty-vt");
            std::thread::sleep(Duration::from_secs(12));
            terminal.paste("[msg-abc123] Message from two: hello.");
            std::thread::sleep(Duration::from_secs(1));
            let screen = terminal.screen().expect("screen");
            let lines: Vec<String> = (0..screen.rows).map(|row| screen.line(row)).collect();
            let asked = std::fs::read_to_string(&log).unwrap_or_default();
            drop(std::fs::remove_file(&log));
            let tools = !kind.has_tools() || asked.contains("initialize");
            let shown = lines.iter().any(|line| line.contains("[msg-abc123]"));
            let screen = lines.join("\n");
            (!tools || !shown).then(|| format!("{kind:?}: tools {tools}, shown {shown}\n{screen}"))
        };
        let failed: Vec<String> = std::thread::scope(|scope| {
            let kinds = Kind::KNOWN.into_iter().chain(own.map(Kind::Own));
            let tries: Vec<_> = kinds
                .map(|kind| scope.spawn(move || try_one(kind)))
                .collect();
            tries
                .into_iter()
                .filter_map(|one| one.join().expect("a try"))
                .collect()
        });
        assert!(failed.is_empty(), "{}", failed.join("\n\n"));
    }
}
