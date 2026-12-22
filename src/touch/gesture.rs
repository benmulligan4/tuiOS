//! Turns raw mouse reports into taps and swipes.
//!
//! Terminals describe a finger as the left mouse button. On a desktop a swipe arrives as
//! press, drag, release; Termux sends a tap as an instant press and release, and a swipe
//! as wheel steps.

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

/// Rows a finger must travel before a tap becomes a swipe.
const SWIPE_ROWS: u16 = 2;
/// Columns it may wander sideways and still be a tap (cells are about twice as tall as wide).
const TAP_COLS: u16 = 4;
/// Columns it must travel for a sideways swipe.
const SIDEWAYS_COLS: u16 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    Tap { x: u16, y: u16 },
    /// `rows` > 0 moves further down the content. `wheel` steps came from a wheel (or
    /// Termux), not from a finger being followed.
    Scroll { x: u16, y: u16, rows: i32, wheel: bool },
    /// A sideways swipe, once the finger is lifted. `cols` > 0 moves further along the
    /// content. Termux does not report these.
    Sideways { x: u16, y: u16, cols: i32 },
}

#[derive(Debug, Clone, Copy)]
struct Press {
    x: u16,
    y: u16,
    last_y: u16,
    swiping: bool,
    /// Wandered too far sideways to be a tap.
    strayed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Recogniser {
    press: Option<Press>,
}

impl Recogniser {
    pub fn feed(&mut self, ev: &MouseEvent) -> Option<Gesture> {
        let (x, y) = (ev.column, ev.row);
        match ev.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.press = Some(Press { x, y, last_y: y, swiping: false, strayed: false });
                None
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                let p = self.press.as_mut()?;
                p.strayed |= p.x.abs_diff(x) > TAP_COLS;
                p.swiping |= p.y.abs_diff(y) >= SWIPE_ROWS;
                let rows = p.last_y as i32 - y as i32;
                if !p.swiping || rows == 0 {
                    return None;
                }
                p.last_y = y;
                Some(Gesture::Scroll { x: p.x, y: p.y, rows, wheel: false })
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let p = self.press.take()?;
                // Some terminals leave out the drag, so check where the finger ended up too
                let moved = p.swiping
                    || p.strayed
                    || p.y.abs_diff(y) >= SWIPE_ROWS
                    || p.x.abs_diff(x) > TAP_COLS;
                if !moved {
                    return Some(Gesture::Tap { x: p.x, y: p.y });
                }
                let across = p.x.abs_diff(x) >= SIDEWAYS_COLS && !p.swiping && p.y.abs_diff(y) * 2 < p.x.abs_diff(x);
                across.then_some(Gesture::Sideways { x: p.x, y: p.y, cols: p.x as i32 - x as i32 })
            }
            MouseEventKind::ScrollUp => Some(Gesture::Scroll { x, y, rows: -1, wheel: true }),
            MouseEventKind::ScrollDown => Some(Gesture::Scroll { x, y, rows: 1, wheel: true }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    const DOWN: MouseEventKind = MouseEventKind::Down(MouseButton::Left);
    const DRAG: MouseEventKind = MouseEventKind::Drag(MouseButton::Left);
    const UP: MouseEventKind = MouseEventKind::Up(MouseButton::Left);

    fn run(events: &[(MouseEventKind, u16, u16)]) -> Vec<Gesture> {
        let mut r = Recogniser::default();
        events
            .iter()
            .filter_map(|&(kind, column, row)| r.feed(&MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }))
            .collect()
    }

    #[test]
    fn a_shaky_tap_is_still_a_tap_where_it_started() {
        assert_eq!(run(&[(DOWN, 10, 5), (UP, 10, 5)]), [Gesture::Tap { x: 10, y: 5 }]);
        assert_eq!(run(&[(DOWN, 10, 5), (DRAG, 12, 6), (UP, 12, 6)]), [Gesture::Tap { x: 10, y: 5 }]);
    }

    #[test]
    fn a_swipe_follows_the_finger_and_never_taps() {
        // Finger moves up the screen: the content moves on by the same number of rows
        assert_eq!(
            run(&[(DOWN, 10, 20), (DRAG, 10, 19), (DRAG, 10, 17), (DRAG, 10, 14), (DRAG, 10, 15), (UP, 10, 20)]),
            [3, 3, -1].map(|rows| Gesture::Scroll { x: 10, y: 20, rows, wheel: false })
        );
    }

    #[test]
    fn a_sideways_swipe_is_reported_once_and_never_taps() {
        let left = Gesture::Sideways { x: 30, y: 5, cols: 20 };
        assert_eq!(run(&[(DOWN, 30, 5), (DRAG, 20, 5), (DRAG, 10, 6), (UP, 10, 6)]), [left]);
        assert_eq!(run(&[(DOWN, 30, 5), (UP, 10, 5)]), [left], "a terminal that leaves out drags");
    }

    #[test]
    fn small_sideways_movement_and_stray_releases_do_nothing() {
        assert_eq!(run(&[(DOWN, 10, 5), (DRAG, 20, 5), (DRAG, 10, 5), (UP, 10, 5)]), []);
        assert_eq!(run(&[(DOWN, 10, 5), (UP, 16, 5)]), []);
        assert_eq!(run(&[(DRAG, 10, 5), (UP, 10, 5)]), []);
    }

    #[test]
    fn wheel_steps_scroll() {
        assert_eq!(
            run(&[(MouseEventKind::ScrollDown, 3, 4), (MouseEventKind::ScrollUp, 3, 4)]),
            [1, -1].map(|rows| Gesture::Scroll { x: 3, y: 4, rows, wheel: true })
        );
    }
}
