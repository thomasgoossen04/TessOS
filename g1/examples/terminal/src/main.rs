//! A terminal emulator in a window: your shell, or the command given as arguments.

#![allow(clippy::print_stderr)]

use std::process::{Command, ExitCode};

use g1::terminal::{Terminal, TerminalOptions};
use g1::ui::{
    Action, AppOptions, Color, Cx, Element, InputEvent, Theme, View, WindowOptions, column, run,
};

const BIGGER: Action = Action::new(1);
const SMALLER: Action = Action::new(2);
const RESET: Action = Action::new(3);

struct App {
    terminal: Terminal,
    name: String,
    /// Wheel travel with Ctrl held that has not made a whole step.
    wheel: f32,
}

impl App {
    /// One font size step for each notch of the wheel turned with Ctrl held.
    fn zoom_with_wheel(&mut self, cx: &Cx) {
        if !cx.modifiers().ctrl {
            self.wheel = 0.0;
            return;
        }
        for event in cx.events() {
            if let InputEvent::Scroll { y, .. } = event {
                self.wheel += y;
            }
        }
        let steps = self.wheel.trunc();
        self.wheel -= steps;
        if steps != 0.0 {
            let size = self.terminal.font_size() + steps;
            self.terminal.set_font_size(size);
        }
    }
}

impl View for App {
    fn render(&mut self, cx: &mut Cx) -> Element {
        if self.terminal.exit_status().is_some() {
            cx.close();
        }
        self.zoom_with_wheel(cx);
        let title = self.terminal.title();
        cx.set_window_title(if title.is_empty() { &self.name } else { &title });
        column()
            .full_size()
            .padding(6.0)
            .shortcut("Ctrl+=", BIGGER)
            .shortcut("Ctrl+-", SMALLER)
            .shortcut("Ctrl+0", RESET)
            .child(self.terminal.view(cx, "terminal"))
    }

    fn on_action(&mut self, action: Action, _cx: &mut Cx) {
        let size = self.terminal.font_size();
        self.terminal.set_font_size(match action {
            BIGGER => size + 1.0,
            SMALLER => size - 1.0,
            _ => TerminalOptions::default().font_size,
        });
    }
}

/// The program named by the arguments, or else the user's shell.
fn command() -> (Command, String) {
    let mut arguments = std::env::args_os().skip(1);
    let program = arguments.next().unwrap_or_else(|| {
        let (variable, fallback) = if cfg!(windows) {
            ("COMSPEC", "cmd.exe")
        } else {
            ("SHELL", "/bin/sh")
        };
        std::env::var_os(variable).unwrap_or_else(|| fallback.into())
    });
    let name = std::path::Path::new(&program)
        .file_name()
        .unwrap_or(&program)
        .to_string_lossy()
        .into_owned();
    let mut command = Command::new(program);
    command.args(arguments);
    (command, name)
}

fn main() -> ExitCode {
    let (command, name) = command();
    let options = TerminalOptions::default();
    let background = options.colors.background;
    let terminal = match Terminal::spawn(command, options) {
        Ok(terminal) => terminal,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let mut theme = Theme::dark();
    theme.background = Color::hex(
        u32::from(background.r) << 16 | u32::from(background.g) << 8 | u32::from(background.b),
    );
    let window = WindowOptions {
        title: name.clone(),
        size: (800, 500),
        ..WindowOptions::default()
    };
    let app = AppOptions {
        window,
        theme,
        storage_id: Some("g1-example-terminal".into()),
        ..AppOptions::default()
    };
    let mut view = App {
        terminal,
        name,
        wheel: 0.0,
    };
    match run(&mut view, app) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
