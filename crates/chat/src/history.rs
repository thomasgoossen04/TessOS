//! Persistent conversation history stored under `~/.local/state/tessos/chat/history.json`.

use g1::llm::nanoserde::{self, DeJson, SerJson};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// One visible entry in a chat conversation.
#[derive(Debug, Clone, PartialEq, Eq, SerJson, DeJson)]
pub struct ChatEntry {
    /// `"user"`, `"assistant"`, `"tool"`, or `"error"`.
    pub role: String,
    pub text: String,
}

/// One saved conversation shown in the history list.
#[derive(Debug, Clone, PartialEq, Eq, SerJson, DeJson)]
pub struct SavedChat {
    pub id: String,
    pub title: String,
    pub entries: Vec<ChatEntry>,
}

impl SavedChat {
    pub fn new(first_prompt: &str) -> SavedChat {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let title = summarize_title(first_prompt);
        SavedChat {
            id: format!("chat-{now}"),
            title,
            entries: Vec::new(),
        }
    }

    /// Converts visible user/assistant entries into `(is_user, text)` pairs for `Conversation`.
    pub fn as_model_history(&self) -> Vec<(bool, String)> {
        self.entries
            .iter()
            .filter_map(|e| match e.role.as_str() {
                "user" => Some((true, e.text.clone())),
                "assistant" => Some((false, e.text.clone())),
                _ => None,
            })
            .collect()
    }
}

#[derive(Default, SerJson, DeJson)]
struct HistoryFile {
    chats: Vec<SavedChat>,
}

/// Default path for the owner's saved Tess conversations.
pub fn default_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(Path::new(&home).join(".local/state/tessos/chat/history.json"))
}

pub fn load(path: &Path) -> Vec<SavedChat> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    HistoryFile::deserialize_json(&text)
        .map(|f| f.chats)
        .unwrap_or_default()
}

pub fn save(path: &Path, chats: &[SavedChat]) {
    let payload = HistoryFile {
        chats: chats.iter().take(40).cloned().collect(),
    };
    let json = payload.serialize_json();
    let _ = g1::fs::write_atomic(path, json.as_bytes());
}

/// Upserts `chat` at the top of `chats` (most recent first).
pub fn upsert(chats: &mut Vec<SavedChat>, chat: SavedChat) {
    chats.retain(|c| c.id != chat.id);
    chats.insert(0, chat);
    chats.truncate(40);
}

fn summarize_title(prompt: &str) -> String {
    let trimmed = prompt.trim().lines().next().unwrap_or("New conversation");
    let mut out: String = trimmed.chars().take(48).collect();
    if trimmed.chars().count() > 48 {
        out.push('…');
    }
    if out.is_empty() {
        "New conversation".into()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_conversations() {
        let dir = std::env::temp_dir().join(format!("tess-chat-hist-{}", std::process::id()));
        let path = dir.join("history.json");
        let mut chat = SavedChat::new("install htop and check disk usage");
        chat.entries.push(ChatEntry {
            role: "user".into(),
            text: "install htop".into(),
        });
        chat.entries.push(ChatEntry {
            role: "assistant".into(),
            text: "Installed htop.".into(),
        });
        let mut list = Vec::new();
        upsert(&mut list, chat.clone());
        save(&path, &list);

        let loaded = load(&path);
        assert_eq!(loaded, vec![chat]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
