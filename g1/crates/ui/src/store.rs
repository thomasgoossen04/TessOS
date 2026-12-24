//! Persistent and per-session key-value storage for `g1-ui` apps, backed by `g1-store`.
//!
//! Two scopes mirror browser Web Storage:
//! - [`Scope::Local`] persists to `ui-local.g1s` in the user's platform data directory (falling
//!   back to in-memory with [`Store::is_persistent`] equal to `false` if the file cannot be opened).
//! - [`Scope::Session`] lives in memory until the process exits.
//!
//! Storage failures (invalid key, unwritable file) return `false` or `None` instead of crashing the
//! UI.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use g1_core::Mutex;
use g1_store::{Durability, StoreOptions};

use crate::sys;

/// Maximum key length accepted, in bytes.
pub const MAX_KEY_LEN: usize = 512;

/// Where a [`Store`] keeps its entries and how long they live.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Persists across restarts in the user's data directory.
    Local,
    /// Lives in memory until the process exits.
    Session,
}

static APP_ID: OnceLock<Mutex<String>> = OnceLock::new();
static DATA_DIR: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
static EPHEMERAL: AtomicBool = AtomicBool::new(false);
static LOCAL: OnceLock<Store> = OnceLock::new();
static SESSION: OnceLock<Store> = OnceLock::new();

fn app_id_cell() -> &'static Mutex<String> {
    APP_ID.get_or_init(|| Mutex::new("app".to_owned()))
}

fn data_dir_cell() -> &'static Mutex<Option<PathBuf>> {
    DATA_DIR.get_or_init(|| Mutex::new(None))
}

/// Replaces characters outside ASCII alphanumerics, `-`, and `_` with `_`.
pub fn sanitize_id(id: &str) -> String {
    if id.is_empty() {
        return "app".to_owned();
    }
    id.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
                b as char
            } else {
                '_'
            }
        })
        .collect()
}

/// Sets the identifier that namespaces this app's local store directory.
///
/// Called automatically by [`crate::run`] using [`crate::AppOptions::storage_id`] (or the window
/// title). Stores that are already open retain the identifier they were opened with.
pub fn set_app_id(id: &str) {
    *app_id_cell().lock() = sanitize_id(id);
}

/// Overrides the directory where [`local`] creates `ui-local.g1s`.
pub fn set_data_dir(dir: impl Into<PathBuf>) {
    *data_dir_cell().lock() = Some(dir.into());
}

/// Forces [`local`] to open in memory when set before first access (useful for tests).
pub fn set_ephemeral(on: bool) {
    EPHEMERAL.store(on, Ordering::Relaxed);
}

/// Platform data directory for `app_id`.
pub fn data_dir(app_id: &str) -> PathBuf {
    sys::user_data_dir().join(sanitize_id(app_id))
}

/// The app-wide persistent [`Scope::Local`] store, opened on first use.
pub fn local() -> &'static Store {
    LOCAL.get_or_init(|| open_scope(Scope::Local))
}

/// The app-wide in-memory [`Scope::Session`] store, opened on first use.
pub fn session() -> &'static Store {
    SESSION.get_or_init(|| open_scope(Scope::Session))
}

fn open_scope(scope: Scope) -> Store {
    if scope == Scope::Local && !EPHEMERAL.load(Ordering::Relaxed) {
        let dir = data_dir_cell()
            .lock()
            .clone()
            .unwrap_or_else(|| data_dir(&app_id_cell().lock()));
        if std::fs::create_dir_all(&dir).is_ok() {
            return Store::open_file(dir.join("ui-local.g1s"));
        }
    }
    let mut store = Store::open_memory();
    store.scope = scope;
    store
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= MAX_KEY_LEN
}

/// Key-value store mapping UTF-8 keys to UTF-8 values.
pub struct Store {
    scope: Scope,
    persistent: bool,
    inner: g1_store::Store,
}

impl Store {
    /// Opens or creates a file-backed store at `path`. Falls back to in-memory if opening fails.
    pub fn open_file(path: impl AsRef<Path>) -> Store {
        open_file_inner(path.as_ref())
    }

    /// Opens an empty in-memory store.
    pub fn open_memory() -> Store {
        let inner = g1_store::Store::in_memory(StoreOptions::default())
            .expect("in-memory g1-store cannot fail");
        Store {
            scope: Scope::Session,
            persistent: false,
            inner,
        }
    }

    pub fn scope(&self) -> Scope {
        self.scope
    }

    /// `true` when backed by a file on disk; `false` for session stores or memory fallback.
    pub fn is_persistent(&self) -> bool {
        self.persistent
    }

    pub fn get(&self, key: &str) -> Option<String> {
        if !valid_key(key) {
            return None;
        }
        let kv = self.inner.kv().ok()?;
        let bytes = kv.get(key.as_bytes()).ok()??;
        String::from_utf8(bytes).ok()
    }

    pub fn get_or(&self, key: &str, fallback: &str) -> String {
        self.get(key).unwrap_or_else(|| fallback.to_owned())
    }

    pub fn get_i64(&self, key: &str, fallback: i64) -> i64 {
        self.get(key)
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(fallback)
    }

    pub fn get_f64(&self, key: &str, fallback: f64) -> f64 {
        self.get(key)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .unwrap_or(fallback)
    }

    pub fn get_bool(&self, key: &str, fallback: bool) -> bool {
        match self.get(key).as_deref().map(str::trim) {
            Some("true" | "1") => true,
            Some("false" | "0") => false,
            _ => fallback,
        }
    }

    pub fn has(&self, key: &str) -> bool {
        if !valid_key(key) {
            return false;
        }
        self.inner
            .kv()
            .ok()
            .and_then(|kv| kv.get(key.as_bytes()).ok())
            .is_some_and(|v| v.is_some())
    }

    pub fn set(&self, key: &str, value: &str) -> bool {
        if !valid_key(key) {
            return false;
        }
        self.inner
            .kv()
            .and_then(|kv| kv.set(key.as_bytes(), value.as_bytes()))
            .is_ok()
    }

    pub fn set_i64(&self, key: &str, value: i64) -> bool {
        self.set(key, &value.to_string())
    }

    pub fn set_f64(&self, key: &str, value: f64) -> bool {
        self.set(key, &value.to_string())
    }

    pub fn set_bool(&self, key: &str, value: bool) -> bool {
        self.set(key, if value { "true" } else { "false" })
    }

    pub fn remove(&self, key: &str) -> bool {
        if !valid_key(key) {
            return false;
        }
        self.inner
            .kv()
            .and_then(|kv| kv.remove(key.as_bytes()))
            .unwrap_or(false)
    }

    pub fn clear(&self) {
        let Ok(kv) = self.inner.kv() else { return };
        let Ok(pairs) = kv.scan_prefix(b"") else {
            return;
        };
        let _ = self.inner.write(|tx| {
            let mut tkv = tx.kv()?;
            for pair in &pairs {
                tkv.remove(&pair.0)?;
            }
            Ok(())
        });
    }

    pub fn keys(&self) -> Vec<String> {
        let Ok(kv) = self.inner.kv() else {
            return Vec::new();
        };
        let Ok(pairs) = kv.scan_prefix(b"") else {
            return Vec::new();
        };
        pairs
            .into_iter()
            .filter_map(|p| String::from_utf8(p.0).ok())
            .collect()
    }

    pub fn key_at(&self, index: usize) -> Option<String> {
        self.keys().into_iter().nth(index)
    }

    pub fn len(&self) -> usize {
        self.inner
            .kv()
            .and_then(|kv| kv.scan_prefix(b""))
            .map_or(0, |p| p.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn open_file_inner(path: &Path) -> Store {
    let opts = StoreOptions {
        durability: Durability::Relaxed,
        cache_bytes: 2 << 20,
        ..StoreOptions::default()
    };
    if let Ok(inner) = g1_store::Store::open(path, opts) {
        return Store {
            scope: Scope::Local,
            persistent: true,
            inner,
        };
    }
    let mut mem = Store::open_memory();
    mem.scope = Scope::Local;
    mem
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trips_typed_values() {
        let s = Store::open_memory();
        assert!(!s.is_persistent());
        assert!(s.set("name", "g1"));
        assert!(s.set_i64("count", -42));
        assert!(s.set_f64("ratio", 0.75));
        assert!(s.set_bool("dark", true));
        assert_eq!(s.get("name").as_deref(), Some("g1"));
        assert_eq!(s.get_i64("count", 0), -42);
        assert_eq!(s.get_f64("ratio", 0.0), 0.75);
        assert!(s.get_bool("dark", false));
        assert_eq!(s.len(), 4);
        assert!(s.remove("name"));
        assert!(!s.has("name"));
        s.clear();
        assert!(s.is_empty());
    }

    #[test]
    fn rejects_empty_and_oversized_keys() {
        let s = Store::open_memory();
        assert!(!s.set("", "v"));
        let long = "a".repeat(MAX_KEY_LEN + 1);
        assert!(!s.set(&long, "v"));
        assert!(s.is_empty());
    }

    #[test]
    fn sanitize_id_keeps_safe_ascii() {
        assert_eq!(sanitize_id("g1 uic — Docs!"), "g1_uic_____Docs_");
        assert_eq!(sanitize_id(""), "app");
    }

    #[test]
    fn file_store_persists_across_reopen() {
        let dir = std::env::temp_dir().join(format!("g1-ui-store-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("ui-local.g1s");
        {
            let s = Store::open_file(&path);
            assert!(s.is_persistent());
            assert!(s.set("theme", "Dusk"));
        }
        {
            let s = Store::open_file(&path);
            assert_eq!(s.get("theme").as_deref(), Some("Dusk"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
