/// File Explorer — internal tuiOS app.
///
/// A file explorer built on ratatui-explorer. Navigate directories
/// with arrow keys / WASD. Enter opens directories, Q/Backspace
/// closes the app.
///
/// tuiOS Internal App API:
///     start()               — called when the app is opened
///     stop()                — called when the app is closed
///     render(frame, area)   — draw the app inside the main container
///     handle_key(code)      — receive raw key codes; return action

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
use ratatui::{
    layout::Rect,
    style::Style,
    widgets::FrameExt,
    Frame,
};
use ratatui_explorer::{FileExplorer, FileExplorerBuilder, Theme};

/// Action returned by the file explorer to the tuiOS shell.
pub enum FileExplorerAction {
    Back,
}

pub struct FileExplorerApp {
    explorer: Option<FileExplorer>,
}

impl FileExplorerApp {
    pub fn new() -> Self {
        Self { explorer: None }
    }

    pub fn start(&mut self) {
        let theme = Theme::default().add_default_title();
        // ratatui-explorer 0.3 hides dotfiles by default; keep showing them as before.
        self.explorer = FileExplorerBuilder::default()
            .theme(theme)
            .show_hidden(true)
            .build()
            .ok();
    }

    pub fn stop(&mut self) {
        self.explorer = None;
    }

    /// Handle a key code string from the tuiOS shell.
    /// Returns Some(FileExplorerAction::Back) to close the app.
    pub fn handle_key(&mut self, code: &str) -> Option<FileExplorerAction> {
        // Q / Backspace closes the app (Back action from tuiOS)
        if code == "q" || code == "Q" || code == "Backspace" {
            return Some(FileExplorerAction::Back);
        }

        // Map tuiOS key names to crossterm KeyCode for the explorer
        let key_code = match code {
            "Up" => KeyCode::Up,
            "Down" => KeyCode::Down,
            "Left" => KeyCode::Left,
            "Right" => KeyCode::Right,
            "Enter" => KeyCode::Enter,
            _ => return None,
        };

        let key_event = KeyEvent {
            code: key_code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        };

        if let Some(ref mut explorer) = self.explorer {
            let event = Event::Key(key_event);
            let _ = explorer.handle(&event);
        }

        None
    }

    /// Render the file explorer in the given area.
    pub fn render(&mut self, frame: &mut Frame, area: Rect, _border_style: Style) {
        if let Some(ref explorer) = self.explorer {
            frame.render_widget_ref(explorer.widget(), area);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_shows_hidden_files() {
        let dir = std::env::temp_dir().join(format!("tuios-file-explorer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".hidden"), "").unwrap();
        std::fs::write(dir.join("visible"), "").unwrap();

        let mut app = FileExplorerApp::new();
        app.start();
        let explorer = app.explorer.as_mut().expect("explorer should start");
        explorer.set_cwd(&dir).unwrap();
        let names: Vec<&str> = explorer.files().iter().map(|f| f.name.as_str()).collect();

        let _ = std::fs::remove_dir_all(&dir);
        assert!(names.contains(&".hidden"), "dotfiles should be listed: {names:?}");
        assert!(names.contains(&"visible"));
    }
}
