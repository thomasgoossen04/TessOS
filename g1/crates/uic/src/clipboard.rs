//! Process-local clipboard buffer shared by `text_area` and `code_block`.

use std::sync::OnceLock;

use g1_core::Mutex;

fn buffer() -> &'static Mutex<String> {
    static BUF: OnceLock<Mutex<String>> = OnceLock::new();
    BUF.get_or_init(|| Mutex::new(String::new()))
}

pub(crate) fn set(text: &str) {
    let mut guard = buffer().lock();
    guard.clear();
    guard.push_str(text);
}

pub(crate) fn get() -> String {
    buffer().lock().clone()
}
