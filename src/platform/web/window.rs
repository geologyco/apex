//! The window in a web page. `page.js` has it, and calls what is here when
//! something is pressed or there is a frame to draw.

use std::cell::RefCell;
use std::error::Error;

use super::page;
use crate::app::{App, Key, UiOutcome};
use crate::config::Config;
use crate::editor::Edit;
use crate::plugin::ShellCommand;
use crate::scene::{Band, PanelView, Placement, WINDOW_WIDTH};

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// What the page has to say, before it calls.
    static SAID: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Nobody is told: everything here is read at once.
pub fn list_changed() {}

pub fn run(config: &Config) -> Result<(), Box<dyn Error>> {
    let mut app = App::new(config);
    app.look.translucent = config.acrylic();
    APP.set(Some(app));
    Ok(())
}

fn with<T>(work: impl FnOnce(&mut App) -> T) -> T {
    APP.with_borrow_mut(|app| work(app.as_mut().expect("run comes first")))
}

fn said() -> String {
    SAID.with_borrow(|said| String::from_utf8_lossy(said).into_owned())
}

/// Finish what a key or a click began.
fn settle(outcome: UiOutcome) {
    match outcome {
        UiOutcome::Hide => page::hide(),
        UiOutcome::Copy(text) => page::copy_text(&text),
        UiOutcome::Take(text) => {
            page::copy_text(&text);
            page::hide();
        }
        UiOutcome::Shell(ShellCommand::Settings) => {
            with(|app| app.look.translucent = Config::load().acrylic());
        }
        UiOutcome::Shell(ShellCommand::Quit | ShellCommand::Restart) => page::hide(),
        // The page pastes by itself.
        UiOutcome::Paste | UiOutcome::Stay | UiOutcome::Shell(_) => {}
    }
}

/// Room for a text of this length, for the call that comes next.
#[unsafe(no_mangle)]
extern "C" fn say(len: usize) -> *mut u8 {
    SAID.with_borrow_mut(|said| {
        said.resize(len, 0);
        said.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
extern "C" fn summon() {
    with(|app| app.refresh_on_show());
}

#[unsafe(no_mangle)]
extern "C" fn dismissed() {
    with(App::dismissed);
}

/// A key that types nothing, by the name that the web has for it.
#[unsafe(no_mangle)]
extern "C" fn press(ctrl: bool, shift: bool) {
    let name = said();
    let mut letters = name.chars();
    let key = match (&*name, letters.next(), letters.next()) {
        ("Escape", ..) => Key::Escape,
        ("Enter", ..) => Key::Enter,
        ("Tab", ..) => Key::Tab,
        ("ArrowUp", ..) => Key::Up,
        ("ArrowDown", ..) => Key::Down,
        ("PageUp", ..) => Key::PageUp,
        ("PageDown", ..) => Key::PageDown,
        ("ArrowLeft", ..) => Key::Left,
        ("ArrowRight", ..) => Key::Right,
        ("Home", ..) => Key::Home,
        ("End", ..) => Key::End,
        ("Delete", ..) => Key::Delete,
        ("Backspace", ..) => {
            with(|app| app.edit(Edit::Backspace { word: ctrl }));
            return;
        }
        (_, Some(letter), None) if ctrl => Key::Ctrl(letter.to_ascii_lowercase()),
        _ => return,
    };
    settle(with(|app| app.key(key, ctrl, shift)));
}

/// One at a time, as a letter may have a meaning, like a space after an alias.
#[unsafe(no_mangle)]
extern "C" fn typed() {
    for unit in said().encode_utf16().filter(|u| *u >= 0x20 && *u != 0x7F) {
        with(|app| app.edit(Edit::Char(unit)));
    }
}

#[unsafe(no_mangle)]
extern "C" fn pasted() {
    let text: String = said().chars().filter(|c| !c.is_control()).collect();
    with(|app| app.edit(Edit::Text(&text)));
}

/// Whether Tab does something here: there are fields to go through.
#[unsafe(no_mangle)]
extern "C" fn tabs() -> bool {
    with(|app| {
        let frame = app.frame();
        !frame.args.is_empty() || matches!(frame.panel, Some(PanelView::Form { .. }))
    })
}

/// Something was copied in this page.
#[unsafe(no_mangle)]
extern "C" fn copied() {
    let text = said();
    with(|app| app.copied(&text));
}

/// Find everything again, for the page to time. False if there was nothing to
/// find: the list waits while a panel is open.
#[unsafe(no_mangle)]
extern "C" fn again() -> bool {
    with(|app| {
        app.list_changed();
        app.frame().panel.is_none()
    })
}

#[unsafe(no_mangle)]
extern "C" fn moved(x: f32, y: f32) -> bool {
    with(|app| app.pointer_moved(x, y))
}

#[unsafe(no_mangle)]
extern "C" fn pressed(x: f32, y: f32) -> bool {
    with(|app| app.pointer_pressed(x, y))
}

#[unsafe(no_mangle)]
extern "C" fn released(x: f32, y: f32, shift: bool) {
    settle(with(|app| app.pointer_released(x, y, shift)));
}

#[unsafe(no_mangle)]
extern "C" fn wheel(delta: f32) -> bool {
    with(|app| app.scroll_by(-delta))
}

#[unsafe(no_mangle)]
extern "C" fn draw(dark: bool, scale: f32, caret: bool) {
    with(|app| {
        app.look.dark = app.forced_dark.unwrap_or(dark);
        app.caret_visible = caret;
        let place = Placement {
            width: (WINDOW_WIDTH * scale).round() as u32,
            height: (app.content_height() * scale).round() as u32,
            dpi: 96.0 * scale,
            opacity: 1.0,
        };
        app.ensure_renderer();
        if let Some(mut renderer) = app.renderer.take() {
            renderer.draw(&app.frame(), &place, Band::ALL);
            app.renderer = Some(renderer);
        }
    });
}

/// Have the page tell a reader of the screen which row is selected.
#[unsafe(no_mangle)]
extern "C" fn tell() {
    with(|app| match app.results.get(app.selected) {
        Some(row) => page::tell(&format!("{}, {}", row.title, row.subtitle)),
        None => page::tell(app.frame().note),
    });
}
