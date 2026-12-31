use crossterm::event::KeyModifiers;

use super::*;
use crate::app_store::state::LeftRowKind;
use crate::tuios::app::{NavContent, NavItem};
use crate::tuios::sessions::Sessions;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn nav() -> Vec<NavItem> {
    let menu = |label: &str, rows: &[(&str, &str)]| NavItem {
        label: label.into(),
        content: NavContent::Children(rows.iter().map(|(l, a)| (l.to_string(), a.to_string())).collect()),
    };
    vec![
        menu("Dashboard", &[]),
        menu("Apps", &[("Character Set", "app:CharacterSet")]),
        menu("System", &[("App Store", "page:appstore"), ("Task Manager", "page:taskmanager")]),
    ]
}

struct Shell {
    state: TuiosState,
    sessions: Sessions,
    nav: Vec<NavItem>,
}

impl Shell {
    fn new(touch: bool) -> Self {
        let mut state = TuiosState::new("Dashboard-1".into());
        state.app_store.left_visible_rows =
            vec![LeftRowKind::CategoryHeader("Games".into()), LeftRowKind::App("a-game".into())];
        state.tutorial = Some(Tutorial { touch, ..Tutorial::new() });
        Self { state, sessions: Sessions::new(), nav: nav() }
    }

    /// One turn of the main loop: open any requested page, then let the tutorial look.
    fn turn(&mut self) {
        loop {
            if let Some(page) = self.state.pending_nav_action.take() {
                self.state.active_page = page.strip_prefix("page:").map(str::to_string);
                self.state.active_app = None;
            }
            let mut c = Ctx { state: &mut self.state, sessions: &mut self.sessions, nav_items: &self.nav };
            if !tick(&mut c) {
                return;
            }
        }
    }

    fn tutorial(&mut self) -> &mut Tutorial {
        self.state.tutorial.as_mut().expect("still running")
    }

    fn step(&mut self) -> Step {
        self.tutorial().step()
    }

    fn skip_to(&mut self, step: Step) {
        while self.step() != step {
            assert_ne!(self.step(), Step::Finish, "{step:?} is not in the script");
            self.tutorial().request = Some(Request::Next);
            self.turn();
        }
    }
}

#[test]
fn it_is_due_on_a_new_install_until_it_has_been_seen() {
    let dir = std::env::temp_dir().join(format!("tuios-tutorial-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    assert!(!is_due(&dir), "installed before the tutorial existed");
    mark_seen(&dir);
    assert!(!dir.exists(), "replaying it leaves nothing behind there");

    save_seen(&dir, false);
    assert!(is_due(&dir));
    mark_seen(&dir);
    assert!(!is_due(&dir));

    fs::write(dir.join(FILE), "{ damaged").unwrap();
    assert!(!is_due(&dir));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn skipping_always_lands_where_the_next_step_can_be_done() {
    for touch in [false, true] {
        let mut shell = Shell::new(touch);
        for &step in &steps::script(touch)[1..] {
            shell.tutorial().request = Some(Request::Next);
            shell.turn();
            // Another turn would move on, or complain, if the step had not started properly
            shell.turn();
            assert_eq!(shell.step(), step, "touch: {touch}");
            assert_eq!(shell.tutorial().note(), None, "{step:?}, touch: {touch}");
        }
    }
}

#[test]
fn wandering_off_comes_back_to_the_same_step() {
    let mut shell = Shell::new(false);
    for step in [Step::Move, Step::OpenApp, Step::Switcher, Step::SwitchHome, Step::SwitchBack, Step::Browse] {
        shell.skip_to(step);
        shell.state.switcher = None;
        shell.state.active_app = None;
        shell.state.active_page = Some("settings".into());
        shell.turn();
        assert_eq!(shell.tutorial().note(), Some(OFF_TRACK), "{step:?}");
        shell.tutorial().note = None;
        shell.turn();
        assert_eq!((shell.step(), shell.tutorial().note()), (step, None));
    }
}

#[test]
fn the_app_the_user_opened_is_the_example_until_it_is_closed() {
    let mut shell = Shell::new(false);
    shell.skip_to(Step::OpenApp);
    let id = shell.sessions.launch_internal("CharacterSet", "Character Set");
    super::super::app::show_session(&mut shell.state, &mut shell.sessions, id);
    shell.turn();
    assert_eq!(shell.step(), Step::Switcher);
    let tutorial = shell.tutorial();
    assert_eq!((tutorial.app, tutorial.app_label.as_str()), (Some(id), "Character Set"));
    assert_eq!(tutorial.started_app, None, "the user's own app is theirs to close");

    shell.skip_to(Step::CloseApp);
    let events = shell.sessions.close(id);
    apply_session_events(&mut shell.state, &mut shell.sessions, events);
    shell.turn();
    assert_eq!(shell.step(), Step::TaskManager);
}

#[test]
fn only_a_typed_esc_opens_the_options() {
    let mut shell = Shell::new(true);
    shell.skip_to(Step::CloseApp);
    assert!(!handle_key(key(KeyCode::Esc), false, &mut shell.state), "the touch bar's Back is for the app");
    assert!(handle_key(key(KeyCode::Esc), true, &mut shell.state));
    assert!(shell.tutorial().options);
    assert!(handle_key(key(KeyCode::Esc), true, &mut shell.state));
    assert!(!shell.tutorial().options);
}

#[test]
fn esc_does_not_skip_the_welcome_card_by_itself() {
    let mut shell = Shell::new(false);
    handle_key(key(KeyCode::Esc), true, &mut shell.state);
    assert_eq!(shell.tutorial().request, None);
    handle_key(key(KeyCode::Enter), true, &mut shell.state);
    assert_eq!(shell.tutorial().request, Some(Request::End));
}

#[test]
fn asking_for_the_tutorial_goes_straight_to_its_first_step() {
    for (touch, first) in [(false, Step::Focus), (true, Step::OpenMenu)] {
        let mut shell = Shell::new(touch);
        shell.state.active_page = Some("settings".into());
        shell.state.tutorial = Some(Tutorial::without_welcome(touch));
        shell.turn();
        shell.turn();
        assert_eq!((shell.step(), shell.tutorial().note()), (first, None));
        assert_eq!(shell.state.active_page, None);
    }
}

#[test]
fn the_welcome_always_has_room_for_its_question_and_answers() {
    use ratatui::{backend::TestBackend, Terminal};

    let shell = Shell::new(false);
    for (width, height) in [(100, 30), (45, 16), (30, 10)] {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| render(f, f.area(), f.area(), &shell.state, &shell.nav)).unwrap();
        let cells = terminal.backend().buffer().content();
        let screen: String = cells.iter().map(|c| c.symbol()).filter(|s| !"│ ".contains(s)).collect();
        for text in ["MadebyBenMulligan", "Wouldyouliketodothetutorial?", "Yes", "NoThanks"] {
            assert!(screen.contains(text), "{text} at {width}x{height}: {screen}");
        }
    }
}

#[test]
fn nothing_can_be_installed_during_the_tutorial() {
    let mut shell = Shell::new(false);
    shell.skip_to(Step::Details);
    for code in [KeyCode::Enter, KeyCode::Char('e'), KeyCode::Char('9')] {
        assert!(handle_key(key(code), true, &mut shell.state), "{code:?}");
    }
    assert_eq!(shell.tutorial().note(), Some(NO_INSTALLS));
    assert!(!handle_key(key(KeyCode::Backspace), true, &mut shell.state));
    shell.state.app_store.focus = AppStoreFocus::LeftPane;
    assert!(!handle_key(key(KeyCode::Enter), true, &mut shell.state), "choosing an app still works");

    shell.state.tutorial = None;
    shell.state.app_store.focus = AppStoreFocus::RightPane;
    assert!(!handle_key(key(KeyCode::Enter), true, &mut shell.state));
}
