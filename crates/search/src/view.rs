//! Spotlight search UI built with `g1::ui` and `g1::uic`.
//!
//! Keeps the search input focused at all times, supports full keyboard navigation (`Up`/`Down`,
//! `Ctrl+N`/`Ctrl+P`, `Tab` for prefix completion or AI CLI cycling, `Enter`, `Shift+Enter`,
//! `Escape`) and runs searches across the active [`Registry`].

use crate::icons::IconLoader;
use g1::ui::{
    Align, Color, Cx, Edges, Element, ElementId, Justify, Key, Shadows, TextField, View, Visual,
    Waker, column, div, image, label, row, scroll_y, spacer,
};
use g1::uic::{
    Mode, ThemePreset, Tone, UiIcon, badge, card, current_theme, kbd, ornate, search_input,
    separator, tone_text, tr, trn, ui_icon_styled,
};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use tess_search::config::{DEFAULT_CLIS, SearchConfig};
use tess_search::provider::{Outcome, ParsedQuery, Registry, ResultItem};
use tess_ui::Appearance;

const LIST_ID: ElementId = ElementId::new("tess-search-list");

struct SearchReply {
    generation: u64,
    items: Vec<ResultItem>,
}

pub(crate) struct SpotlightView {
    look: Appearance,
    theme_watch: tess_shell::ThemeWatch,
    config: SearchConfig,
    registry: Arc<Registry>,
    query: TextField,
    last_query: String,
    results: Vec<ResultItem>,
    selected: usize,
    status: Option<String>,
    clis: Vec<String>,
    generation: u64,
    pending: bool,
    worker_tx: Option<Sender<(u64, String)>>,
    worker_rx: Option<Receiver<SearchReply>>,
    icons: IconLoader,
    simulate: bool,
    /// Set for a widget that stays running after it closes.
    switch: Option<Arc<Mutex<Switch>>>,
    /// A registry being built again, to replace the one of the last opening.
    rebuilt: Option<Receiver<Registry>>,
}

/// What `tess-shell toggle` and the widget share while it stays running.
#[derive(Default)]
pub(crate) struct Switch {
    pub(crate) open: bool,
    pub(crate) close: bool,
    pub(crate) waker: Option<Waker>,
}

impl SpotlightView {
    pub(crate) fn new(
        config: SearchConfig,
        registry: Registry,
        initial_query: &str,
        simulate: bool,
    ) -> SpotlightView {
        SpotlightView::with_appearance(
            config,
            registry,
            initial_query,
            Appearance::load(),
            simulate,
        )
    }

    pub(crate) fn with_appearance(
        config: SearchConfig,
        registry: Registry,
        initial_query: &str,
        look: Appearance,
        simulate: bool,
    ) -> SpotlightView {
        SpotlightView::with_shared(config, Arc::new(registry), initial_query, look, simulate)
    }

    fn with_shared(
        config: SearchConfig,
        registry: Arc<Registry>,
        initial_query: &str,
        look: Appearance,
        simulate: bool,
    ) -> SpotlightView {
        let clis = config.list_option("projects", "clis", DEFAULT_CLIS);
        let initial_results = registry.search(initial_query, config.max_results);
        let mut field = TextField::new(initial_query);
        field.set_text(initial_query);
        SpotlightView {
            look,
            theme_watch: Default::default(),
            config,
            registry,
            query: field,
            last_query: initial_query.into(),
            results: initial_results,
            selected: 0,
            status: None,
            clis,
            generation: 0,
            pending: false,
            worker_tx: None,
            worker_rx: None,
            icons: IconLoader::new(),
            simulate,
            switch: None,
            rebuilt: None,
        }
    }

    /// Closes the view when `switch` asks for it.
    pub(crate) fn follow(&mut self, switch: Arc<Mutex<Switch>>) {
        self.switch = Some(switch);
    }

    /// A view for the next opening, which shows at once with what this one found and builds the
    /// registry again for what was installed since.
    pub(crate) fn reopened(self, config: SearchConfig, initial_query: &str) -> SpotlightView {
        let (send, receive) = mpsc::channel();
        let again = config.clone();
        std::thread::spawn(move || {
            let _ = send.send(tess_search::providers::build_registry(&again, false));
        });
        let mut view = SpotlightView::with_shared(
            config,
            self.registry,
            initial_query,
            Appearance::load(),
            self.simulate,
        );
        view.icons = self.icons;
        view.switch = self.switch;
        view.rebuilt = Some(receive);
        view
    }

    fn poll_rebuilt(&mut self, cx: &Cx) {
        let Some(Ok(registry)) = self.rebuilt.as_ref().map(Receiver::try_recv) else {
            return;
        };
        self.rebuilt = None;
        self.registry = Arc::new(registry);
        // The worker holds the old one.
        self.worker_tx = None;
        self.worker_rx = None;
        self.ensure_worker(cx);
        self.dispatch_search();
    }

    fn cycle_theme(&mut self, delta: isize) {
        let all = ThemePreset::ALL;
        let idx = all.iter().position(|&p| p == self.look.preset).unwrap_or(0) as isize;
        let next = (idx + delta).rem_euclid(all.len() as isize) as usize;
        self.look.preset = all[next];
    }

    fn toggle_mode(&mut self) {
        self.look.mode = match self.look.mode {
            Mode::Dark => Mode::Light,
            Mode::Light => Mode::Dark,
        };
    }

    /// Creates a synchronous view (no background thread) for deterministic headless tests.
    #[cfg(test)]
    fn new_sync(config: SearchConfig, registry: Registry, initial_query: &str) -> SpotlightView {
        SpotlightView::new(config, registry, initial_query, true)
    }

    fn ensure_worker(&mut self, cx: &Cx) {
        if self.worker_tx.is_some() || cfg!(test) {
            return;
        }
        let waker = cx.waker();
        let (q_tx, q_rx) = mpsc::channel::<(u64, String)>();
        let (r_tx, r_rx) = mpsc::channel::<SearchReply>();
        let registry = Arc::clone(&self.registry);
        let max_results = self.config.max_results;
        std::thread::spawn(move || {
            while let Ok((mut seq, mut raw)) = q_rx.recv() {
                // Drain queued keystrokes so we only evaluate the latest query.
                while let Ok((newer_seq, newer_raw)) = q_rx.try_recv() {
                    seq = newer_seq;
                    raw = newer_raw;
                }
                let items = registry.search(&raw, max_results);
                if r_tx
                    .send(SearchReply {
                        generation: seq,
                        items,
                    })
                    .is_err()
                {
                    break;
                }
                waker.wake();
            }
        });
        self.worker_tx = Some(q_tx);
        self.worker_rx = Some(r_rx);
    }

    fn poll_worker(&mut self) {
        let Some(rx) = &self.worker_rx else {
            return;
        };
        while let Ok(reply) = rx.try_recv() {
            if reply.generation == self.generation {
                self.results = reply.items;
                self.selected = self.selected.min(self.results.len().saturating_sub(1));
                self.pending = false;
            }
        }
    }

    fn dispatch_search(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.selected = 0;
        self.status = None;
        if let Some(tx) = &self.worker_tx {
            self.pending = true;
            let _ = tx.send((self.generation, self.query.text.clone()));
        } else {
            self.results = self
                .registry
                .search(&self.query.text, self.config.max_results);
            self.pending = false;
        }
    }

    /// Scrolls the list so the selected row is in view, from where the rows were laid out in
    /// the previous frame (their rects already include the scroll offset).
    fn reveal_selected(&self, cx: &mut Cx) {
        let (Some(list), Some(row)) = (
            cx.rect_of(LIST_ID),
            cx.rect_of(LIST_ID.child(self.selected as u64 + 100)),
        ) else {
            return;
        };
        let offset = cx.scroll_offset(LIST_ID);
        if let Some(target) = reveal_offset(offset, list.y, list.height, row.y, row.height) {
            cx.set_scroll_offset(LIST_ID, target);
        }
    }

    fn handle_tab(&mut self) {
        let parsed = ParsedQuery::parse(&self.query.text);
        if parsed.listing_prefixes {
            if let Some(item) = self.results.get(self.selected) {
                self.query.set_text(&item.payload);
                self.last_query = self.query.text.clone();
                self.dispatch_search();
            }
            return;
        }
        // In the project picker, Tab cycles the active AI coding CLI (claude -> agy -> codex -> qwen).
        if let Some(prefix) = &parsed.prefix
            && let Some(provider) = self.registry.provider_for_prefix(prefix)
            && provider.id() == "projects"
            && !self.clis.is_empty()
        {
            let cur_idx = self
                .clis
                .iter()
                .position(|c| c.eq_ignore_ascii_case(prefix))
                .unwrap_or(0);
            let next_cli = &self.clis[(cur_idx + 1) % self.clis.len()];
            let updated = if parsed.text.is_empty() {
                format!("/{next_cli} ")
            } else {
                format!("/{next_cli} {}", parsed.text)
            };
            self.query.set_text(&updated);
            self.last_query = self.query.text.clone();
            self.dispatch_search();
            return;
        }
        if !self.results.is_empty() {
            self.selected = (self.selected + 1) % self.results.len();
        }
    }

    fn activate(&mut self, index: usize, secondary: bool, cx: &mut Cx) {
        let Some(item) = self.results.get(index).cloned() else {
            return;
        };
        match self.registry.execute(&item, secondary) {
            Ok(Outcome::Close) => {
                if self.simulate {
                    self.status = Some(tr!("Launched: {title}", title = item.title));
                } else {
                    cx.close();
                }
            }
            Ok(Outcome::CopyAndClose(text)) => {
                cx.set_clipboard(text.clone());
                copy_to_wl_clipboard(&text);
                if self.simulate {
                    self.status = Some(tr!("Copied: {text}", text = text));
                } else {
                    cx.close();
                }
            }
            Ok(Outcome::SetQuery(next)) => {
                self.query.set_text(&next);
                self.last_query = self.query.text.clone();
                self.dispatch_search();
            }
            Ok(Outcome::Message(msg)) => {
                self.status = Some(msg);
            }
            Err(err) => {
                self.status = Some(err);
            }
        }
    }
}

fn copy_to_wl_clipboard(text: &str) {
    if let Ok(mut child) = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}

impl View for SpotlightView {
    fn render(&mut self, cx: &mut Cx) -> Element {
        if !self.simulate {
            self.theme_watch.refresh(cx, &mut self.look);
        }
        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);

        if let Some(switch) = &self.switch {
            let mut switch = switch.lock().unwrap_or_else(PoisonError::into_inner);
            switch.waker = Some(cx.waker());
            if switch.close {
                cx.close();
            }
        }

        self.ensure_worker(cx);
        self.poll_rebuilt(cx);
        self.poll_worker();
        self.icons.ensure_worker(cx.waker());
        self.icons.poll();

        if cx.focused() != self.query.id() {
            cx.focus(self.query.id());
        }

        let keys = cx.key_presses();
        let selected_before = self.selected;
        let mut activate_request: Option<bool> = None;
        for press in keys {
            match press.key {
                Key::Escape => {
                    cx.close();
                    break;
                }
                Key::Down => {
                    if !self.results.is_empty() {
                        self.selected = (self.selected + 1) % self.results.len();
                    }
                }
                Key::Up => {
                    if !self.results.is_empty() {
                        self.selected = self
                            .selected
                            .checked_sub(1)
                            .unwrap_or(self.results.len() - 1);
                    }
                }
                Key::N | Key::J if press.modifiers.ctrl => {
                    if !self.results.is_empty() {
                        self.selected = (self.selected + 1) % self.results.len();
                    }
                }
                Key::P | Key::K if press.modifiers.ctrl => {
                    if !self.results.is_empty() {
                        self.selected = self
                            .selected
                            .checked_sub(1)
                            .unwrap_or(self.results.len() - 1);
                    }
                }
                Key::Tab => self.handle_tab(),
                Key::Enter => activate_request = Some(press.modifiers.shift),
                Key::Right if self.simulate && press.modifiers.ctrl => self.cycle_theme(1),
                Key::Left if self.simulate && press.modifiers.ctrl => self.cycle_theme(-1),
                Key::M if self.simulate && press.modifiers.ctrl => self.toggle_mode(),
                _ => {}
            }
        }

        self.query.placeholder = tr!("Search apps, files, math, or /…");
        let input = ornate(|| search_input("tess-search-input", &mut self.query, "Esc"));
        if self.query.text != self.last_query {
            self.last_query = self.query.text.clone();
            self.dispatch_search();
            cx.set_scroll_offset(LIST_ID, 0.0);
        } else if self.selected != selected_before {
            self.reveal_selected(cx);
        }
        if let Some(secondary) = activate_request {
            self.activate(self.selected, secondary, cx);
        }

        let parsed = ParsedQuery::parse(&self.query.text);
        let active_provider = parsed
            .prefix
            .as_deref()
            .and_then(|p| self.registry.provider_for_prefix(p))
            .map(|p| (p.id().to_owned(), p.translated_label()));

        let mut clicked_index: Option<usize> = None;
        let mut clicked_cli: Option<String> = None;
        let mut theme_delta: isize = 0;
        let mut toggle_mode = false;

        let ui = ornate(|| {
            let t = current_theme();
            let p = &t.palette;
            let row_radius = t.button_radius();

            let mut header = column().gap(6.0).shrink(0.0);

            if self.simulate {
                let mode_label = match self.look.mode {
                    Mode::Dark => tr!("Dark"),
                    Mode::Light => tr!("Light"),
                };
                let prev_btn = row()
                    .id(ElementId::new("sim-theme-prev"))
                    .padding_edges(Edges::xy(7.0, 2.0))
                    .rounded(row_radius)
                    .background(t.control_fill())
                    .hover(Visual::background(p.accent.lerp(p.surface, 0.3)))
                    .child(label("<").text_size(11.0).text_color(p.text).nowrap());
                if prev_btn.clicked() {
                    theme_delta = -1;
                }
                let next_btn = row()
                    .id(ElementId::new("sim-theme-next"))
                    .padding_edges(Edges::xy(7.0, 2.0))
                    .rounded(row_radius)
                    .background(t.control_fill())
                    .hover(Visual::background(p.accent.lerp(p.surface, 0.3)))
                    .child(label(">").text_size(11.0).text_color(p.text).nowrap());
                if next_btn.clicked() {
                    theme_delta = 1;
                }
                let mode_btn = row()
                    .id(ElementId::new("sim-theme-mode"))
                    .padding_edges(Edges::xy(8.0, 2.0))
                    .rounded(row_radius)
                    .background(t.control_fill())
                    .hover(Visual::background(p.accent.lerp(p.surface, 0.3)))
                    .child(
                        label(mode_label)
                            .text_size(11.0)
                            .text_color(p.text)
                            .nowrap(),
                    );
                if mode_btn.clicked() {
                    toggle_mode = true;
                }
                let sim_bar = row()
                    .align(Align::Center)
                    .gap(6.0)
                    .shrink(0.0)
                    .child(ui_icon_styled(
                        UiIcon::Palette,
                        13.0,
                        tone_text(&t, Tone::Accent),
                    ))
                    .child(
                        label(self.look.preset.name())
                            .text_size(11.5)
                            .medium()
                            .text_color(p.text)
                            .nowrap(),
                    )
                    .child(prev_btn)
                    .child(next_btn)
                    .child(mode_btn)
                    .child(spacer())
                    .child(
                        label(tr!("Ctrl+Left/Right theme · Ctrl+M mode"))
                            .text_size(10.5)
                            .text_color(p.muted)
                            .nowrap(),
                    );
                header = header.child(sim_bar);
            }

            header = header.child(input);

            if let Some((ref pid, ref plabel)) = active_provider {
                let mut bar = row()
                    .align(Align::Center)
                    .gap(6.0)
                    .shrink(0.0)
                    .child(badge(plabel, Tone::Accent));
                if pid == "projects" {
                    let active_cli = parsed.prefix.as_deref().unwrap_or("");
                    for cli in &self.clis {
                        let is_active = cli.eq_ignore_ascii_case(active_cli)
                            || (active_cli == "projects" || active_cli == "p")
                                && self.clis.first().is_some_and(|first| first == cli);
                        let pill_id = ElementId::new(cli).child(1);
                        let pill = row()
                            .id(pill_id)
                            .padding_edges(Edges::xy(8.0, 2.0))
                            .rounded(row_radius)
                            .background(if is_active {
                                p.accent
                            } else {
                                t.control_fill()
                            })
                            .hover(Visual::background(p.accent.lerp(p.surface, 0.3)))
                            .child(
                                label(cli.clone())
                                    .text_size(11.0)
                                    .medium()
                                    .text_color(if is_active { p.on_accent } else { p.text })
                                    .nowrap(),
                            );
                        if pill.clicked() {
                            clicked_cli = Some(cli.clone());
                        }
                        bar = bar.child(pill);
                    }
                }
                header = header.child(bar);
            }

            let mut list = scroll_y(LIST_ID)
                .grow(1.0)
                .gap(3.0)
                .padding_edges(Edges::xy(2.0, 2.0));

            if self.results.is_empty() {
                let empty_msg = if self.pending {
                    tr!("Searching…")
                } else if self.query.text.trim().is_empty() {
                    tr!("Type to search, or enter / to pick a provider")
                } else {
                    tr!("No matching results")
                };
                list = list.child(
                    row()
                        .height(56.0)
                        .shrink(0.0)
                        .align(Align::Center)
                        .justify(Justify::Center)
                        .child(label(empty_msg).text_size(13.0).text_color(p.muted)),
                );
            } else {
                for (idx, item) in self.results.iter().enumerate() {
                    let selected = idx == self.selected;
                    let bg = if selected {
                        p.accent
                    } else {
                        Color::TRANSPARENT
                    };
                    let fg = if selected { p.on_accent } else { p.text };
                    let sub_fg = if selected {
                        p.on_accent.with_alpha(0.82)
                    } else {
                        p.muted
                    };
                    let icon_col = if selected {
                        p.on_accent
                    } else {
                        tone_text(&t, Tone::Accent)
                    };

                    let mut text_col = column()
                        .id(LIST_ID.child(idx as u64 + 1000))
                        .grow(1.0)
                        .min_width(0.0)
                        .clip()
                        .gap(1.0)
                        .child(
                            label(item.title.clone())
                                .text_size(13.5)
                                .medium()
                                .text_color(fg)
                                .truncate(),
                        );
                    if !item.subtitle.is_empty() {
                        text_col = text_col.child(
                            label(item.subtitle.clone())
                                .text_size(11.5)
                                .text_color(sub_fg)
                                .truncate(),
                        );
                    }

                    let badge_el = div()
                        .id(LIST_ID.child(idx as u64 + 2000))
                        .shrink(0.0)
                        .padding_edges(Edges::xy(7.0, 2.0))
                        .rounded(row_radius)
                        .background(if selected {
                            p.on_accent.with_alpha(0.18)
                        } else {
                            t.control_fill()
                        })
                        .child(
                            label(item.badge.clone())
                                .text_size(10.5)
                                .medium()
                                .text_color(if selected { p.on_accent } else { p.muted })
                                .nowrap(),
                        );

                    let icon_el = if let Some(img) = item
                        .icon_name
                        .as_deref()
                        .and_then(|name| self.icons.get(name))
                    {
                        image(&img).width(20.0).height(20.0).shrink(0.0)
                    } else {
                        ui_icon_styled(item.icon, 16.0, icon_col).shrink(0.0)
                    };

                    let row_el = row()
                        .id(LIST_ID.child(idx as u64 + 100))
                        .shrink(0.0)
                        .align(Align::Center)
                        .gap(10.0)
                        .padding_edges(Edges::xy(10.0, 7.0))
                        .rounded(row_radius)
                        .background(bg)
                        .hover(Visual::background(if selected {
                            p.accent
                        } else {
                            t.control_fill()
                        }))
                        .child(icon_el)
                        .child(text_col)
                        .child(badge_el);

                    if row_el.clicked() {
                        clicked_index = Some(idx);
                    }
                    list = list.child(row_el);
                }
            }

            let mut footer = row()
                .shrink(0.0)
                .align(Align::Center)
                .gap(8.0)
                .child(kbd("↑↓"))
                .child(
                    label(tr!("Navigate"))
                        .text_size(11.0)
                        .text_color(p.muted)
                        .nowrap(),
                )
                .child(kbd("↵"))
                .child(
                    label(tr!("Open"))
                        .text_size(11.0)
                        .text_color(p.muted)
                        .nowrap(),
                )
                .child(kbd("Tab"))
                .child(
                    label(tr!("Complete"))
                        .text_size(11.0)
                        .text_color(p.muted)
                        .nowrap(),
                )
                .child(kbd("/"))
                .child(
                    label(tr!("Providers"))
                        .text_size(11.0)
                        .text_color(p.muted)
                        .nowrap(),
                )
                .child(spacer());

            if let Some(status) = &self.status {
                footer = footer.child(
                    label(status.clone())
                        .text_size(11.0)
                        .text_color(tone_text(&t, Tone::Accent))
                        .truncate(),
                );
            } else {
                footer = footer.child(
                    row()
                        .align(Align::Center)
                        .gap(4.0)
                        .child(ui_icon_styled(UiIcon::Search, 12.0, p.muted))
                        .child(
                            label(trn!(self.results.len() as u64, "{n} result", "{n} results"))
                                .text_size(11.0)
                                .text_color(p.muted)
                                .nowrap(),
                        ),
                );
            }

            let overlay_fill = self.look.panel_fill();

            card()
                .full_size()
                .background(overlay_fill)
                .shadows(Shadows::default())
                .gap(8.0)
                .child(header)
                .child(separator())
                .child(list)
                .child(separator())
                .child(footer)
        });

        if theme_delta != 0 {
            self.cycle_theme(theme_delta);
        }
        if toggle_mode {
            self.toggle_mode();
        }
        if let Some(idx) = clicked_index {
            self.selected = idx;
            self.activate(idx, false, cx);
        }
        if let Some(cli) = clicked_cli {
            let next = if parsed.text.is_empty() {
                format!("/{cli} ")
            } else {
                format!("/{cli} {}", parsed.text)
            };
            self.query.set_text(&next);
            self.last_query = self.query.text.clone();
            self.dispatch_search();
        }

        ui
    }
}

/// The scroll offset that brings a row at `row_y` (as laid out with `offset`) fully into a list
/// at `list_y`, or `None` when it is in view.
fn reveal_offset(offset: f32, list_y: f32, list_h: f32, row_y: f32, row_h: f32) -> Option<f32> {
    // The list's own padding.
    const PAD: f32 = 2.0;
    let top = row_y - list_y;
    if top < PAD {
        Some((offset + top - PAD).max(0.0))
    } else if top + row_h > list_h - PAD {
        Some(offset + top + row_h - (list_h - PAD))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{InputEvent, Size, Theme, Ui};
    use tess_search::providers;

    fn key_down(key: Key) -> InputEvent {
        InputEvent::KeyDown { key, repeat: false }
    }

    #[test]
    fn keyboard_navigation_and_calc_copy_work_headlessly() {
        let cfg = SearchConfig::default();
        let reg = providers::build_registry(&cfg, true);
        let mut view = SpotlightView::new_sync(cfg, reg, "6 * 7");
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(680.0, 480.0);

        ui.frame(&mut view, size, 1.0, 0.0);
        assert!(!view.results.is_empty());
        assert_eq!(view.results[0].title, "42");

        ui.push_event(key_down(Key::Enter));
        ui.frame(&mut view, size, 1.0, 0.016);
        assert_eq!(view.status.as_deref(), Some("Copied: 42"));
    }

    #[test]
    fn reveal_offset_scrolls_only_rows_out_of_view() {
        // A 200 high list at y 100 scrolled by 40.
        assert_eq!(reveal_offset(40.0, 100.0, 200.0, 150.0, 40.0), None);
        assert_eq!(reveal_offset(40.0, 100.0, 200.0, 280.0, 40.0), Some(62.0));
        assert_eq!(reveal_offset(40.0, 100.0, 200.0, 90.0, 40.0), Some(28.0));
        assert_eq!(reveal_offset(5.0, 100.0, 200.0, 60.0, 40.0), Some(0.0));
    }

    #[test]
    fn arrow_keys_keep_the_selected_row_in_view() {
        struct Probe<'a>(
            &'a mut SpotlightView,
            Option<(f32, g1::ui::Rect, g1::ui::Rect)>,
        );
        impl View for Probe<'_> {
            fn render(&mut self, cx: &mut Cx) -> Element {
                let el = self.0.render(cx);
                let row = LIST_ID.child(self.0.selected as u64 + 100);
                self.1 = cx
                    .rect_of(LIST_ID)
                    .zip(cx.rect_of(row))
                    .map(|(list, row)| (cx.scroll_offset(LIST_ID), list, row));
                el
            }
        }
        let cfg = SearchConfig::default();
        let reg = providers::build_registry(&cfg, true);
        let mut view = SpotlightView::new_sync(cfg, reg, "6 * 7");
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(680.0, 480.0);
        ui.frame(&mut view, size, 1.0, 0.0);
        let item = view.results[0].clone();
        view.results = vec![item; 30];

        let mut probe = Probe(&mut view, None);
        for _ in 0..20 {
            ui.push_event(key_down(Key::Down));
            ui.frame(&mut probe, size, 1.0, 0.016);
            ui.frame(&mut probe, size, 1.0, 0.016);
        }
        let (offset, list, row) = probe.1.expect("the list and the row are laid out");
        assert!(offset > 0.0, "the list scrolled");
        assert!(row.y >= list.y && row.y + row.height <= list.y + list.height + 0.5);

        // Wrapping to the top scrolls back up.
        for _ in 0..10 {
            ui.push_event(key_down(Key::Down));
        }
        ui.frame(&mut probe, size, 1.0, 0.016);
        ui.frame(&mut probe, size, 1.0, 0.016);
        assert_eq!(probe.0.selected, 0);
        assert_eq!(probe.1.map(|(offset, ..)| offset), Some(0.0));
    }

    #[test]
    fn tab_cycles_ai_cli_in_project_picker() {
        let cfg = SearchConfig::default();
        let reg = providers::build_registry(&cfg, true);
        let mut view = SpotlightView::new_sync(cfg, reg, "/claude ");
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(680.0, 480.0);

        ui.frame(&mut view, size, 1.0, 0.0);
        ui.push_event(key_down(Key::Tab));
        ui.frame(&mut view, size, 1.0, 0.016);
        assert_eq!(view.query.text, "/agy ");

        ui.push_event(key_down(Key::Tab));
        ui.frame(&mut view, size, 1.0, 0.016);
        assert_eq!(view.query.text, "/codex ");
    }

    #[test]
    fn escape_requests_close() {
        let cfg = SearchConfig::default();
        let reg = providers::build_registry(&cfg, true);
        let mut view = SpotlightView::new_sync(cfg, reg, "");
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(680.0, 480.0);

        ui.frame(&mut view, size, 1.0, 0.0);
        ui.push_event(key_down(Key::Escape));
        ui.frame(&mut view, size, 1.0, 0.016);
        assert!(ui.close_requested());
    }

    #[test]
    fn long_text_truncates_before_right_badge() {
        let cfg = SearchConfig::default();
        let reg = Registry::new();
        let mut view = SpotlightView::new_sync(cfg, reg, "");
        view.results = vec![ResultItem {
            provider_id: "apps".into(),
            badge: "App".into(),
            title: "Vesktop — A custom Discord desktop app with a very long display name".into(),
            subtitle: "An extremely long description that should never overflow under the right-hand App badge or past the window edge".into(),
            payload: String::new(),
            icon: UiIcon::Grid,
            icon_name: None,
            score: 100,
        }];
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(680.0, 480.0);

        ui.frame(&mut view, size, 1.0, 0.0);
        let text_rect = ui.rect_of(LIST_ID.child(1000)).expect("text column rect");
        let badge_rect = ui.rect_of(LIST_ID.child(2000)).expect("badge rect");
        assert!(
            text_rect.x + text_rect.width <= badge_rect.x,
            "text column ({text_rect:?}) overlapped badge ({badge_rect:?})"
        );
        assert!(
            badge_rect.x + badge_rect.width <= size.width,
            "badge ({badge_rect:?}) overflowed viewport width ({})",
            size.width
        );
    }
}
