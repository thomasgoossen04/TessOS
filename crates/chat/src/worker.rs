//! Background agent worker shared across window close/reopen cycles.
//!
//! Runs `tess_agent::session::Conversation` off the UI thread, streams text/reasoning chunks into
//! shared state, pauses for owner approval (with optional masked sudo password), and wakes the
//! active view via `Cx::waker()`.

use g1::llm::{Cancel, JsonValue};
use g1::ui::Waker;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tess_agent::action::Action;
use tess_agent::session::{Conversation, StreamEvent};
use tess_agent::{Error, Strata};
use tess_chat::history::{self, ChatEntry, SavedChat};

/// An action awaiting owner approval in the UI.
pub(crate) struct PendingApproval {
    pub(crate) preview: String,
    pub(crate) needs_sudo: bool,
    reply_tx: Sender<Result<Option<String>, Error>>,
}

impl PendingApproval {
    pub(crate) fn approve(self, password: Option<String>) {
        let _ = self.reply_tx.send(Ok(password));
    }

    pub(crate) fn decline(self) {
        let _ = self.reply_tx.send(Err(Error::Declined));
    }
}

/// Shared state read by `ChatView` and updated by the background worker.
pub(crate) struct SessionState {
    pub(crate) server_label: String,
    pub(crate) expanded: bool,
    pub(crate) busy: bool,
    pub(crate) active_chat: Option<SavedChat>,
    pub(crate) streaming_text: String,
    pub(crate) streaming_reasoning: String,
    pub(crate) pending_approval: Option<PendingApproval>,
    pub(crate) past_chats: Vec<SavedChat>,
    pub(crate) cancel: Option<Cancel>,
    pub(crate) history_path: Option<PathBuf>,
}

impl SessionState {
    pub(crate) fn new(server_label: String, history_path: Option<PathBuf>) -> SessionState {
        let past_chats = history_path
            .as_deref()
            .map(history::load)
            .unwrap_or_default();
        SessionState {
            server_label,
            expanded: false,
            busy: false,
            active_chat: None,
            streaming_text: String::new(),
            streaming_reasoning: String::new(),
            pending_approval: None,
            past_chats,
            cancel: None,
            history_path,
        }
    }

    fn save_active(&mut self) {
        if let Some(chat) = self.active_chat.clone() {
            history::upsert(&mut self.past_chats, chat);
            if let Some(path) = &self.history_path {
                history::save(path, &self.past_chats);
            }
        }
    }
}

pub(crate) enum WorkerCmd {
    Prompt(String),
    Reset,
    Load(SavedChat),
}

/// Configuration for connecting to Strata and running actions.
#[derive(Clone)]
pub(crate) struct WorkerConfig {
    pub(crate) server: SocketAddr,
    pub(crate) model: Option<String>,
    pub(crate) base_dir: PathBuf,
    pub(crate) simulate_actions: bool,
}

/// Handle to the persistent agent worker and shared UI state.
pub(crate) struct AgentHandle {
    pub(crate) state: Arc<Mutex<SessionState>>,
    pub(crate) waker: Arc<Mutex<Option<Waker>>>,
    cmd_tx: Sender<WorkerCmd>,
}

impl AgentHandle {
    pub(crate) fn start(config: WorkerConfig, history_path: Option<PathBuf>) -> AgentHandle {
        let server_label = match &config.model {
            Some(m) => format!("{m} @ {}", config.server),
            None => format!("auto @ {}", config.server),
        };
        let state = Arc::new(Mutex::new(SessionState::new(server_label, history_path)));
        let waker: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
        let (cmd_tx, cmd_rx) = mpsc::channel();

        let worker_state = Arc::clone(&state);
        let worker_waker = Arc::clone(&waker);
        std::thread::spawn(move || run_worker(config, worker_state, worker_waker, cmd_rx));

        AgentHandle {
            state,
            waker,
            cmd_tx,
        }
    }

    pub(crate) fn set_waker(&self, waker: Waker) {
        if let Ok(mut guard) = self.waker.lock() {
            *guard = Some(waker);
        }
    }

    pub(crate) fn wake(&self) {
        if let Ok(guard) = self.waker.lock()
            && let Some(w) = guard.as_ref()
        {
            w.wake();
        }
    }

    pub(crate) fn send_prompt(&self, prompt: String) {
        let _ = self.cmd_tx.send(WorkerCmd::Prompt(prompt));
    }

    pub(crate) fn new_chat(&self) {
        if let Ok(mut st) = self.state.lock() {
            if let Some(cancel) = st.cancel.take() {
                cancel.cancel();
            }
            if let Some(pending) = st.pending_approval.take() {
                pending.decline();
            }
            st.active_chat = None;
            st.streaming_text.clear();
            st.streaming_reasoning.clear();
            st.busy = false;
        }
        let _ = self.cmd_tx.send(WorkerCmd::Reset);
        self.wake();
    }

    pub(crate) fn load_chat(&self, chat: SavedChat) {
        if let Ok(mut st) = self.state.lock() {
            if let Some(cancel) = st.cancel.take() {
                cancel.cancel();
            }
            if let Some(pending) = st.pending_approval.take() {
                pending.decline();
            }
            st.expanded = true;
            st.active_chat = Some(chat.clone());
            st.streaming_text.clear();
            st.streaming_reasoning.clear();
            st.busy = false;
        }
        let _ = self.cmd_tx.send(WorkerCmd::Load(chat));
        self.wake();
    }

    pub(crate) fn cancel_active(&self) {
        if let Ok(mut st) = self.state.lock() {
            if let Some(cancel) = st.cancel.take() {
                cancel.cancel();
            }
            if let Some(pending) = st.pending_approval.take() {
                pending.decline();
            }
        }
        self.wake();
    }
}

fn wake_ui(waker: &Arc<Mutex<Option<Waker>>>) {
    if let Ok(guard) = waker.lock()
        && let Some(w) = guard.as_ref()
    {
        w.wake();
    }
}

/// Queries `GET http://<server>/v1/models` to auto-select the loaded model when none was given.
fn discover_model(server: SocketAddr) -> Result<String, String> {
    let url = format!("http://{server}/v1/models");
    let client = g1::http::Client::new(g1::http::ClientOptions {
        connect_timeout: Some(Duration::from_secs(5)),
        read_timeout: Some(Duration::from_secs(5)),
        ..Default::default()
    });
    let resp = client
        .get(&url)
        .map_err(|e| format!("Could not reach Strata at {server}: {e}"))?;
    let body = String::from_utf8_lossy(&resp.body);
    let json = JsonValue::parse(&body).map_err(|_| "Invalid /v1/models response".to_string())?;
    if let Some(JsonValue::Array(data)) = json.get("data") {
        for item in data {
            if let Some(id) = item.get("id").and_then(JsonValue::as_str)
                && !id.trim().is_empty()
            {
                return Ok(id.to_owned());
            }
        }
    }
    Err(format!(
        "Strata at {server} reported no loaded models; pass --model <name>"
    ))
}

fn run_worker(
    config: WorkerConfig,
    state: Arc<Mutex<SessionState>>,
    waker: Arc<Mutex<Option<Waker>>>,
    cmd_rx: Receiver<WorkerCmd>,
) {
    let mut conv = Conversation::new();
    let mut resolved_model = config.model.clone();

    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            WorkerCmd::Reset => {
                conv = Conversation::new();
                continue;
            }
            WorkerCmd::Load(chat) => {
                let hist = chat.as_model_history();
                conv = Conversation::from_history(&hist);
                continue;
            }
            WorkerCmd::Prompt(prompt) => {
                let cancel = Cancel::default();
                {
                    let mut st = state.lock().expect("state");
                    st.expanded = true;
                    st.busy = true;
                    st.cancel = Some(cancel.clone());
                    st.streaming_text.clear();
                    st.streaming_reasoning.clear();
                    let chat = st
                        .active_chat
                        .get_or_insert_with(|| SavedChat::new(&prompt));
                    chat.entries.push(ChatEntry {
                        role: "user".into(),
                        text: prompt.clone(),
                    });
                    st.save_active();
                }
                wake_ui(&waker);

                let model_name = match &resolved_model {
                    Some(m) => Ok(m.clone()),
                    None => discover_model(config.server).inspect(|found| {
                        resolved_model = Some(found.clone());
                        if let Ok(mut st) = state.lock() {
                            st.server_label = format!("{found} @ {}", config.server);
                        }
                        wake_ui(&waker);
                    }),
                };

                let result = match model_name {
                    Err(msg) => Err(msg),
                    Ok(model) => {
                        let strata = Strata {
                            server: config.server,
                            model,
                        };
                        let client = strata.client(Duration::from_secs(300));
                        let tool_client = client.clone();
                        let tool_cancel = cancel.clone();
                        let state_ev = Arc::clone(&state);
                        let waker_ev = Arc::clone(&waker);
                        let state_act = Arc::clone(&state);
                        let waker_act = Arc::clone(&waker);
                        let base_dir = config.base_dir.clone();
                        let simulate_actions = config.simulate_actions;

                        conv.send(
                            &client,
                            prompt,
                            Some(cancel),
                            move |event| {
                                let mut st = state_ev.lock().expect("state");
                                match event {
                                    StreamEvent::Text(chunk) => {
                                        st.streaming_text.push_str(&chunk);
                                    }
                                    StreamEvent::Reasoning(chunk) => {
                                        st.streaming_reasoning.push_str(&chunk);
                                    }
                                    StreamEvent::ToolStart { name, preview } => {
                                        if let Some(chat) = &mut st.active_chat {
                                            chat.entries.push(ChatEntry {
                                                role: "tool".into(),
                                                text: format!("[{name}] {preview}"),
                                            });
                                        }
                                    }
                                    StreamEvent::ToolDone { name, output } => {
                                        if let Some(chat) = &mut st.active_chat {
                                            let summary = output
                                                .lines()
                                                .take(3)
                                                .collect::<Vec<_>>()
                                                .join(" ");
                                            chat.entries.push(ChatEntry {
                                                role: "tool".into(),
                                                text: format!("[{name} done] {summary}"),
                                            });
                                        }
                                    }
                                }
                                drop(st);
                                wake_ui(&waker_ev);
                            },
                            move |action| {
                                // Documentation needs no approval.
                                if matches!(action, Action::Guide(_)) {
                                    return action.perform_with_password(
                                        &base_dir,
                                        false,
                                        |_, _| Err(Error::Declined),
                                    );
                                }
                                let preview = action.preview();
                                let needs_sudo = action.needs_sudo();
                                // In --simulate mode we still show the approval card so the UI can
                                // be exercised safely on the host, then return a simulated result.
                                if simulate_actions {
                                    let (reply_tx, reply_rx) = mpsc::channel();
                                    {
                                        let mut st = state_act.lock().expect("state");
                                        st.pending_approval = Some(PendingApproval {
                                            preview: format!("[Simulated] {preview}"),
                                            needs_sudo,
                                            reply_tx,
                                        });
                                    }
                                    wake_ui(&waker_act);
                                    let decision =
                                        reply_rx.recv().map_err(|_| Error::Declined)??;
                                    let _ = decision;
                                    return Ok(format!(
                                        "Simulated only. No changes made ({preview})."
                                    ));
                                }
                                action.perform_with_password_and_client(
                                    Some(&tool_client),
                                    Some(&tool_cancel),
                                    &base_dir,
                                    false,
                                    |shown, requires_sudo| {
                                        let (reply_tx, reply_rx) = mpsc::channel();
                                        {
                                            let mut st = state_act.lock().expect("state");
                                            st.pending_approval = Some(PendingApproval {
                                                preview: shown.to_owned(),
                                                needs_sudo: requires_sudo,
                                                reply_tx,
                                            });
                                        }
                                        wake_ui(&waker_act);
                                        reply_rx.recv().map_err(|_| Error::Declined)?
                                    },
                                )
                            },
                        )
                        .map_err(|e| e.to_string())
                    }
                };

                {
                    let mut st = state.lock().expect("state");
                    st.busy = false;
                    st.cancel = None;
                    st.pending_approval = None;
                    let streamed = std::mem::take(&mut st.streaming_text);
                    st.streaming_reasoning.clear();
                    match result {
                        Ok(answer) => {
                            let final_text = if answer.trim().is_empty() {
                                streamed
                            } else {
                                answer
                            };
                            if let Some(chat) = &mut st.active_chat {
                                chat.entries.push(ChatEntry {
                                    role: "assistant".into(),
                                    text: final_text,
                                });
                            }
                        }
                        Err(err) => {
                            if !streamed.trim().is_empty()
                                && let Some(chat) = &mut st.active_chat
                            {
                                chat.entries.push(ChatEntry {
                                    role: "assistant".into(),
                                    text: streamed,
                                });
                            }
                            if let Some(chat) = &mut st.active_chat {
                                chat.entries.push(ChatEntry {
                                    role: "error".into(),
                                    text: err,
                                });
                            }
                        }
                    }
                    st.save_active();
                }
                wake_ui(&waker);
            }
        }
    }
}
