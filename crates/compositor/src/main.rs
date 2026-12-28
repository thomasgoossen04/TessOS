//! `tess-compositor` runs the TessOS desktop from Hyprland's Lua config. This program has the parts
//! that need no screen: the model of the desktop, its layouts, animations and the config. The
//! modules that draw and speak Wayland lie beside them and are no part of it; `next-steps.md` lists
//! them.
#![allow(dead_code)]

mod anim;
mod config;
mod desk;
mod lua;
mod options;
mod pattern;
mod tiling;
mod value;

fn main() {}
