//! A chat on the terminal: a transcript that follows a streamed reply, a message box, and a
//! confirmation popup for a command the assistant wants to run. The assistant is scripted.

use std::time::Duration;

use g1::tui::{
    Block, Clear, Color, Constraint, Error, Event, Frame, Input, InputState, KeyCode, Layout, Line,
    Paragraph, Stylize, Terminal, Text,
};

const REPLY: &str = "Your display manager failed to start because the graphics driver module \
    didn't load after the last kernel update. I can rebuild it for the running kernel.";
const COMMAND: &str = "dkms autoinstall";

#[derive(Default)]
struct Chat {
    messages: Vec<(&'static str, String)>,
    input: InputState,
    /// Words of the reply still to arrive.
    incoming: Vec<&'static str>,
    confirm: bool,
    /// Rows scrolled up from the end of the transcript.
    back: usize,
}

impl Chat {
    fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let width = area.width.saturating_sub(2);
        let input_rows = self.input.height(width).min(6) as u16;
        let [transcript, message, help] = Layout::vertical([
            Constraint::Fill(1),
            Constraint::Length(input_rows + 2),
            Constraint::Length(1),
        ])
        .areas(area);

        let mut text = Text::default();
        for (who, body) in &self.messages {
            let color = if *who == "you" {
                Color::Cyan
            } else {
                Color::Green
            };
            text.push(who.fg(color).bold());
            for line in body.split('\n') {
                text.push(line.to_string());
            }
            text.push("");
        }
        let block = Block::bordered().title(" tess fix ".bold());
        let inner = block.inner(transcript);
        let paragraph = Paragraph::new(text).wrap();
        let end = paragraph
            .line_count(inner.width)
            .saturating_sub(usize::from(inner.height));
        self.back = self.back.min(end);
        frame.render_widget(block, transcript);
        frame.render_widget(paragraph.scroll(end - self.back), inner);

        let input = Input::new()
            .block(Block::bordered())
            .placeholder("Describe what is wrong");
        frame.render_stateful_widget(input, message, &mut self.input);
        frame.render_widget(
            Line::from("Enter send  Alt+Enter new line  PgUp/PgDn scroll  Ctrl+C quit".dim()),
            help,
        );

        if self.confirm {
            let popup = area.centered(44, 6);
            let question = Text::from(vec![
                Line::raw("Run this command as root?"),
                Line::from(COMMAND.yellow().bold()).centered(),
                Line::raw(""),
                Line::raw("y runs it, n declines").centered(),
            ]);
            frame.render_widget(Clear, popup);
            frame.render_widget(Paragraph::new(question).block(Block::bordered()), popup);
            frame.buffer_mut().cursor = None;
        }
    }

    /// `false` to quit.
    fn handle(&mut self, event: Event) -> bool {
        if let Event::Key(key) = &event {
            if key.is_ctrl('c') {
                return false;
            }
            if self.confirm {
                let answer = match key.code {
                    KeyCode::Char('y') => "That was a rehearsal: nothing ran.",
                    KeyCode::Char('n') | KeyCode::Esc => "Nothing ran.",
                    _ => return true,
                };
                self.confirm = false;
                self.messages.push(("tess", answer.to_string()));
                return true;
            }
            match key.code {
                KeyCode::PageUp => self.back += 5,
                KeyCode::PageDown => self.back = self.back.saturating_sub(5),
                KeyCode::Enter if !key.modifiers.alt && self.incoming.is_empty() => {
                    if !self.input.value().trim().is_empty() {
                        self.messages.push(("you", self.input.take()));
                        self.messages.push(("tess", String::new()));
                        self.incoming = REPLY.split(' ').rev().collect();
                        self.back = 0;
                    }
                }
                _ => {
                    self.input.handle(&event);
                }
            }
        } else {
            self.input.handle(&event);
        }
        true
    }

    /// Takes the next word of the reply.
    fn stream(&mut self) {
        let (Some(word), Some((_, body))) = (self.incoming.pop(), self.messages.last_mut()) else {
            return;
        };
        body.push_str(word);
        body.push(' ');
        self.confirm = self.incoming.is_empty();
    }
}

fn main() -> Result<(), Error> {
    let mut terminal = Terminal::open()?;
    let mut chat = Chat::default();
    loop {
        terminal.draw(|frame| chat.draw(frame))?;
        let wait = if chat.incoming.is_empty() {
            Duration::from_secs(60)
        } else {
            Duration::from_millis(60)
        };
        match terminal.poll_event(wait)? {
            Some(Event::Key(key)) if key.is_ctrl('l') => terminal.clear(),
            Some(event) => {
                if !chat.handle(event) {
                    return Ok(());
                }
            }
            None => chat.stream(),
        }
    }
}
