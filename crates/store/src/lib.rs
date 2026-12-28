//! Shared TessOS app store catalog, package queries, update engine and update UI.
//!
//! Used by both `tess-store` (the App Store app) and `tess-settings` (its Updates, Snapshots and
//! Plugins pages).

pub mod catalog;
pub mod pacman;
pub mod plugins;
pub mod plugins_ui;
pub mod progress;
pub mod snapshots;
pub mod snapshots_ui;
pub mod updates_ui;
pub mod yay;
