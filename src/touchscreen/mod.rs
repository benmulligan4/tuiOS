//! The Touchscreen page: everything in tuiOS on cards big enough for a finger.
//!
//! Tabs switch between Apps, Running and System. [`library`] works out which tiles there
//! are and in what order, [`state`] holds what is being looked at, and [`page`] draws it
//! with the pieces in `ui`. Taps are acted on by `tuios::touch_input`, as they are for every other page.

pub mod library;
pub mod page;
mod running;
pub mod state;
mod system;
mod ui;
