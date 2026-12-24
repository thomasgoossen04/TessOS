//! goosestack-1: dependency-light building blocks for Rust.
//!
//! Everything from `g1-core` is available at the root (`g1::...`). Every other building block is an
//! optional feature of the same name, exposed as a module: enable `gpu` and use `g1::gpu`.

pub use g1_core::*;

#[cfg(feature = "app")]
pub use g1_app as app;

#[cfg(feature = "boot")]
pub use g1_boot as boot;

#[cfg(feature = "cli")]
pub use g1_cli as cli;

#[cfg(feature = "dbus")]
pub use g1_dbus as dbus;

#[cfg(feature = "doc")]
pub use g1_doc as doc;

#[cfg(feature = "fs")]
pub use g1_fs as fs;

#[cfg(feature = "gpu")]
pub use g1_gpu as gpu;

#[cfg(feature = "http")]
pub use g1_http as http;

#[cfg(feature = "ipc")]
pub use g1_ipc as ipc;

#[cfg(feature = "llm")]
pub use g1_llm as llm;

#[cfg(feature = "proc")]
pub use g1_proc as proc;

#[cfg(feature = "store")]
pub use g1_store as store;

#[cfg(feature = "terminal")]
pub use g1_terminal as terminal;

#[cfg(feature = "tui")]
pub use g1_tui as tui;

#[cfg(feature = "ui")]
pub use g1_ui as ui;

#[cfg(feature = "uic")]
pub use g1_uic as uic;
