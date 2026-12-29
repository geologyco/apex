//! The window on macOS: a panel that takes the keyboard without making apex
//! the app that is in use, so the one that is stays as it was. And what else
//! apex needs of the desktop: the hotkey, the menu bar, the clipboard.
//!
//! The first apex stays, and `apex daemon` starts it out of sight. Each one
//! after that only has the first show or hide its window, and ends.
//!
//! AppKit calls back in the middle of being called - taking the window away
//! has it lose the keyboard, which is told at once - so none of it is ever
//! called while `App` is borrowed.

use std::cell::{Cell, OnceCell, RefCell};
use std::error::Error;
use std::ffi::c_void;
use std::ptr::{null, null_mut};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSAppearance, NSAppearanceCustomization,
    NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSApplicationActivationPolicy,
    NSApplicationDelegate, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSEvent,
    NSEventModifierFlags, NSFont, NSFontWeightBold, NSGraphicsContext, NSImage, NSMenu, NSMenuItem,
    NSPanel, NSPasteboard, NSPasteboardTypeString, NSScreen, NSStatusBar, NSStatusItem,
    NSStatusWindowLevel, NSTextInputClient, NSTrackingArea, NSTrackingAreaOptions,
    NSVariableStatusItemLength, NSView, NSVisualEffectMaterial, NSVisualEffectState,
    NSVisualEffectView, NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowDelegate,
    NSWindowStyleMask,
};
use objc2_core_graphics::{CGBitmapContextCreateImage, CGContext, CGPath};
use objc2_foundation::{
    NSArray, NSAttributedString, NSAttributedStringKey, NSDate, NSEdgeInsets, NSNotFound,
    NSNotification, NSObjectProtocol, NSPoint, NSRange, NSRangePointer, NSRect, NSSize, NSString,
    NSTimer, NSUserDefaults, ns_string,
};

use crate::app::{App, FADE, FADE_FROM, Key, UiOutcome};
use crate::canvas::{CORNER, bitmap};
use crate::config::Config;
use crate::editor::{Edit, from_utf16};
use crate::platform::unix::instance::Instance;
use crate::plugin::ShellCommand;
use crate::scene::{Band, Font, INPUT_H, Placement, ROW_H, WINDOW_WIDTH};

/// In seconds.
const CARET_BLINK: f64 = 0.53;
/// How often the clipboard is looked at while its history is kept: macOS has
/// no way to be told.
const CLIPBOARD_LOOK: f64 = 0.5;
/// Longest text to paste: these are one-line fields, not a document editor.
const MAX_PASTE: usize = 4096;
/// What marks something copied as not to be kept, by common agreement.
const SECRETS: [&str; 2] = [
    "org.nspasteboard.ConcealedType",
    "org.nspasteboard.TransientType",
];

thread_local! {
    /// On the main thread, for what is called by no object.
    static VIEW: OnceCell<Retained<View>> = const { OnceCell::new() };
}

fn with_view(work: impl FnOnce(&View)) {
    if let Some(view) = VIEW.with(|view| view.get().cloned()) {
        work(&view);
    }
}

/// Have the main thread do this, soon. From any thread.
fn on_main(work: extern "C" fn(*mut c_void)) {
    unsafe extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(
            queue: *const c_void,
            context: *mut c_void,
            work: extern "C" fn(*mut c_void),
        );
    }
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, null_mut(), work) }
}

/// Something the list draws from has been read anew: bring the window up to
/// date. For the background threads that did the reading.
pub fn list_changed() {
    extern "C" fn changed(_: *mut c_void) {
        with_view(View::list_changed);
    }
    on_main(changed);
}

fn toggle_soon() {
    extern "C" fn toggle(_: *mut c_void) {
        with_view(View::toggle);
    }
    on_main(toggle);
}

fn warm_up_soon() {
    extern "C" fn warm_up(_: *mut c_void) {
        with_view(View::warm_up);
    }
    on_main(warm_up);
}

pub fn run(config: &Config) -> Result<(), Box<dyn Error>> {
    let hidden = std::env::args().nth(1).as_deref() == Some("daemon");
    // The same folder however apex is started, which the system's own for
    // temporary files is not always.
    let dir = crate::config::state_dir().ok_or("there is no home folder")?;
    std::fs::create_dir_all(&dir)?;
    let Some(instance) = Instance::first(&dir, hidden)? else {
        return Ok(());
    };
    find_homebrew();
    crate::setup::ensure(config);

    let mtm = MainThreadMarker::new().ok_or("this has to be the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    // In the menu bar at most: not in the Dock, nor among the apps that
    // Command-Tab goes through.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let view = View::new(mtm, config);
    app.setDelegate(Some(ProtocolObject::from_ref(&*view)));
    let _ = VIEW.with(|v| v.set(view.clone()));
    hotkey::listen();
    view.read_config(config);

    let listener = instance.listener.try_clone()?;
    std::thread::spawn(move || {
        for other in listener.incoming() {
            if other.is_ok() {
                toggle_soon();
            }
        }
    });
    if hidden {
        warm_up_soon();
    } else {
        toggle_soon();
    }
    app.run();

    if view.ivars().restart.get() {
        // With the lock gone, so that it does not take this one for running.
        // Not in place of this one: its icon would be missing in the menu bar.
        drop(instance);
        crate::launch::start(&[crate::setup::own_path()?], "");
    }
    Ok(())
}

/// What apex starts looks for programs where a terminal would: what starts at
/// login does not know of Homebrew.
fn find_homebrew() {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut all: Vec<_> = std::env::split_paths(&path).collect();
    for dir in ["/usr/local/bin", "/opt/homebrew/bin"] {
        if !all.iter().any(|d| d.as_os_str() == dir) {
            all.insert(0, dir.into());
        }
    }
    if let Ok(path) = std::env::join_paths(all) {
        // There is no other thread yet that could be reading it.
        unsafe { std::env::set_var("PATH", path) }
    }
}

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "ApexPanel"]
    struct Panel;

    impl Panel {
        /// One without a title bar does not get the keyboard unless it asks.
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }
    }
);

struct Shell {
    app: RefCell<App>,
    panel: Retained<Panel>,
    /// The blur, with the view on top.
    backdrop: Retained<NSVisualEffectView>,
    /// Pixels to a point, on the screen that the window was last on.
    scale: Cell<f64>,
    shown: Cell<bool>,
    /// Whether what is selected is a text that an input method is still
    /// putting together.
    composing: Cell<bool>,
    /// Blinks the caret while the window is up.
    blink: RefCell<Option<Retained<NSTimer>>>,
    /// Looks at the clipboard while some plugin wants to hear of it.
    look: RefCell<Option<Retained<NSTimer>>>,
    /// How many times the clipboard had changed at the last look.
    copies: Cell<isize>,
    tray: RefCell<Option<Retained<NSStatusItem>>>,
    hotkey: Cell<Option<hotkey::Registered>>,
    restart: Cell<bool>,
}

define_class!(
    // What the window is filled with, and what AppKit tells of anything.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ApexView"]
    #[ivars = Shell]
    struct View;

    impl View {
        /// From the top left corner, as the scene has it.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            self.draw(dirty);
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            // The system says below what it comes to: some text, or a command
            // by its name.
            self.interpretKeyEvents(&NSArray::from_slice(&[event]));
        }

        /// Keys pressed with Command come here first.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            let held = event.modifierFlags();
            let other = NSEventModifierFlags::Control | NSEventModifierFlags::Option;
            // The letter that it stands for in a chord, on any keyboard.
            let letter = event.characters().and_then(|c| c.to_string().chars().next());
            match letter.filter(char::is_ascii_alphabetic) {
                Some(c) if held.contains(NSEventModifierFlags::Command) && !held.intersects(other) => {
                    let shift = held.contains(NSEventModifierFlags::Shift);
                    self.press(Key::Ctrl(c.to_ascii_lowercase()), true, shift);
                    true
                }
                _ => false,
            }
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.point_at(event);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.point_at(event);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let (x, y) = self.point(event);
            let changed = self.ivars().app.borrow_mut().pointer_pressed(x, y);
            if changed {
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let (x, y) = self.point(event);
            let shift = event.modifierFlags().contains(NSEventModifierFlags::Shift);
            let outcome = self.ivars().app.borrow_mut().pointer_released(x, y, shift);
            self.settle(outcome);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            // A trackpad says how far, and a wheel by how many lines.
            let by = event.scrollingDeltaY() as f32;
            let dips = if event.hasPreciseScrollingDeltas() { by } else { by * ROW_H };
            let changed = self.ivars().app.borrow_mut().scroll_by(dips);
            if changed {
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(blink:))]
        fn blink(&self, _timer: &NSTimer) {
            let band = {
                let mut app = self.ivars().app.borrow_mut();
                app.caret_visible = !app.caret_visible;
                app.caret_band()
            };
            if let Some(Band { top, bottom }) = band {
                let (top, bottom) = (top as f64, bottom as f64);
                let size = NSSize::new(WINDOW_WIDTH as f64, bottom - top);
                self.setNeedsDisplayInRect(NSRect::new(NSPoint::new(0.0, top), size));
            }
        }

        #[unsafe(method(lookAtClipboard:))]
        fn look_at_clipboard(&self, _timer: &NSTimer) {
            let clipboard = NSPasteboard::generalPasteboard();
            let count = clipboard.changeCount();
            if self.ivars().copies.replace(count) == count {
                return;
            }
            let secret = clipboard.types().is_some_and(|types| {
                types.iter().any(|kind| SECRETS.contains(&&*kind.to_string()))
            });
            if let Some(text) = clipboard_text().filter(|_| !secret) {
                self.ivars().app.borrow_mut().copied(&text);
            }
        }

        // What is in the menu of the icon in the menu bar.

        #[unsafe(method(openApex:))]
        fn open_apex(&self, _sender: Option<&AnyObject>) {
            self.show();
        }

        #[unsafe(method(reload:))]
        fn reload(&self, _sender: Option<&AnyObject>) {
            self.ivars().app.borrow_mut().reload();
            self.settle(UiOutcome::Shell(ShellCommand::Settings));
        }

        #[unsafe(method(openConfig:))]
        fn open_config(&self, _sender: Option<&AnyObject>) {
            crate::plugins::commands::open_config_file();
        }

        #[unsafe(method(quit:))]
        fn quit(&self, _sender: Option<&AnyObject>) {
            self.settle(UiOutcome::Shell(ShellCommand::Quit));
        }
    }

    unsafe impl NSObjectProtocol for View {}

    unsafe impl NSApplicationDelegate for View {
        /// Apex was opened again, from Finder or the like.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopened(&self, _app: &NSApplication, _visible: bool) -> bool {
            self.show();
            false
        }
    }

    unsafe impl NSWindowDelegate for View {
        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _: &NSNotification) {
            self.hide();
        }
    }

    unsafe impl NSTextInputClient for View {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, text: &AnyObject, replace: NSRange) {
            self.ivars().composing.set(false);
            {
                let mut app = self.ivars().app.borrow_mut();
                select(&mut app, replace);
                // One at a time, as a space may do more than type one.
                for unit in plain(text).encode_utf16().filter(|u| *u >= 0x20 && *u != 0x7F) {
                    app.edit(Edit::Char(unit));
                }
            }
            self.settle(UiOutcome::Stay);
        }

        #[unsafe(method(doCommandBySelector:))]
        fn do_command(&self, command: Sel) {
            self.obey(&command.name().to_string_lossy());
        }

        /// What an input method has so far. It is selected, so that what comes
        /// next takes its place.
        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, text: &AnyObject, _selected: NSRange, replace: NSRange) {
            let text = plain(text);
            {
                let mut app = self.ivars().app.borrow_mut();
                select(&mut app, replace);
                app.edit(Edit::Text(&text));
                if let Some(field) = app.focused_field() {
                    let end = field.caret();
                    field.set_caret(end - text.len().min(end), false);
                    field.set_caret(end, true);
                }
            }
            self.ivars().composing.set(!text.is_empty());
            self.settle(UiOutcome::Stay);
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            if self.ivars().composing.replace(false)
                && let Some(field) = self.ivars().app.borrow_mut().focused_field()
            {
                field.set_caret(field.caret(), false);
            }
            self.settle(UiOutcome::Stay);
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            self.ivars().composing.get()
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            if self.ivars().composing.get() {
                self.selection()
            } else {
                NOWHERE
            }
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            self.selection()
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn substring(&self, range: NSRange, _: NSRangePointer) -> Option<Retained<NSAttributedString>> {
            self.part(range).map(|part| NSAttributedString::from_nsstring(&NSString::from_str(&part)))
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::new()
        }

        /// Where the list of an input method goes: below the search bar.
        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect(&self, _range: NSRange, _: NSRangePointer) -> NSRect {
            let NSRect { origin, size } = self.ivars().panel.frame();
            let bar = INPUT_H as f64;
            let at = NSPoint::new(origin.x + 20.0, origin.y + size.height - bar);
            NSRect::new(at, NSSize::new(1.0, bar))
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn character_at(&self, _point: NSPoint) -> usize {
            NOWHERE.location
        }
    }
);

const NOWHERE: NSRange = NSRange {
    location: NSNotFound as usize,
    length: 0,
};

/// The text the system has for typing, which may come with a look of its own.
fn plain(text: &AnyObject) -> String {
    match text.downcast_ref::<NSAttributedString>() {
        Some(text) => text.string().to_string(),
        None => text
            .downcast_ref::<NSString>()
            .map_or(String::new(), NSString::to_string),
    }
}

/// Select what is to be typed over, if that is something else than what is
/// selected already: a letter that is to get an accent.
fn select(app: &mut App, range: NSRange) {
    if range.location != NOWHERE.location
        && let Some(field) = app.focused_field()
    {
        let ends = [range.location, range.end()].map(|units| from_utf16(field.text(), units));
        field.set_caret(ends[0], false);
        field.set_caret(ends[1], true);
    }
}

/// The key that does elsewhere what this command does, one that the system's
/// key bindings name. And whether it does so with Ctrl, a word at a time, and
/// with Shift, selecting.
fn key_of(command: &str) -> Option<(Key, bool, bool)> {
    let (name, selects) = match command.strip_suffix("AndModifySelection:") {
        Some(name) => (name, true),
        None => (command.strip_suffix(':')?, command == "insertBacktab:"),
    };
    let key = match name {
        "moveLeft" | "moveBackward" | "moveWordLeft" | "moveWordBackward" => Key::Left,
        "moveRight" | "moveForward" | "moveWordRight" | "moveWordForward" => Key::Right,
        "moveToBeginningOfLine"
        | "moveToLeftEndOfLine"
        | "moveToBeginningOfParagraph"
        | "moveParagraphBackward"
        | "moveToBeginningOfDocument"
        | "scrollToBeginningOfDocument" => Key::Home,
        "moveToEndOfLine"
        | "moveToRightEndOfLine"
        | "moveToEndOfParagraph"
        | "moveParagraphForward"
        | "moveToEndOfDocument"
        | "scrollToEndOfDocument" => Key::End,
        "moveUp" => Key::Up,
        "moveDown" => Key::Down,
        "pageUp" | "scrollPageUp" => Key::PageUp,
        "pageDown" | "scrollPageDown" => Key::PageDown,
        "insertTab" | "insertBacktab" => Key::Tab,
        "insertNewline" | "insertLineBreak" | "insertNewlineIgnoringFieldEditor" => Key::Enter,
        "cancelOperation" => Key::Escape,
        "deleteForward" | "deleteWordForward" => Key::Delete,
        _ => return None,
    };
    Some((key, name.contains("Word"), selects))
}

/// Whether the Mac is set to dark, or is at this hour.
fn is_dark() -> bool {
    let style =
        NSUserDefaults::standardUserDefaults().stringForKey(ns_string!("AppleInterfaceStyle"));
    style.is_some_and(|style| style.isEqualToString(ns_string!("Dark")))
}

/// The screen that the pointer is on.
fn screen(mtm: MainThreadMarker) -> Option<Retained<NSScreen>> {
    let at = NSEvent::mouseLocation();
    let has_it = |screen: &Retained<NSScreen>| {
        let NSRect { origin, size } = screen.frame();
        (origin.x..=origin.x + size.width).contains(&at.x)
            && (origin.y..=origin.y + size.height).contains(&at.y)
    };
    let screens = NSScreen::screens(mtm);
    let mut screens = screens.iter();
    screens.find(has_it).or_else(|| NSScreen::mainScreen(mtm))
}

fn clipboard_text() -> Option<String> {
    let text = NSPasteboard::generalPasteboard().stringForType(unsafe { NSPasteboardTypeString });
    text.map(|text| text.to_string())
}

fn copy(text: &str) {
    let clipboard = NSPasteboard::generalPasteboard();
    clipboard.clearContents();
    let kind = unsafe { NSPasteboardTypeString };
    clipboard.setString_forType(&NSString::from_str(text), kind);
}

/// The window's shape at its smallest, to be stretched in the middle. The blur
/// and the shadow go by it. The blur takes its pixels for those of the screen,
/// so it has to be made for a screen of that `scale`.
fn shape(scale: f64) -> Option<Retained<NSImage>> {
    let radius = CORNER as f64 + 0.5;
    let side = 2.0 * radius + 1.0;
    let (px, round) = (side * scale, radius * scale);
    let image = unsafe {
        let on = bitmap(null_mut(), px as usize, px as usize)?;
        let whole = NSRect::new(NSPoint::ZERO, NSSize::new(px, px));
        let path = CGPath::with_rounded_rect(whole, round, round, null());
        CGContext::add_path(Some(&on), Some(&path));
        CGContext::fill_path(Some(&on));
        CGBitmapContextCreateImage(Some(&on))?
    };
    let size = NSSize::new(side, side);
    let image = NSImage::initWithCGImage_size(NSImage::alloc(), &image, size);
    image.setCapInsets(NSEdgeInsets {
        top: radius,
        left: radius,
        bottom: radius,
        right: radius,
    });
    Some(image)
}

impl View {
    fn new(mtm: MainThreadMarker, config: &Config) -> Retained<Self> {
        let app = App::new(config);
        let size = NSSize::new(WINDOW_WIDTH as f64, app.content_height() as f64);
        let whole = NSRect::new(NSPoint::ZERO, size);

        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let panel: Retained<Panel> = unsafe {
            msg_send![
                super(Panel::alloc(mtm).set_ivars(())),
                initWithContentRect: whole,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        };
        panel.setTitle(ns_string!("Apex"));
        // Above everything, wherever the user is: on each desktop, and over
        // an app that fills the screen.
        panel.setLevel(NSStatusWindowLevel);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        // It is never the window of the app in use, which panels go by.
        panel.setHidesOnDeactivate(false);
        panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);
        unsafe { panel.setReleasedWhenClosed(false) };

        let backdrop = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), whole);
        backdrop.setMaterial(NSVisualEffectMaterial::HUDWindow);
        backdrop.setWantsLayer(true);
        panel.setContentView(Some(&backdrop));

        let view = Self::alloc(mtm).set_ivars(Shell {
            app: RefCell::new(app),
            panel: panel.clone(),
            backdrop: backdrop.clone(),
            scale: Cell::new(0.0),
            shown: Cell::new(false),
            composing: Cell::new(false),
            blink: RefCell::new(None),
            look: RefCell::new(None),
            copies: Cell::new(-1),
            tray: RefCell::new(None),
            hotkey: Cell::new(None),
            restart: Cell::new(false),
        });
        let view: Retained<Self> = unsafe { msg_send![super(view), initWithFrame: whole] };
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        // Or the mouse is only heard of while it is pressed.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                NSTrackingAreaOptions::MouseMoved
                    | NSTrackingAreaOptions::ActiveAlways
                    | NSTrackingAreaOptions::InVisibleRect,
                Some(&view),
                None,
            )
        };
        view.addTrackingArea(&area);
        backdrop.addSubview(&view);
        panel.setDelegate(Some(ProtocolObject::from_ref(&*view)));
        view
    }

    /// Take up what of the config is the window's: at the start, and again
    /// each time it was read anew.
    fn read_config(&self, config: &Config) {
        let shell = self.ivars();
        let blurred = config.acrylic();
        shell.app.borrow_mut().look.translucent = blurred;
        // Under a solid window it need not be worked out.
        shell.backdrop.setState(if blurred {
            NSVisualEffectState::Active
        } else {
            NSVisualEffectState::Inactive
        });
        self.choose_theme();
        self.show_tray(config.general_flag("tray_icon", true));
        // The old one goes first, or the same one would be taken.
        drop(shell.hotkey.take());
        shell.hotkey.set(hotkey::register(config.hotkey));
        self.watch_clipboard();
    }

    fn choose_theme(&self) {
        let shell = self.ivars();
        let dark = {
            let mut app = shell.app.borrow_mut();
            app.look.dark = app.forced_dark.unwrap_or_else(is_dark);
            app.look.dark
        };
        // Which the blur goes by.
        let name = unsafe {
            if dark {
                NSAppearanceNameDarkAqua
            } else {
                NSAppearanceNameAqua
            }
        };
        let look = NSAppearance::appearanceNamed(name);
        shell.panel.setAppearance(look.as_deref());
    }

    /// Do ahead what takes most of the first summon: finding the fonts, and
    /// having the system get ready for typed text.
    fn warm_up(&self) {
        if let Some(renderer) = self.ivars().app.borrow_mut().ensure_renderer() {
            for font in Font::ALL {
                renderer.canvas.measure("Apex", font);
            }
        }
        if let Some(input) = self.inputContext() {
            input.activate();
            input.deactivate();
        }
    }

    fn toggle(&self) {
        let shell = self.ivars();
        if shell.shown.get() && shell.panel.isKeyWindow() {
            self.hide();
        } else {
            self.show();
        }
    }

    /// Bring the window up, a fifth from the top of the screen in use, and
    /// have it take the keyboard.
    fn show(&self) {
        let (shell, mtm) = (self.ivars(), self.mtm());
        let panel = &shell.panel;
        if !shell.shown.get() {
            self.choose_theme();
            let (height, fades) = {
                let mut app = shell.app.borrow_mut();
                app.caret_visible = true;
                app.refresh_on_show();
                (app.content_height() as f64, app.animate)
            };
            if let Some(screen) = screen(mtm) {
                let scale = screen.backingScaleFactor();
                if shell.scale.replace(scale) != scale {
                    shell.backdrop.setMaskImage(shape(scale).as_deref());
                }
                let NSRect { origin, size } = screen.visibleFrame();
                let width = WINDOW_WIDTH as f64;
                let left = origin.x + (size.width - width) / 2.0;
                let top = origin.y + size.height * 0.8;
                let at = NSPoint::new(left.round(), (top - height).round());
                panel.setFrame_display(NSRect::new(at, NSSize::new(width, height)), false);
            }
            self.setNeedsDisplay(true);
            let blink = unsafe { self.every(CARET_BLINK, sel!(blink:)) };
            shell.blink.replace(Some(blink));
            shell.shown.set(true);
            panel.setAlphaValue(if fades { FADE_FROM as f64 } else { 1.0 });
            if fades {
                NSAnimationContext::beginGrouping();
                NSAnimationContext::currentContext().setDuration(FADE.as_secs_f64());
                panel.animator().setAlphaValue(1.0);
                NSAnimationContext::endGrouping();
            }
        }
        NSApplication::sharedApplication(mtm).unhideWithoutActivation();
        panel.orderFrontRegardless();
        panel.makeKeyAndOrderFront(None);
        panel.makeFirstResponder(Some(self));
        // Which the app being in use would do.
        if let Some(input) = self.inputContext() {
            input.activate();
        }
    }

    fn hide(&self) {
        let shell = self.ivars();
        // Taking the window away comes back here.
        if !shell.shown.replace(false) {
            return;
        }
        if let Some(timer) = shell.blink.take() {
            timer.invalidate();
        }
        if shell.composing.replace(false)
            && let Some(input) = self.inputContext()
        {
            input.discardMarkedText();
        }
        shell.panel.orderOut(None);
        shell.app.borrow_mut().dismissed();
        // Its picture, some megabytes that the next summon draws anew.
        if let Some(layer) = self.layer() {
            unsafe { layer.setContents(None) };
        }
    }

    fn list_changed(&self) {
        // While hidden there is nothing to do: showing reads it all.
        if self.ivars().shown.get() {
            self.ivars().app.borrow_mut().list_changed();
            self.setNeedsDisplay(true);
        }
    }

    /// A timer that calls a method of this view, time and again.
    unsafe fn every(&self, seconds: f64, method: Sel) -> Retained<NSTimer> {
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                seconds, self, method, None, true,
            )
        };
        // So that the Mac wakes up less often.
        timer.setTolerance(seconds / 10.0);
        timer
    }

    fn draw(&self, dirty: NSRect) {
        let Some(on) = NSGraphicsContext::currentContext() else {
            return;
        };
        let scale = self.window().map_or(1.0, |w| w.backingScaleFactor());
        let size = self.bounds().size;
        let mut app = self.ivars().app.borrow_mut();
        app.dpi = 96.0 * scale as f32;
        let place = Placement {
            width: (size.width * scale).round() as u32,
            height: (size.height * scale).round() as u32,
            dpi: app.dpi,
            // The window's own fades it.
            opacity: 1.0,
        };
        let band = Band {
            top: dirty.origin.y as f32,
            bottom: (dirty.origin.y + dirty.size.height) as f32,
        };
        app.ensure_renderer();
        // The frame borrows the whole App, so the renderer leaves it while it
        // draws.
        if let Some(mut renderer) = app.renderer.take() {
            renderer.canvas.context = Some(on.CGContext().into());
            renderer.draw(&app.frame(), &place, band);
            renderer.canvas.context = None;
            app.renderer = Some(renderer);
        }
    }

    /// Where the pointer was at an event, in DIPs.
    fn point(&self, event: &NSEvent) -> (f32, f32) {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        (at.x as f32, at.y as f32)
    }

    fn point_at(&self, event: &NSEvent) {
        let (x, y) = self.point(event);
        let changed = self.ivars().app.borrow_mut().pointer_moved(x, y);
        if changed {
            self.setNeedsDisplay(true);
        }
    }

    /// What is selected, or where the caret is, as AppKit counts.
    fn selection(&self) -> NSRange {
        let mut app = self.ivars().app.borrow_mut();
        let Some(field) = app.focused_field() else {
            return NOWHERE;
        };
        let (start, end) = field.selection().unwrap_or((field.caret(), field.caret()));
        let units = |text: &str| text.encode_utf16().count();
        NSRange::new(
            units(&field.text()[..start]),
            units(&field.text()[start..end]),
        )
    }

    /// A part of the text that is being typed in.
    fn part(&self, range: NSRange) -> Option<String> {
        let mut app = self.ivars().app.borrow_mut();
        let text = app.focused_field()?.text();
        let part = text.get(from_utf16(text, range.location)..from_utf16(text, range.end()))?;
        Some(part.to_string())
    }

    fn press(&self, key: Key, ctrl: bool, shift: bool) {
        let outcome = self.ivars().app.borrow_mut().key(key, ctrl, shift);
        self.settle(outcome);
    }

    /// Do what one of the system's key bindings says.
    fn obey(&self, command: &str) {
        let shell = self.ivars();
        match command {
            "deleteBackward:" | "deleteBackwardByDecomposingPreviousCharacter:" => {
                shell.app.borrow_mut().edit(Edit::Backspace { word: false });
            }
            "deleteWordBackward:" => {
                shell.app.borrow_mut().edit(Edit::Backspace { word: true });
            }
            "deleteToBeginningOfLine:" | "deleteToBeginningOfParagraph:" => {
                let mut app = shell.app.borrow_mut();
                if app.selected_text().is_none() {
                    app.key(Key::Home, false, true);
                }
                app.edit(Edit::Backspace { word: false });
            }
            "deleteToEndOfLine:" | "deleteToEndOfParagraph:" => {
                let mut app = shell.app.borrow_mut();
                if app.selected_text().is_none() {
                    app.key(Key::End, false, true);
                }
                app.edit(Edit::Delete { word: false });
            }
            _ => {
                if let Some((key, word, selects)) = key_of(command) {
                    self.press(key, word, selects);
                }
                return;
            }
        }
        self.settle(UiOutcome::Stay);
    }

    /// Finish what a key or a click began.
    fn settle(&self, outcome: UiOutcome) {
        let shell = self.ivars();
        match outcome {
            UiOutcome::Hide => return self.hide(),
            UiOutcome::Shell(command @ (ShellCommand::Quit | ShellCommand::Restart)) => {
                shell.restart.set(command == ShellCommand::Restart);
                return NSApplication::sharedApplication(self.mtm()).stop(None);
            }
            UiOutcome::Shell(ShellCommand::ToggleTray) => {
                let shows = shell.tray.borrow().is_none();
                self.show_tray(shows);
                let value = if shows { "true" } else { "false" };
                crate::config::set_value_file("general", "tray_icon", value);
                return self.hide();
            }
            UiOutcome::Shell(ShellCommand::Settings) => self.read_config(&Config::load()),
            UiOutcome::Copy(text) => copy(&text),
            UiOutcome::Take(text) => {
                copy(&text);
                return self.hide();
            }
            UiOutcome::Paste => {
                // Control characters go rather than turn into spaces: the
                // common case is a link copied with a line break after it.
                let text = clipboard_text().unwrap_or_default();
                let text = text.chars().take(MAX_PASTE).filter(|c| !c.is_control());
                let text: String = text.collect();
                shell.app.borrow_mut().edit(Edit::Text(&text));
            }
            UiOutcome::Stay | UiOutcome::Shell(_) => {}
        }
        // The caret shows while typing, rather than blink off in the middle.
        shell.app.borrow_mut().caret_visible = true;
        if let Some(blink) = &*shell.blink.borrow() {
            blink.setFireDate(&NSDate::dateWithTimeIntervalSinceNow(CARET_BLINK));
        }
        // A form may need more room. Its top stays where it is.
        let height = shell.app.borrow().content_height() as f64;
        let mut frame = shell.panel.frame();
        if frame.size.height != height {
            frame.origin.y += frame.size.height - height;
            frame.size.height = height;
            shell.panel.setFrame_display(frame, false);
        }
        self.setNeedsDisplay(true);
    }

    /// Hear of all that is copied, or no longer.
    fn watch_clipboard(&self) {
        let shell = self.ivars();
        let watches = shell.app.borrow().watches_clipboard();
        let old = shell.look.take();
        if watches {
            let look = || unsafe { self.every(CLIPBOARD_LOOK, sel!(lookAtClipboard:)) };
            shell.look.replace(Some(old.unwrap_or_else(look)));
        } else if let Some(old) = old {
            old.invalidate();
        }
    }

    fn show_tray(&self, shows: bool) {
        let (shell, mtm) = (self.ivars(), self.mtm());
        let bar = NSStatusBar::systemStatusBar();
        let old = shell.tray.take();
        if !shows {
            if let Some(old) = old {
                bar.removeStatusItem(&old);
            }
            return;
        }
        let new = || {
            let item = bar.statusItemWithLength(NSVariableStatusItemLength);
            if let Some(button) = item.button(mtm) {
                // The shape of the logo, in the colour of the menu bar.
                button.setTitle(ns_string!("\u{39b}"));
                let bold = NSFont::systemFontOfSize_weight(15.0, unsafe { NSFontWeightBold });
                button.setFont(Some(&bold));
                button.setToolTip(Some(ns_string!("Apex")));
            }
            let menu = NSMenu::new(mtm);
            for (title, action) in [
                (ns_string!("Open Apex"), sel!(openApex:)),
                (ns_string!("Reload"), sel!(reload:)),
                (ns_string!("Open Config"), sel!(openConfig:)),
                (ns_string!("Quit"), sel!(quit:)),
            ] {
                if action == sel!(quit:) {
                    menu.addItem(&NSMenuItem::separatorItem(mtm));
                }
                unsafe {
                    let none = ns_string!("");
                    let row = menu.addItemWithTitle_action_keyEquivalent(title, Some(action), none);
                    row.setTarget(Some(self));
                }
            }
            item.setMenu(Some(&menu));
            item
        };
        shell.tray.replace(Some(old.unwrap_or_else(new)));
    }
}

/// The hotkey, which the system tells of whatever app is in use. This part of
/// it is older than AppKit, and the one way that needs no permission.
mod hotkey {
    use super::*;

    type Ref = *mut c_void;

    #[repr(C)]
    struct EventType {
        class: u32,
        kind: u32,
    }

    #[repr(C)]
    struct Id {
        signature: u32,
        id: u32,
    }

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn GetApplicationEventTarget() -> Ref;
        fn InstallEventHandler(
            target: Ref,
            handler: extern "C" fn(Ref, Ref, Ref) -> i32,
            count: usize,
            types: *const EventType,
            data: Ref,
            installed: *mut Ref,
        ) -> i32;
        fn RegisterEventHotKey(
            key: u32,
            modifiers: u32,
            id: Id,
            target: Ref,
            options: u32,
            registered: *mut Ref,
        ) -> i32;
        fn UnregisterEventHotKey(registered: Ref) -> i32;
    }

    /// A hotkey, for as long as this is held.
    pub struct Registered(Ref);

    impl Drop for Registered {
        fn drop(&mut self) {
            unsafe { UnregisterEventHotKey(self.0) };
        }
    }

    /// Have every press of one show or hide the window.
    pub fn listen() {
        extern "C" fn pressed(_: Ref, _: Ref, _: Ref) -> i32 {
            with_view(View::toggle);
            0
        }
        let press = EventType {
            class: u32::from_be_bytes(*b"keyb"),
            kind: 5,
        };
        unsafe {
            let target = GetApplicationEventTarget();
            InstallEventHandler(target, pressed, 1, &press, null_mut(), null_mut());
        }
    }

    /// Claim a hotkey, given as the config numbers it.
    pub fn register((modifiers, key): (u32, u32)) -> Option<Registered> {
        let own = [(0x1, 0x800), (0x2, 0x1000), (0x4, 0x200), (0x8, 0x100)];
        let own = own.iter().filter(|(theirs, _)| modifiers & theirs != 0);
        let modifiers = own.map(|(_, own)| own).sum();
        let id = Id {
            signature: u32::from_be_bytes(*b"apex"),
            id: 1,
        };
        let mut registered = null_mut();
        let error = unsafe {
            let target = GetApplicationEventTarget();
            RegisterEventHotKey(code(key)?, modifiers, id, target, 0, &mut registered)
        };
        if error != 0 {
            crate::dlog!("window: the hotkey is not to be had: {error}");
            return None;
        }
        Some(Registered(registered))
    }

    /// The code of a key here, from the one it has on Windows, which the
    /// config goes by. They are of places on the keyboard, named by what a US
    /// one has there.
    fn code(key: u32) -> Option<u32> {
        const LETTERS: [u8; 26] = [
            0x00, 0x0B, 0x08, 0x02, 0x0E, 0x03, 0x05, 0x04, 0x22, 0x26, 0x28, 0x25, 0x2E, 0x2D,
            0x1F, 0x23, 0x0C, 0x0F, 0x01, 0x11, 0x20, 0x09, 0x0D, 0x07, 0x10, 0x06,
        ];
        const DIGITS: [u8; 10] = [0x1D, 0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1A, 0x1C, 0x19];
        // F1 and on, up to the last there is.
        const FUNCTION: [u8; 20] = [
            0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F, 0x69, 0x6B,
            0x71, 0x6A, 0x40, 0x4F, 0x50, 0x5A,
        ];
        let of = |codes: &[u8], first| codes.get((key - first) as usize).copied();
        let code = match key {
            0x41..=0x5A => of(&LETTERS, 0x41)?,
            0x30..=0x39 => of(&DIGITS, 0x30)?,
            0x70..=0x87 => of(&FUNCTION, 0x70)?,
            0x20 => 0x31,
            0x1B => 0x35,
            0x09 => 0x30,
            0x0D => 0x24,
            0xC0 => 0x32,
            _ => return None,
        };
        Some(code.into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn keys_have_the_codes_of_a_mac() {
            // From HIToolbox's Events.h.
            for (windows, mac) in [
                (0x41, 0x00), // a
                (0x51, 0x0C), // q
                (0x5A, 0x06), // z
                (0x30, 0x1D), // 0
                (0x39, 0x19), // 9
                (0x70, 0x7A), // f1
                (0x83, 0x5A), // f20
                (0x20, 0x31), // space
            ] {
                assert_eq!(code(windows), Some(mac), "{windows:#x}");
            }
            assert_eq!(code(0x84), None, "f21");
            assert_eq!(code(0x01), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_systems_key_bindings_do_what_the_keys_do_elsewhere() {
        for (command, wanted) in [
            ("moveLeft:", (Key::Left, false, false)),
            ("moveWordRight:", (Key::Right, true, false)),
            ("moveWordLeftAndModifySelection:", (Key::Left, true, true)),
            (
                "moveToEndOfLineAndModifySelection:",
                (Key::End, false, true),
            ),
            ("moveToLeftEndOfLine:", (Key::Home, false, false)),
            ("insertTab:", (Key::Tab, false, false)),
            ("insertBacktab:", (Key::Tab, false, true)),
            ("cancelOperation:", (Key::Escape, false, false)),
            ("deleteWordForward:", (Key::Delete, true, false)),
        ] {
            assert_eq!(key_of(command), Some(wanted), "{command}");
        }
        assert_eq!(key_of("noop:"), None);
        assert_eq!(key_of("capitalizeWord:"), None);
    }
}
