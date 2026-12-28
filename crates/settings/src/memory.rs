//! The Memory page: how full the memory is, the protection against running out of it, and the swap.
//! `tess-memory` reads the state, without a password, and makes the changes.

use g1::uic::tr;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use g1::ui::{Cx, Element, column};
use g1::uic::{
    Tone, callout, muted, progress_bar, select_scrolling, settings_row, settings_section,
};

use crate::admin::{Admin, Outcome};
use crate::view::{MENU_ROWS, switch};
use crate::work::{Job, Work};

const HELPER: &str = "/usr/bin/tess-memory";
const EVERY: Duration = Duration::from_secs(2);
const GIB: u64 = 1 << 30;
/// The compressed memory as `tess-memory` names it, and on the page.
const COMPRESSED: [&str; 4] = ["off", "auto", "half", "full"];
/// The page files offered, in GB; 0 is none.
const PAGE_FILES: [u64; 7] = [0, 4, 8, 16, 32, 64, 128];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct State {
    total: u64,
    available: u64,
    /// A name of [`COMPRESSED`], or another for a size of the owner's own.
    compressed: String,
    compressed_size: u64,
    compressed_used: u64,
    page_file: u64,
    page_file_used: u64,
    /// The bytes on the disk that a page file could take.
    room: u64,
    protection: bool,
}

impl State {
    fn parse(text: &str) -> State {
        let get = |key: &str| {
            text.lines()
                .filter_map(|line| line.split_once('\t'))
                .find(|(name, _)| *name == key)
                .map_or("", |(_, value)| value)
        };
        let bytes = |key| get(key).parse().unwrap_or(0);
        State {
            total: bytes("total"),
            available: bytes("available"),
            compressed: get("compressed").into(),
            compressed_size: bytes("compressed-size"),
            compressed_used: bytes("compressed-used"),
            page_file: bytes("page-file-size"),
            page_file_used: bytes("page-file-used"),
            room: bytes("room"),
            protection: get("protection") == "yes",
        }
    }

    fn sample() -> State {
        State {
            total: 32 * GIB,
            available: 19 * GIB,
            compressed: "auto".into(),
            compressed_size: 8 * GIB,
            compressed_used: 3 * GIB / 2,
            page_file: 16 * GIB,
            page_file_used: GIB / 4,
            room: 70 * GIB,
            protection: true,
        }
    }

    /// The size of the page file in GB.
    fn page_file_gb(&self) -> u64 {
        self.page_file.div_ceil(GIB)
    }

    /// The page files that fit on the disk, with the one there is.
    fn page_files(&self) -> Vec<u64> {
        let now = self.page_file_gb();
        let mut sizes: Vec<u64> = PAGE_FILES
            .into_iter()
            .filter(|gb| *gb == 0 || gb * GIB <= self.room + self.page_file)
            .collect();
        if !sizes.contains(&now) {
            sizes.push(now);
            sizes.sort_unstable();
        }
        sizes
    }
}

fn read() -> Result<State, String> {
    let out = Command::new(HELPER)
        .arg("report")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| tr!("can't run {HELPER}: {e}", HELPER = HELPER, e = e))?;
    if out.status.success() {
        Ok(State::parse(&String::from_utf8_lossy(&out.stdout)))
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

#[allow(clippy::cast_precision_loss)]
fn used_row(title: &str, used: u64, size: u64) -> Element {
    let gb = |bytes: u64| bytes as f64 / GIB as f64;
    let fraction = used as f32 / size.max(1) as f32;
    let tone = if fraction > 0.9 {
        Tone::Danger
    } else {
        Tone::Accent
    };
    settings_row(
        title,
        &tr!(
            "{used} of {size} GB in use",
            used = format!("{:.1}", gb(used)),
            size = format!("{:.1}", gb(size))
        ),
        column().width(200.0).child(progress_bar(fraction, tone)),
    )
}

pub(crate) struct MemoryPage {
    state: Option<Result<State, String>>,
    read_at: Option<Instant>,
    reading: Option<Receiver<Result<State, String>>>,
    applying: Option<Receiver<Outcome>>,
    outcome: Option<Outcome>,
    open: [bool; 2],
}

impl MemoryPage {
    pub(crate) fn new() -> MemoryPage {
        MemoryPage {
            state: None,
            read_at: None,
            reading: None,
            applying: None,
            outcome: None,
            open: [false; 2],
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        self.read_at = Some(Instant::now());
        if work.simulated() {
            self.state.get_or_insert_with(|| Ok(State::sample()));
        } else if self.reading.is_none() {
            self.reading = Some(work.spawn(read));
        }
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(state) = self.reading.poll() {
            self.state = Some(state);
        }
        match self.applying.as_ref().map(Receiver::try_recv) {
            Some(Ok(outcome)) => {
                self.applying = None;
                self.outcome = Some(outcome);
                self.refresh(work);
            }
            // The dialog was cancelled.
            Some(Err(TryRecvError::Disconnected)) => self.applying = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    fn change(&mut self, admin: &mut Admin, what: &str, args: [String; 2], done: &str) {
        let done = done.to_owned();
        self.outcome = None;
        self.applying = Some(admin.ask(what, move |sudo| {
            sudo.run(HELPER, &[&args[0], &args[1]])?;
            Ok(done)
        }));
    }

    pub(crate) fn render(&mut self, cx: &mut Cx, work: &Work, admin: &mut Admin) -> Element {
        if self.read_at.is_none_or(|at| at.elapsed() >= EVERY) {
            self.refresh(work);
        }
        cx.request_redraw_after(EVERY);
        let mut page = column().gap(24.0);
        if self.applying.is_some() && !admin.asking() {
            page = page.child(muted(&tr!("Changing the memory settings…")));
        }
        match &self.outcome {
            Some(Ok(done)) => page = page.child(callout(&tr!("Memory"), done, Tone::Success)),
            Some(Err(e)) => page = page.child(callout(&tr!("Memory"), e, Tone::Danger)),
            None => {}
        }
        let state = match &self.state {
            None => return page.child(muted(&tr!("Reading the memory…"))),
            Some(Err(e)) => return page.child(callout(&tr!("Memory"), e, Tone::Danger)),
            Some(Ok(state)) => state.clone(),
        };
        let mut rows = vec![used_row(
            &tr!("Memory"),
            state.total.saturating_sub(state.available),
            state.total,
        )];
        if state.compressed_size > 0 {
            rows.push(used_row(
                &tr!("Compressed memory"),
                state.compressed_used,
                state.compressed_size,
            ));
        }
        if state.page_file > 0 {
            rows.push(used_row(
                &tr!("Page file"),
                state.page_file_used,
                state.page_file,
            ));
        }
        page.child(settings_section(&tr!("In use"), "", rows))
            .child(self.swap(admin, &state))
            .child(self.protection(admin, &state))
    }

    fn protection(&mut self, admin: &mut Admin, state: &State) -> Element {
        let mut on = state.protection;
        let toggle = switch("memory-protection", &mut on).disabled(self.applying.is_some());
        if on != state.protection && self.applying.is_none() {
            let (what, word, done) = if on {
                (
                    tr!("Close the largest program when the memory runs out."),
                    "on",
                    tr!("The protection is on."),
                )
            } else {
                (
                    tr!("Turn off the protection against running out of memory."),
                    "off",
                    tr!("The protection is off."),
                )
            };
            self.change(admin, &what, ["protection".into(), word.into()], &done);
        }
        settings_section(
            &tr!("When the memory runs out"),
            "",
            vec![settings_row(
                &tr!("Close the largest program"),
                &tr!(
                    "Before the computer freezes. What wasn't saved in that program is lost, and a \
                 notification names it. The desktop itself is spared."
                ),
                toggle,
            )],
        )
    }

    fn swap(&mut self, admin: &mut Admin, state: &State) -> Element {
        let busy = self.applying.is_some();
        let titles = [
            tr!("Off"),
            tr!("Automatic"),
            tr!("Half the memory"),
            tr!("All of the memory"),
        ];
        let mut kinds: Vec<(&str, &str)> = COMPRESSED
            .iter()
            .zip(&titles)
            .map(|(name, title)| (*name, title.as_str()))
            .collect();
        let own = tr!("Your own size");
        if !kinds.iter().any(|(name, _)| *name == state.compressed) {
            kinds.push((&state.compressed, &own));
        }
        let names: Vec<&str> = kinds.iter().map(|(_, title)| *title).collect();
        let now = kinds.iter().position(|(name, _)| *name == state.compressed);
        let mut kind = now.unwrap_or(0);
        let compressed = select_scrolling(
            "memory-compressed",
            &names,
            &mut kind,
            &mut self.open[0],
            MENU_ROWS,
        )
        .width(180.0)
        .disabled(busy);

        let sizes = state.page_files();
        let names: Vec<String> = sizes
            .iter()
            .map(|gb| match gb {
                0 => tr!("Off"),
                gb => tr!("{gb} GB", gb = gb),
            })
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let current = state.page_file_gb();
        let mut size = sizes.iter().position(|gb| *gb == current).unwrap_or(0);
        let page_file = select_scrolling(
            "memory-page-file",
            &names,
            &mut size,
            &mut self.open[1],
            MENU_ROWS,
        )
        .width(180.0)
        .disabled(busy);

        if !busy && Some(kind) != now {
            self.change(
                admin,
                &tr!("Change the size of the compressed memory."),
                ["compressed".into(), kinds[kind].0.into()],
                &tr!("The compressed memory is changed."),
            );
        } else if !busy && sizes[size] != current {
            let gb = sizes[size];
            let (what, done) = if gb == 0 {
                (
                    tr!("Delete the page file."),
                    tr!("The page file is deleted."),
                )
            } else {
                (
                    tr!("Make a page file of {gb} GB on the system drive.", gb = gb),
                    tr!("The page file is in use."),
                )
            };
            self.change(admin, &what, ["page-file".into(), gb.to_string()], &done);
        }
        settings_section(
            &tr!("More room than the memory"),
            &tr!("Where parts of programs that aren't in use go when the memory fills up."),
            vec![
                settings_row(
                    &tr!("Compressed memory"),
                    &tr!(
                        "Fast, and takes about a third of the space. Automatic is half the memory, 8 GB \
                     at most."
                    ),
                    compressed,
                ),
                settings_row(
                    &tr!("Page file"),
                    &tr!(
                        "On the system drive, used once the compressed memory is full. Slow, but it \
                     holds what programs keep without using."
                    ),
                    page_file,
                ),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_of_tess_memory_is_read() {
        let state = State::parse(
            "total\t34359738368\navailable\t20401094656\ncompressed\tauto\n\
             compressed-size\t8589934592\ncompressed-used\t1610612736\n\
             page-file-size\t17179869184\npage-file-used\t268435456\nroom\t75161927680\n\
             protection\tyes\n",
        );
        assert_eq!(state, State::sample());
    }

    #[test]
    fn page_files_fit_the_disk() {
        let mut state = State {
            room: 10 * GIB,
            ..State::default()
        };
        assert_eq!(state.page_files(), [0, 4, 8]);
        // The kernel counts a page less than the file has.
        state.page_file = 12 * GIB - 4096;
        assert_eq!(state.page_files(), [0, 4, 8, 12, 16]);
    }
}
