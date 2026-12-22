//! The Touchscreen page: everything in tuiOS on tiles big enough for a finger.
//!
//! A rail switches between Apps, Running and System. [`library`] works out which tiles
//! there are and in what order, [`state`] holds what is being looked at, and [`page`]
//! draws it. Taps are acted on by `tuios::touch_input`, as they are for every other page.

pub mod icons;
pub mod library;
pub mod page;
mod running;
pub mod state;
mod system;
