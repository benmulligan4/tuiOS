/// Installed app / dashboard runner — spawns third-party TUI apps in a PTY and
/// renders their output inside the tuiOS main container.
///
/// Uses `portable-pty` to create a pseudo-terminal sized to the container area,
/// and `vt100` to parse the terminal output into cells we can render with ratatui.
/// The child handle is kept so the Task Manager can see the PID, notice when the
/// app exits, and stop it.

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::thread;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use ratatui::{
    buffer::Buffer,
    layout::{Alignment, Margin, Rect},
    style::{Color, Modifier, Style},
    widgets::{Block, Borders},
    Frame,
};
use vt100::{MouseProtocolEncoding, MouseProtocolMode, Parser};

use super::super::tuios::models::Action;
use crate::touch::hits;

/// Manages a running installed app or dashboard subprocess.
pub struct InstalledDashboard {
    label: String,
    /// Shared with the reader thread, which answers the app's terminal queries.
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    parser: Arc<Mutex<Parser>>,
    /// Last known size so we can detect resizes
    last_cols: u16,
    last_rows: u16,
    /// Lines scrolled back from the live screen (0 = live).
    scroll: usize,
    exit_code: Option<u32>,
    _reader_handle: thread::JoinHandle<()>,
}

impl InstalledDashboard {
    /// Spawn the command in a PTY sized to `cols` x `rows`, keeping `scrollback`
    /// lines of history that scroll off the top. The error says why it would not start.
    pub fn start(
        label: &str,
        cmd: &[String],
        cols: u16,
        rows: u16,
        scrollback: usize,
    ) -> Result<Self, String> {
        if cmd.is_empty() {
            return Err("no command to run".into());
        }
        let (cols, rows) = (cols.max(10), rows.max(3));

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("could not open a terminal: {e:#}"))?;

        let mut command = CommandBuilder::new(&cmd[0]);
        if cmd.len() > 1 {
            command.args(&cmd[1..]);
        }
        // Set TERM so the child knows it's in a terminal
        command.env("TERM", "xterm-256color");
        // Set columns/rows env vars some apps check
        command.env("COLUMNS", cols.to_string());
        command.env("LINES", rows.to_string());

        let child = pair.slave.spawn_command(command).map_err(|e| format!("{e:#}"))?;
        drop(pair.slave); // Close slave side in parent

        let parser = Arc::new(Mutex::new(Parser::new(rows, cols, scrollback)));
        let parser_clone = Arc::clone(&parser);

        let mut reader = pair.master.try_clone_reader().map_err(|e| format!("could not read its output: {e:#}"))?;
        let writer = pair.master.take_writer().map_err(|e| format!("could not send it input: {e:#}"))?;
        let writer = Arc::new(Mutex::new(writer));
        // Weak, so that dropping the session still closes the app's input
        let reply_to = Arc::downgrade(&writer);

        // Background thread reads PTY output and feeds it to the vt100 parser
        let reader_handle = thread::spawn(move || {
            let mut buf = [0u8; 4096];
            let mut queries = QueryScanner::default();
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let replies = match parser_clone.lock() {
                            Ok(mut p) => process_output(&mut p, &mut queries, &buf[..n]),
                            Err(_) => continue,
                        };
                        if replies.is_empty() {
                            continue;
                        }
                        if let Some(writer) = reply_to.upgrade() {
                            send(&writer, &replies);
                        }
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            label: label.to_string(),
            writer,
            master: pair.master,
            child,
            parser,
            last_cols: cols,
            last_rows: rows,
            scroll: 0,
            exit_code: None,
            _reader_handle: reader_handle,
        })
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.process_id()
    }

    /// (cols, rows) of the virtual terminal.
    pub fn size(&self) -> (u16, u16) {
        (self.last_cols, self.last_rows)
    }

    /// Exit code once the process has ended; stays set afterwards.
    pub fn poll_exit(&mut self) -> Option<u32> {
        if self.exit_code.is_none() {
            if let Ok(Some(status)) = self.child.try_wait() {
                self.exit_code = Some(status.exit_code());
            }
        }
        self.exit_code
    }

    /// Ask the app to quit the way a user would (Ctrl+C).
    pub fn interrupt(&mut self) {
        send(&self.writer, b"\x03");
    }

    /// Force the process to stop.
    pub fn kill(&mut self) {
        if self.exit_code.is_none() {
            let _ = self.child.kill();
        }
    }

    /// Resize the PTY if the container area changed.
    pub fn resize_if_needed(&mut self, cols: u16, rows: u16) {
        if cols != self.last_cols || rows != self.last_rows {
            self.last_cols = cols;
            self.last_rows = rows;
            let _ = self.master.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
            if let Ok(mut p) = self.parser.lock() {
                p.set_size(rows, cols);
            }
        }
    }

    // ── Scrollback ───────────────────────────────────────────────────────

    /// (lines scrolled back, lines of history available)
    pub fn scroll_info(&self) -> (usize, usize) {
        let Ok(mut p) = self.parser.lock() else { return (0, 0) };
        // set_scrollback clamps to the history length, which is how we read it
        p.set_scrollback(usize::MAX);
        let max = p.screen().scrollback();
        p.set_scrollback(self.scroll.min(max));
        (self.scroll.min(max), max)
    }

    pub fn scroll_by(&mut self, delta: isize) {
        let (current, max) = self.scroll_info();
        self.scroll = (current as isize + delta).clamp(0, max as isize) as usize;
        if let Ok(mut p) = self.parser.lock() {
            p.set_scrollback(self.scroll);
        }
    }

    pub fn scroll_to_live(&mut self) {
        self.scroll = 0;
        if let Ok(mut p) = self.parser.lock() {
            p.set_scrollback(0);
        }
    }

    pub fn is_scrolled(&self) -> bool {
        self.scroll > 0
    }

    // ── Drawing ──────────────────────────────────────────────────────────

    /// Render the PTY screen contents into the given ratatui area.
    pub fn render(&mut self, frame: &mut Frame, area: Rect, border_style: Style) {
        let mut title = format!(" {} ", self.label);
        if self.scroll > 0 {
            let (offset, max) = self.scroll_info();
            title = format!(" {} — scrollback {}/{} · Shift+PgDn returns ", self.label, offset, max);
        }
        let block = Block::default()
            .borders(Borders::ALL)
            .title(title)
            .title_alignment(Alignment::Right)
            .style(border_style);
        frame.render_widget(block, area);

        let inner = area.inner(Margin {
            horizontal: 1,
            vertical: 1,
        });

        // An exited app keeps its last screen at its last size
        if self.exit_code.is_none() {
            self.resize_if_needed(inner.width, inner.height);
        }
        self.draw_screen(frame.buffer_mut(), inner);
        hits::area(inner, hits::Target::Pty);
        hits::scroll(inner, hits::Scroll::Pty);
    }

    /// Copy the virtual screen 1:1 into `area` of `buf`, clipping at its edges.
    pub fn draw_screen(&self, buf: &mut Buffer, area: Rect) {
        let Ok(parser) = self.parser.lock() else { return };
        let screen = parser.screen();
        for row in 0..area.height {
            let mut col = 0u16;
            while col < area.width {
                let (x, y) = (area.x + col, area.y + row);
                let Some(cell) = screen.cell(row, col) else {
                    col += 1;
                    continue;
                };
                if cell.is_wide_continuation() {
                    col += 1;
                    continue;
                }
                let wide = cell.is_wide();
                // A wide glyph that would straddle the right edge is dropped
                if wide && col + 1 >= area.width {
                    break;
                }
                let contents = cell.contents();
                let symbol: String = if contents.is_empty() {
                    " ".into()
                } else {
                    // Control characters would reach the real terminal as escapes
                    contents.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
                };
                let style = cell_style(cell);
                if let Some(target) = buf.cell_mut((x, y)) {
                    target.set_symbol(&symbol).set_style(style);
                }
                if wide {
                    if let Some(next) = buf.cell_mut((x + 1, y)) {
                        next.set_symbol("").set_style(style);
                    }
                    col += 2;
                } else {
                    col += 1;
                }
            }
        }
    }

    /// The whole virtual screen as an off-screen buffer (used for previews).
    pub fn screen_buffer(&self) -> Buffer {
        let area = Rect::new(0, 0, self.last_cols, self.last_rows);
        let mut buf = Buffer::empty(area);
        self.draw_screen(&mut buf, area);
        buf
    }

    /// Forward a key action to the PTY.
    pub fn send_key(&mut self, action: Action) {
        let bytes: &[u8] = match action {
            Action::Up => b"\x1b[A",
            Action::Down => b"\x1b[B",
            Action::Right => b"\x1b[C",
            Action::Left => b"\x1b[D",
            Action::Enter => b"\r",
            Action::Back => b"q",
            Action::Tab => b"\t",
            Action::Quit => b"\x1b",
        };
        send(&self.writer, bytes);
    }

    /// Forward a raw crossterm KeyEvent directly to the PTY.
    /// This allows all keypresses (characters, function keys, etc.) to reach
    /// the third-party app running inside the container.
    pub fn send_key_event(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        let bytes: Vec<u8> = match key.code {
            KeyCode::Char(c) => {
                if ctrl {
                    // Ctrl+A = 0x01, Ctrl+B = 0x02, etc.
                    let ctrl_byte = (c as u8).wrapping_sub(b'a').wrapping_add(1);
                    vec![ctrl_byte]
                } else {
                    let mut buf = [0u8; 4];
                    let s = c.encode_utf8(&mut buf);
                    s.as_bytes().to_vec()
                }
            }
            KeyCode::Enter => vec![b'\r'],
            KeyCode::Backspace => vec![0x7f],
            KeyCode::Tab => vec![b'\t'],
            KeyCode::BackTab => b"\x1b[Z".to_vec(),
            KeyCode::Esc => vec![0x1b],
            KeyCode::Up => b"\x1b[A".to_vec(),
            KeyCode::Down => b"\x1b[B".to_vec(),
            KeyCode::Right => b"\x1b[C".to_vec(),
            KeyCode::Left => b"\x1b[D".to_vec(),
            KeyCode::Home => b"\x1b[H".to_vec(),
            KeyCode::End => b"\x1b[F".to_vec(),
            KeyCode::PageUp => b"\x1b[5~".to_vec(),
            KeyCode::PageDown => b"\x1b[6~".to_vec(),
            KeyCode::Insert => b"\x1b[2~".to_vec(),
            KeyCode::Delete => b"\x1b[3~".to_vec(),
            KeyCode::F(n) => match n {
                1 => b"\x1bOP".to_vec(),
                2 => b"\x1bOQ".to_vec(),
                3 => b"\x1bOR".to_vec(),
                4 => b"\x1bOS".to_vec(),
                5 => b"\x1b[15~".to_vec(),
                6 => b"\x1b[17~".to_vec(),
                7 => b"\x1b[18~".to_vec(),
                8 => b"\x1b[19~".to_vec(),
                9 => b"\x1b[20~".to_vec(),
                10 => b"\x1b[21~".to_vec(),
                11 => b"\x1b[23~".to_vec(),
                12 => b"\x1b[24~".to_vec(),
                _ => return,
            },
            _ => return,
        };

        send(&self.writer, &bytes);
    }

    // ── Mouse and touch ──────────────────────────────────────────────────

    /// The app asked its terminal for mouse reports.
    pub fn wants_mouse(&self) -> bool {
        self.parser.lock().is_ok_and(|p| p.screen().mouse_protocol_mode() != MouseProtocolMode::None)
    }

    /// Pass on a mouse event at `col`, `row` of the app's own screen, in the format it
    /// asked for.
    pub fn send_mouse(&mut self, ev: &MouseEvent, col: u16, row: u16) {
        let Ok((mode, encoding)) =
            self.parser.lock().map(|p| (p.screen().mouse_protocol_mode(), p.screen().mouse_protocol_encoding()))
        else {
            return;
        };
        if let Some(bytes) = encode_mouse(ev.kind, col, row, mode, encoding) {
            send(&self.writer, &bytes);
        }
    }

    /// Scroll an app that knows nothing about mice, the way terminals do: full-screen apps
    /// get arrow keys, anything else shows its scrollback.
    pub fn scroll_rows(&mut self, rows: i32) {
        let full_screen = self.parser.lock().is_ok_and(|p| p.screen().alternate_screen());
        if !full_screen {
            self.scroll_by(-rows as isize);
            return;
        }
        let code = if rows > 0 { KeyCode::Down } else { KeyCode::Up };
        for _ in 0..rows.unsigned_abs() {
            self.send_key_event(KeyEvent::new(code, KeyModifiers::NONE));
        }
    }

    /// Send a raw character to the PTY (for passthrough keys).
    #[allow(dead_code)]
    pub fn send_raw(&mut self, ch: char) {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        send(&self.writer, s.as_bytes());
    }
}

impl Drop for InstalledDashboard {
    fn drop(&mut self) {
        // Closing the master hangs the child up; make sure it really is gone
        self.kill();
    }
}

fn send(writer: &Mutex<Box<dyn Write + Send>>, bytes: &[u8]) {
    if let Ok(mut w) = writer.lock() {
        let _ = w.write_all(bytes);
        let _ = w.flush();
    }
}

// ── Terminal queries ─────────────────────────────────────────────────────────

/// A question a program asks its terminal and may wait on. vt100 ignores these, so
/// tuiOS has to answer. On Windows the console itself asks for the cursor position at
/// startup and shows nothing of the app until it hears back.
enum Query {
    CursorPosition,
    Status,
    DeviceAttributes,
}

/// Finds queries in an app's output, including ones split between two reads.
#[derive(Default)]
struct QueryScanner {
    seq: Vec<u8>,
}

impl QueryScanner {
    /// Longer than any query answered here.
    const MAX_LEN: usize = 8;

    /// Take the next byte of output; returns the query it completes, if any.
    fn push(&mut self, byte: u8) -> Option<Query> {
        let query = match (self.seq.as_slice(), byte) {
            (_, 0x1b) => {
                self.seq.clear();
                self.seq.push(byte);
                return None;
            }
            ([0x1b], b'[') => {
                self.seq.push(byte);
                return None;
            }
            ([0x1b, b'[', ..], 0x20..=0x3f) if self.seq.len() < Self::MAX_LEN => {
                self.seq.push(byte);
                return None;
            }
            (b"\x1b[6", b'n') => Some(Query::CursorPosition),
            (b"\x1b[5", b'n') => Some(Query::Status),
            (b"\x1b[" | b"\x1b[0", b'c') => Some(Query::DeviceAttributes),
            _ => None,
        };
        self.seq.clear();
        query
    }
}

/// Feed output to the virtual screen. Returns the replies to any queries in it, each
/// worked out at the point the query was made.
fn process_output(parser: &mut Parser, queries: &mut QueryScanner, output: &[u8]) -> Vec<u8> {
    let mut replies = Vec::new();
    let mut done = 0;
    for (i, &byte) in output.iter().enumerate() {
        let Some(query) = queries.push(byte) else { continue };
        parser.process(&output[done..=i]);
        done = i + 1;
        match query {
            Query::CursorPosition => {
                let (row, col) = parser.screen().cursor_position();
                // After filling a line the cursor sits one past the last column
                let (_, cols) = parser.screen().size();
                replies.extend(format!("\x1b[{};{}R", row + 1, (col + 1).min(cols)).into_bytes());
            }
            Query::Status => replies.extend(b"\x1b[0n"),
            // A plain VT102: no sixel graphics or other extras
            Query::DeviceAttributes => replies.extend(b"\x1b[?6c"),
        }
    }
    parser.process(&output[done..]);
    replies
}

/// An xterm mouse report, or None when the app's mode does not cover this event.
fn encode_mouse(
    kind: MouseEventKind,
    col: u16,
    row: u16,
    mode: MouseProtocolMode,
    encoding: MouseProtocolEncoding,
) -> Option<Vec<u8>> {
    let button = |b: MouseButton| match b {
        MouseButton::Left => 0u16,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    };
    let (code, release) = match kind {
        MouseEventKind::Down(b) => (button(b), false),
        MouseEventKind::Up(b) => (button(b), true),
        MouseEventKind::Drag(b) => (button(b) + 32, false),
        MouseEventKind::ScrollUp => (64, false),
        MouseEventKind::ScrollDown => (65, false),
        _ => return None,
    };
    let drag = matches!(kind, MouseEventKind::Drag(_));
    let wanted = match mode {
        MouseProtocolMode::None => false,
        MouseProtocolMode::Press => !release && !drag,
        MouseProtocolMode::PressRelease => !drag,
        MouseProtocolMode::ButtonMotion | MouseProtocolMode::AnyMotion => true,
    };
    if !wanted {
        return None;
    }
    let (x, y) = (col + 1, row + 1);
    if encoding == MouseProtocolEncoding::Sgr {
        return Some(format!("\x1b[<{};{};{}{}", code, x, y, if release { 'm' } else { 'M' }).into_bytes());
    }
    // The older formats do not say which button was released
    let code = if release { 3 } else { code };
    let mut out = b"\x1b[M".to_vec();
    for value in [code + 32, x + 32, y + 32] {
        match encoding {
            MouseProtocolEncoding::Utf8 => {
                out.extend(char::from_u32(value as u32)?.to_string().into_bytes());
            }
            // One byte each, so cells past 223 cannot be reported
            _ => out.push(u8::try_from(value).ok()?),
        }
    }
    Some(out)
}

fn cell_style(cell: &vt100::Cell) -> Style {
    let mut style = Style::default();
    let fg = convert_vt100_color(cell.fgcolor());
    let bg = convert_vt100_color(cell.bgcolor());
    if fg != Color::Reset {
        style = style.fg(fg);
    }
    if bg != Color::Reset {
        style = style.bg(bg);
    }
    if cell.bold() {
        style = style.add_modifier(Modifier::BOLD);
    }
    if cell.italic() {
        style = style.add_modifier(Modifier::ITALIC);
    }
    if cell.underline() {
        style = style.add_modifier(Modifier::UNDERLINED);
    }
    if cell.inverse() {
        style = style.add_modifier(Modifier::REVERSED);
    }
    style
}

/// Convert a vt100 Color to a ratatui Color.
fn convert_vt100_color(color: vt100::Color) -> Color {
    match color {
        vt100::Color::Default => Color::Reset,
        vt100::Color::Idx(i) => Color::Indexed(i),
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use MouseProtocolEncoding as Enc;
    use MouseProtocolMode as Mode;

    const DOWN: MouseEventKind = MouseEventKind::Down(MouseButton::Left);
    const UP: MouseEventKind = MouseEventKind::Up(MouseButton::Left);
    const DRAG: MouseEventKind = MouseEventKind::Drag(MouseButton::Left);

    #[test]
    fn mouse_reports_use_the_format_the_app_asked_for() {
        let encode = |kind, enc| encode_mouse(kind, 4, 9, Mode::ButtonMotion, enc);
        assert_eq!(encode(DOWN, Enc::Sgr).unwrap(), b"\x1b[<0;5;10M");
        assert_eq!(encode(UP, Enc::Sgr).unwrap(), b"\x1b[<0;5;10m");
        assert_eq!(encode(MouseEventKind::ScrollDown, Enc::Sgr).unwrap(), b"\x1b[<65;5;10M");
        assert_eq!(encode(DOWN, Enc::Default).unwrap(), b"\x1b[M %*");
        assert_eq!(encode(UP, Enc::Default).unwrap(), b"\x1b[M#%*");
        assert_eq!(encode_mouse(DOWN, 300, 0, Mode::PressRelease, Enc::Default), None);
    }

    #[test]
    fn mouse_reports_the_app_did_not_ask_for_are_dropped() {
        assert_eq!(encode_mouse(DOWN, 0, 0, Mode::None, Enc::Sgr), None);
        assert_eq!(encode_mouse(UP, 0, 0, Mode::Press, Enc::Sgr), None);
        assert_eq!(encode_mouse(DRAG, 0, 0, Mode::PressRelease, Enc::Sgr), None);
        assert!(encode_mouse(DRAG, 0, 0, Mode::ButtonMotion, Enc::Sgr).is_some());
    }

    #[test]
    fn queries_are_answered_from_where_they_were_asked() {
        let mut parser = Parser::new(5, 10, 0);
        let mut queries = QueryScanner::default();
        let mut reply = |out: &[u8]| String::from_utf8(process_output(&mut parser, &mut queries, out)).unwrap();
        assert_eq!(reply(b"\x1b[6n"), "\x1b[1;1R");
        assert_eq!(reply(b"\r\nab\x1b[6ncd\x1b[6n"), "\x1b[2;3R\x1b[2;5R");
        // Split between two reads
        assert_eq!(reply(b"\x1b["), "");
        assert_eq!(reply(b"6n"), "\x1b[2;5R");
        // The cursor never reports a column that is off the screen
        assert_eq!(reply(b"\r0123456789\x1b[6n"), "\x1b[2;10R");
        assert_eq!(reply(b"\x1b[5n\x1b[c\x1b[0c"), "\x1b[0n\x1b[?6c\x1b[?6c");
        // Not queries: colours, cursor moves, a long sequence ending like one, plain text
        assert_eq!(reply(b"\x1b[31m\x1b[2;6H\x1b[1;2;3;4;5;6n\x1b[>c[6n"), "");
    }

    #[cfg(unix)]
    #[test]
    fn an_app_waiting_on_a_query_gets_going() {
        let script = "stty raw -echo; printf 'ab\\033[6n'; \
                      r=$(dd bs=1 count=6 2>/dev/null | tail -c 5); printf ' got %s' \"$r\"; sleep 5";
        let cmd = ["/bin/sh", "-c", script].map(String::from);
        let app = InstalledDashboard::start("test", &cmd, 40, 5, 0).unwrap();
        let screen = || app.parser.lock().unwrap().screen().contents();
        for _ in 0..200 {
            if screen().contains("got") {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(screen().trim_end(), "ab got [1;3R");
    }
}
