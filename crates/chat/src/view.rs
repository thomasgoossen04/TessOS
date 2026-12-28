//! Tess widget UI: opens as a spotlight-like prompt and expands into a streaming chat window
//! with past conversations and inline action approvals (including masked sudo password entry).

use crate::worker::AgentHandle;
use g1::ui::{
    Align, Cx, Edges, Element, ElementId, Justify, Key, Shadows, TextField, View, Visual, column,
    div, label, row, scroll_y, spacer,
};
use g1::uic::{
    Mode, Size, ThemePreset, Tone, UiIcon, Variant, badge, btn, card, current_theme, kbd, ornate,
    separator, text_field, tone_border, tone_surface, tone_text, tr, ui_icon_styled,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tess_ui::Appearance;

const FEED_ID: ElementId = ElementId::new("tess-chat-feed");
const HISTORY_ID: ElementId = ElementId::new("tess-chat-history");

pub(crate) struct ChatView {
    look: Appearance,
    theme_watch: tess_shell::ThemeWatch,
    overrides: crate::ThemeOverrides,
    agent: Arc<AgentHandle>,
    prompt: TextField,
    password: TextField,
    show_password: bool,
    show_history: bool,
    window_expanded: bool,
    wants_expand: bool,
    toggle_requested: Arc<AtomicBool>,
    simulate: bool,
    last_entry_count: usize,
    last_stream_len: usize,
}

impl ChatView {
    pub(crate) fn new(
        overrides: crate::ThemeOverrides,
        agent: Arc<AgentHandle>,
        window_expanded: bool,
        toggle_requested: Arc<AtomicBool>,
        simulate: bool,
    ) -> ChatView {
        let prompt = TextField::new("");
        let mut look = Appearance::load();
        overrides.apply(&mut look);
        ChatView {
            look,
            overrides,
            theme_watch: Default::default(),
            agent,
            prompt,
            password: TextField::default().with_secret(),
            show_password: false,
            show_history: false,
            window_expanded,
            wants_expand: false,
            toggle_requested,
            simulate,
            last_entry_count: 0,
            last_stream_len: 0,
        }
    }

    pub(crate) fn wants_expand(&self) -> bool {
        self.wants_expand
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

    fn submit_prompt(&mut self, cx: &mut Cx) {
        let text = self.prompt.text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.prompt.set_text("");
        self.agent.send_prompt(text);
        if !self.window_expanded {
            self.wants_expand = true;
            cx.close();
        }
    }
}

impl View for ChatView {
    fn render(&mut self, cx: &mut Cx) -> Element {
        if !self.simulate {
            self.theme_watch.refresh(cx, &mut self.look);
            self.overrides.apply(&mut self.look);
        }
        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);

        self.agent.set_waker(cx.waker());

        if self.toggle_requested.swap(false, Ordering::SeqCst) {
            cx.close();
        }

        // Snapshot state for this frame without holding the mutex while building UI.
        let (
            server_label,
            expanded,
            busy,
            entries,
            streaming_text,
            streaming_reasoning,
            approval_info,
            past_chats,
        ) = {
            let st = self.agent.state.lock().expect("state");
            let entries = st
                .active_chat
                .as_ref()
                .map(|c| c.entries.clone())
                .unwrap_or_default();
            let approval_info = st
                .pending_approval
                .as_ref()
                .map(|a| (a.preview.clone(), a.needs_sudo));
            (
                st.server_label.clone(),
                st.expanded,
                st.busy,
                entries,
                st.streaming_text.clone(),
                st.streaming_reasoning.clone(),
                approval_info,
                st.past_chats.clone(),
            )
        };

        if expanded && !self.window_expanded {
            self.wants_expand = true;
            cx.close();
        }

        // Auto-scroll to bottom when new entries or streamed text arrive.
        if entries.len() != self.last_entry_count || streaming_text.len() != self.last_stream_len {
            self.last_entry_count = entries.len();
            self.last_stream_len = streaming_text.len();
            cx.set_scroll_offset(FEED_ID, 1_000_000.0);
        }

        // Focus the password field when a sudo approval is open, otherwise keep the prompt focused.
        if let Some((_, true)) = approval_info {
            if cx.focused() != self.password.id() {
                cx.focus(self.password.id());
            }
        } else if cx.focused() != self.prompt.id() {
            cx.focus(self.prompt.id());
        }

        let keys = cx.key_presses();
        let mut submit = false;
        let mut approve_now = false;
        let mut decline_now = false;
        for press in keys {
            match press.key {
                Key::Escape => {
                    if approval_info.is_some() {
                        decline_now = true;
                    } else {
                        cx.close();
                    }
                    break;
                }
                Key::Enter if !press.modifiers.shift => {
                    if approval_info.is_some() {
                        approve_now = true;
                    } else if !busy {
                        submit = true;
                    }
                }
                Key::Right if self.simulate && press.modifiers.ctrl => self.cycle_theme(1),
                Key::Left if self.simulate && press.modifiers.ctrl => self.cycle_theme(-1),
                Key::M if self.simulate && press.modifiers.ctrl => self.toggle_mode(),
                _ => {}
            }
        }

        let mut clicked_send = false;
        let mut clicked_stop = false;
        let mut clicked_new = false;
        let mut clicked_history = false;
        let mut clicked_hide = false;
        let mut clicked_approve = false;
        let mut clicked_decline = false;
        let mut clicked_toggle_pw = false;
        let mut load_chat_idx: Option<usize> = None;
        let mut theme_delta: isize = 0;
        let mut toggle_mode = false;

        self.prompt.placeholder = tr!("Ask Tess anything…");
        self.password.placeholder = tr!("Account password for sudo");
        let ui = ornate(|| {
            let t = current_theme();
            let p = &t.palette;
            let btn_r = t.button_radius();
            let box_r = t.style.radius;

            let overlay_fill = self.look.panel_fill();
            let mut root = card()
                .full_size()
                .background(overlay_fill)
                .shadows(Shadows::default())
                .gap(8.0);

            if self.simulate {
                let mode_label = match self.look.mode {
                    Mode::Dark => tr!("Dark"),
                    Mode::Light => tr!("Light"),
                };
                let prev_btn = row()
                    .id(ElementId::new("chat-sim-prev"))
                    .padding_edges(Edges::xy(7.0, 2.0))
                    .rounded(btn_r)
                    .background(t.control_fill())
                    .hover(Visual::background(p.accent.lerp(p.surface, 0.3)))
                    .child(label("<").text_size(11.0).text_color(p.text).nowrap());
                if prev_btn.clicked() {
                    theme_delta = -1;
                }
                let next_btn = row()
                    .id(ElementId::new("chat-sim-next"))
                    .padding_edges(Edges::xy(7.0, 2.0))
                    .rounded(btn_r)
                    .background(t.control_fill())
                    .hover(Visual::background(p.accent.lerp(p.surface, 0.3)))
                    .child(label(">").text_size(11.0).text_color(p.text).nowrap());
                if next_btn.clicked() {
                    theme_delta = 1;
                }
                let mode_btn = row()
                    .id(ElementId::new("chat-sim-mode"))
                    .padding_edges(Edges::xy(8.0, 2.0))
                    .rounded(btn_r)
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
                root = root.child(
                    row()
                        .shrink(0.0)
                        .align(Align::Center)
                        .gap(6.0)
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
                            label(&server_label)
                                .text_size(10.5)
                                .text_color(p.muted)
                                .truncate(),
                        ),
                );
            }

            // Compact spotlight mode before the first prompt.
            if !self.window_expanded {
                let input_row = row()
                    .shrink(0.0)
                    .align(Align::Center)
                    .gap(8.0)
                    .child(
                        div()
                            .grow(1.0)
                            .min_width(0.0)
                            .child(text_field(&mut self.prompt)),
                    )
                    .child({
                        let b = btn(&tr!("Ask"), Variant::Primary, Size::Sm);
                        if b.clicked() {
                            clicked_send = true;
                        }
                        b
                    });

                let mut footer = row()
                    .shrink(0.0)
                    .align(Align::Center)
                    .gap(8.0)
                    .child(kbd("Enter"))
                    .child(
                        label(tr!("Send"))
                            .text_size(11.0)
                            .text_color(p.muted)
                            .nowrap(),
                    )
                    .child(kbd("Esc"))
                    .child(
                        label(tr!("Hide"))
                            .text_size(11.0)
                            .text_color(p.muted)
                            .nowrap(),
                    )
                    .child(spacer());

                if !past_chats.is_empty() {
                    let h = btn(
                        &tr!("History ({count})", count = past_chats.len()),
                        Variant::Ghost,
                        Size::Sm,
                    );
                    if h.clicked() {
                        clicked_history = true;
                    }
                    footer = footer.child(h);
                }

                return root.child(input_row).child(footer);
            }

            // Full chat mode header.
            let mut header = row()
                .shrink(0.0)
                .align(Align::Center)
                .gap(8.0)
                .child(
                    ui_icon_styled(UiIcon::Sparkles, 16.0, tone_text(&t, Tone::Accent)).shrink(0.0),
                )
                .child(
                    label("Tess")
                        .text_size(14.0)
                        .medium()
                        .text_color(p.text)
                        .nowrap(),
                )
                .child(badge(&server_label, Tone::Neutral))
                .child(spacer());

            let hist_label = if self.show_history {
                tr!("Hide History")
            } else {
                tr!("History")
            };
            let hist_btn = btn(&hist_label, Variant::Ghost, Size::Sm);
            if hist_btn.clicked() {
                clicked_history = true;
            }
            header = header.child(hist_btn);

            let new_btn = btn(&tr!("New"), Variant::Outline, Size::Sm);
            if new_btn.clicked() {
                clicked_new = true;
            }
            header = header.child(new_btn);

            if busy {
                let stop_btn = btn(&tr!("Stop"), Variant::Danger, Size::Sm);
                if stop_btn.clicked() {
                    clicked_stop = true;
                }
                header = header.child(stop_btn);
            }

            let hide_btn = btn(&tr!("Hide"), Variant::Ghost, Size::Sm);
            if hide_btn.clicked() {
                clicked_hide = true;
            }
            header = header.child(hide_btn);

            // Body: optional history sidebar + scrollable conversation feed.
            let mut body = row().grow(1.0).min_width(0.0).gap(10.0);

            if self.show_history {
                let mut sidebar = scroll_y(HISTORY_ID)
                    .width(200.0)
                    .shrink(0.0)
                    .gap(4.0)
                    .padding_edges(Edges::xy(2.0, 2.0));
                if past_chats.is_empty() {
                    sidebar = sidebar.child(
                        label(tr!("No past conversations"))
                            .text_size(11.5)
                            .text_color(p.muted),
                    );
                } else {
                    for (idx, chat) in past_chats.iter().enumerate() {
                        let item = row()
                            .id(HISTORY_ID.child(idx as u64 + 10))
                            .shrink(0.0)
                            .padding_edges(Edges::xy(8.0, 6.0))
                            .rounded(box_r)
                            .background(t.control_fill())
                            .hover(Visual::background(p.accent.lerp(p.surface, 0.25)))
                            .child(
                                label(chat.title.clone())
                                    .text_size(12.0)
                                    .text_color(p.text)
                                    .truncate(),
                            );
                        if item.clicked() {
                            load_chat_idx = Some(idx);
                        }
                        sidebar = sidebar.child(item);
                    }
                }
                body = body.child(sidebar);
            }

            let mut feed = scroll_y(FEED_ID)
                .grow(1.0)
                .min_width(0.0)
                .gap(8.0)
                .padding_edges(Edges::xy(4.0, 4.0));

            if entries.is_empty() && streaming_text.is_empty() && !busy {
                feed = feed.child(
                    row()
                        .height(80.0)
                        .shrink(0.0)
                        .align(Align::Center)
                        .justify(Justify::Center)
                        .child(
                            label(tr!(
                                "Ask Tess to install a package, inspect the system, or edit a config."
                            ))
                            .text_size(13.0)
                            .text_color(p.muted),
                        ),
                );
            }

            for entry in &entries {
                let bubble = match entry.role.as_str() {
                    "user" => row().shrink(0.0).justify(Justify::End).child(
                        div()
                            .max_width(560.0)
                            .padding_edges(Edges::xy(12.0, 8.0))
                            .rounded(box_r)
                            .background(p.accent)
                            .child(
                                label(entry.text.clone())
                                    .text_size(13.0)
                                    .text_color(p.on_accent),
                            ),
                    ),
                    "tool" => div()
                        .shrink(0.0)
                        .padding_edges(Edges::xy(10.0, 6.0))
                        .rounded(box_r)
                        .background(t.control_fill())
                        .border(1.0, p.border)
                        .child(
                            label(entry.text.clone())
                                .text_size(11.5)
                                .text_color(p.muted),
                        ),
                    "error" => div()
                        .shrink(0.0)
                        .padding_edges(Edges::xy(10.0, 8.0))
                        .rounded(box_r)
                        .background(tone_surface(&t, Tone::Danger))
                        .border(1.0, tone_border(&t, Tone::Danger))
                        .child(
                            label(entry.text.clone())
                                .text_size(12.5)
                                .text_color(tone_text(&t, Tone::Danger)),
                        ),
                    _ => div()
                        .shrink(0.0)
                        .padding_edges(Edges::xy(12.0, 8.0))
                        .rounded(box_r)
                        .background(t.control_fill())
                        .child(label(entry.text.clone()).text_size(13.0).text_color(p.text)),
                };
                feed = feed.child(bubble);
            }

            if busy {
                if !streaming_reasoning.is_empty() && streaming_text.is_empty() {
                    feed = feed.child(
                        div()
                            .shrink(0.0)
                            .padding_edges(Edges::xy(10.0, 6.0))
                            .rounded(box_r)
                            .background(t.control_fill())
                            .child(
                                label(tr!("Thinking: {text}", text = streaming_reasoning.trim()))
                                    .text_size(11.5)
                                    .text_color(p.muted),
                            ),
                    );
                }
                let live = if streaming_text.is_empty() {
                    tr!("Thinking…")
                } else {
                    streaming_text.clone()
                };
                feed = feed.child(
                    div()
                        .shrink(0.0)
                        .padding_edges(Edges::xy(12.0, 8.0))
                        .rounded(box_r)
                        .background(t.control_fill())
                        .border(1.0, tone_border(&t, Tone::Accent))
                        .child(label(live).text_size(13.0).text_color(p.text)),
                );
            }

            body = body.child(feed);

            root = root.child(header).child(separator()).child(body);

            // Inline action approval card when a tool requests confirmation.
            if let Some((ref preview, needs_sudo)) = approval_info {
                let scope_badge = if needs_sudo {
                    "sudo".to_owned()
                } else {
                    tr!("user")
                };
                let mut approval_card = column()
                    .shrink(0.0)
                    .gap(8.0)
                    .padding_edges(Edges::xy(12.0, 10.0))
                    .rounded(box_r)
                    .background(tone_surface(&t, Tone::Warning))
                    .border(1.0, tone_border(&t, Tone::Warning))
                    .child(
                        row()
                            .align(Align::Center)
                            .gap(6.0)
                            .child(
                                label(if needs_sudo {
                                    tr!("Privileged action requires approval")
                                } else {
                                    tr!("Action requires approval")
                                })
                                .text_size(12.5)
                                .medium()
                                .text_color(tone_text(&t, Tone::Warning)),
                            )
                            .child(spacer())
                            .child(badge(&scope_badge, Tone::Warning)),
                    )
                    .child(label(preview.clone()).text_size(12.0).text_color(p.text));

                if needs_sudo {
                    let toggle_label = if self.show_password {
                        tr!("Hide")
                    } else {
                        tr!("Show")
                    };
                    let toggle_btn = btn(&toggle_label, Variant::Ghost, Size::Sm);
                    if toggle_btn.clicked() {
                        clicked_toggle_pw = true;
                    }
                    self.password.secret = !self.show_password;
                    approval_card = approval_card.child(
                        row()
                            .align(Align::Center)
                            .gap(6.0)
                            .child(
                                div()
                                    .grow(1.0)
                                    .min_width(0.0)
                                    .child(text_field(&mut self.password)),
                            )
                            .child(toggle_btn),
                    );
                }

                let approve_btn = btn(&tr!("Approve"), Variant::Primary, Size::Sm);
                if approve_btn.clicked() {
                    clicked_approve = true;
                }
                let decline_btn = btn(&tr!("Decline"), Variant::Outline, Size::Sm);
                if decline_btn.clicked() {
                    clicked_decline = true;
                }

                approval_card = approval_card.child(
                    row()
                        .align(Align::Center)
                        .gap(8.0)
                        .child(approve_btn)
                        .child(decline_btn)
                        .child(spacer())
                        .child(
                            label(tr!("Enter approve · Esc decline"))
                                .text_size(11.0)
                                .text_color(p.muted)
                                .nowrap(),
                        ),
                );
                root = root.child(approval_card);
            }

            // Bottom composer bar.
            let composer = row()
                .shrink(0.0)
                .align(Align::Center)
                .gap(8.0)
                .child(
                    div()
                        .grow(1.0)
                        .min_width(0.0)
                        .child(text_field(&mut self.prompt)),
                )
                .child({
                    let send_label = if busy { "…".to_owned() } else { tr!("Send") };
                    let b = btn(&send_label, Variant::Primary, Size::Sm);
                    if b.clicked() && !busy {
                        clicked_send = true;
                    }
                    b
                });

            root.child(separator()).child(composer)
        });

        if theme_delta != 0 {
            self.cycle_theme(theme_delta);
        }
        if toggle_mode {
            self.toggle_mode();
        }
        if clicked_toggle_pw {
            self.show_password = !self.show_password;
        }
        if clicked_history {
            self.show_history = !self.show_history;
            if !self.window_expanded {
                self.wants_expand = true;
                if let Ok(mut st) = self.agent.state.lock() {
                    st.expanded = true;
                }
                cx.close();
            }
        }
        if let Some(idx) = load_chat_idx
            && let Some(chat) = past_chats.get(idx).cloned()
        {
            self.agent.load_chat(chat);
            self.show_history = false;
        }
        if clicked_new {
            self.agent.new_chat();
            self.show_history = false;
        }
        if clicked_stop {
            self.agent.cancel_active();
        }
        if clicked_hide {
            cx.close();
        }
        if (clicked_approve || approve_now)
            && let Ok(mut st) = self.agent.state.lock()
            && let Some(pending) = st.pending_approval.take()
        {
            let pw = if pending.needs_sudo {
                let value = self.password.text.clone();
                self.password.set_text("");
                Some(value)
            } else {
                None
            };
            pending.approve(pw);
        }
        if (clicked_decline || decline_now)
            && let Ok(mut st) = self.agent.state.lock()
            && let Some(pending) = st.pending_approval.take()
        {
            self.password.set_text("");
            pending.decline();
        }
        if submit || clicked_send {
            self.submit_prompt(cx);
        }

        ui
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::WorkerConfig;
    use g1::llm::{FakeReply, FakeServer};
    use g1::ui::{InputEvent, Size, Theme, Ui};
    use std::time::{Duration, Instant};

    fn key_down(key: Key) -> InputEvent {
        InputEvent::KeyDown { key, repeat: false }
    }

    #[test]
    fn spotlight_prompt_expands_to_chat_and_streams_answer() {
        let server = FakeServer::start(vec![FakeReply::text("Hello from Tess!")]).expect("server");
        let addr = server
            .options()
            .base_url
            .trim_start_matches("http://")
            .trim_end_matches("/v1")
            .parse()
            .expect("addr");
        let agent = Arc::new(AgentHandle::start(
            WorkerConfig {
                server: addr,
                model: Some("test".into()),
                base_dir: std::env::temp_dir(),
                simulate_actions: true,
            },
            None,
        ));
        let toggle = Arc::new(AtomicBool::new(false));
        let mut view = ChatView::new(
            Default::default(),
            Arc::clone(&agent),
            false,
            Arc::clone(&toggle),
            true,
        );
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(680.0, 128.0);

        ui.frame(&mut view, size, 1.0, 0.0);
        view.prompt.set_text("hello");
        ui.push_event(key_down(Key::Enter));
        ui.frame(&mut view, size, 1.0, 0.016);
        assert!(view.wants_expand());
        assert!(ui.close_requested());

        // Reopen in expanded chat mode, approve the simulated action, and verify streamed reply.
        let mut chat_view =
            ChatView::new(Default::default(), Arc::clone(&agent), true, toggle, true);
        let chat_size = Size::new(820.0, 620.0);
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut approved = false;
        while Instant::now() < deadline {
            ui.frame(&mut chat_view, chat_size, 1.0, 0.016);
            if !approved && agent.state.lock().expect("st").pending_approval.is_some() {
                ui.push_event(key_down(Key::Enter));
                ui.frame(&mut chat_view, chat_size, 1.0, 0.016);
                approved = true;
            }
            let st = agent.state.lock().expect("st");
            if !st.busy
                && st
                    .active_chat
                    .as_ref()
                    .is_some_and(|c| c.entries.iter().any(|e| e.text == "Hello from Tess!"))
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("timed out waiting for streamed answer");
    }
}
