//! Shared TessOS app store catalog, package queries, update engine and update UI.
//!
//! Used by both `tess-store` (the App Store app) and `tess-settings` (the Updates settings page).

pub mod catalog;
pub mod pacman;
pub mod snapshots;
pub mod snapshots_ui;
pub mod updates_ui;
