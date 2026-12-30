//! The window on Linux: a Wayland layer surface, which the compositor puts
//! in the middle of the screen, above everything else. And the loop in which
//! all of it happens.
//!
//! Wayland leaves global hotkeys to the compositor, whose config has it run
//! `apex`. The first one stays, and `apex daemon` starts it out of sight.
//! Each one after that only connects to the first one's socket, which shows
//! or hides the window, and ends.
//!
//! The compositor has to know `wlr-layer-shell`. Of the well-known ones only
//! GNOME's does not.

use std::error::Error;
use std::fs::File;
use std::io::{self, PipeReader, PipeWriter, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::process::CommandExt;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::{self, WlBuffer},
    wl_callback::{self, WlCallback},
    wl_compositor::WlCompositor,
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::WlDataDeviceManager,
    wl_data_offer::{self, WlDataOffer},
    wl_data_source::{self, WlDataSource},
    wl_keyboard::{self, KeyState, WlKeyboard},
    wl_pointer::{self, Axis, ButtonState, WlPointer},
    wl_registry::WlRegistry,
    wl_seat::{self, Capability, WlSeat},
    wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::{self, ExtDataControlOfferV1},
};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, KeyboardInteractivity, ZwlrLayerSurfaceV1},
};
use xkbcommon::xkb::{self, Keysym, compose};

use crate::app::{App, Key, UiOutcome};
use crate::canvas::Canvas;
use crate::editor::Edit;
use crate::platform::unix::instance::Instance;
use crate::plugin::ShellCommand;
use crate::plugins::clipboard::MAX_TEXT;
use crate::scene::{Band, Font, Placement, ROW_H, WINDOW_WIDTH};

const CARET_BLINK: Duration = Duration::from_millis(530);
/// How long the keyboard has to be gone before the window follows it.
/// Another one being plugged in takes it away for a blink.
const FOCUS_GRACE: Duration = Duration::from_millis(120);
/// Longest text to paste: these are one-line fields, not a document editor.
const MAX_PASTE: usize = 4096;
/// What text on the clipboard goes by, the best first.
const TEXT_TYPES: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
/// What password managers offer beside a secret, for it not to be kept.
const SECRET: &str = "x-kde-passwordManagerHint";

/// The types that something on the clipboard comes in.
type Kinds = Mutex<Vec<String>>;

/// Written to, to have the loop look at the list again.
static WAKE: OnceLock<PipeWriter> = OnceLock::new();

/// Something the list draws from has been read anew: bring the window up to
/// date. For the background threads that did the reading.
pub fn list_changed() {
    if let Some(mut wake) = WAKE.get() {
        let _ = wake.write(&[0]);
    }
}

pub fn run(config: &crate::config::Config) -> Result<(), Box<dyn Error>> {
    let hidden = std::env::args().nth(1).as_deref() == Some("daemon");
    let dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
    let Some(instance) = Instance::first(dir.as_ref(), hidden)? else {
        return Ok(());
    };
    let listener = &instance.listener;
    listener.set_nonblocking(true)?;
    let (mut woken, waker) = io::pipe()?;
    let _ = WAKE.set(waker);
    crate::setup::ensure(config);

    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Shell>(&conn)?;
    let qh = queue.handle();
    let seat: WlSeat = globals.bind(&qh, 5..=8, ())?;
    let clipboard = globals.bind(&qh, 1..=3, ()).ok();
    let mut shell = Shell {
        app: App::new(config),
        compositor: globals.bind(&qh, 4..=6, ())?,
        shm: globals.bind(&qh, 1..=1, ())?,
        // From version 4 on, a window can have the keyboard like any other.
        layers: globals
            .bind(&qh, 4..=4, ())
            .map_err(|_| "this compositor has no wlr-layer-shell, as GNOME's does not")?,
        scaling: globals
            .bind(&qh, 1..=1, ())
            .ok()
            .zip(globals.bind(&qh, 1..=1, ()).ok()),
        cursors: globals.bind(&qh, 1..=1, ()).ok(),
        clipboard: clipboard.map(|c: WlDataDeviceManager| {
            let device = c.get_data_device(&seat, &qh, ());
            (c, device)
        }),
        // The first is the older one, but at version 1 it does not tell of each
        // text that is merely selected. KDE only has the other.
        copies: (
            globals.bind(&qh, 1..=1, ()).ok(),
            globals.bind(&qh, 1..=1, ()).ok(),
        ),
        watch: None,
        seat,
        conn: conn.clone(),
        qh,
        view: None,
        keyboard: None,
        pointer: None,
        cursor: None,
        xkb: None,
        compose: None,
        serial: 0,
        repeat_delay: Duration::from_millis(400),
        repeat_every: Some(Duration::from_millis(40)),
        repeat: None,
        blink: Instant::now(),
        unfocused: None,
        at: (0.0, 0.0),
        wheel: (0.0, 0),
        offer: None,
        arriving: Vec::new(),
        theme: None,
        quit: None,
    };
    shell.read_config(config);
    if hidden {
        // Finding the fonts takes longer than all else in a summon, so it is
        // done before the first one.
        let Ok(canvas) = Canvas::new(config.string("appearance", "font"));
        for font in Font::ALL {
            canvas.measure("Apex", font);
        }
    } else {
        shell.show();
    }

    while shell.quit.is_none() {
        queue.dispatch_pending(&mut shell)?;
        shell.on_time();
        shell.draw();
        // Errors show up when reading, below.
        let _ = conn.flush();
        let Some(reading) = conn.prepare_read() else {
            continue;
        };
        let wait = shell
            .next_time()
            .map(|t| t.saturating_duration_since(Instant::now()))
            .and_then(|t| Timespec::try_from(t).ok());
        let mut fds = vec![
            PollFd::new(&conn, PollFlags::IN),
            PollFd::new(listener, PollFlags::IN),
            PollFd::new(&woken, PollFlags::IN),
        ];
        let texts = shell.arriving.iter();
        fds.extend(texts.map(|a| PollFd::new(&a.pipe, PollFlags::IN)));
        if let Err(e) = poll(&mut fds, wait.as_ref())
            && e != rustix::io::Errno::INTR
        {
            return Err(e.into());
        }
        let ready: Vec<bool> = fds.iter().map(|fd| !fd.revents().is_empty()).collect();
        let (events, summons, news) = (ready[0], ready[1], ready[2]);
        drop(fds);

        if events {
            use wayland_client::backend::WaylandError;
            match reading.read() {
                Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {}
                // The desktop has ended, and apex with it.
                Err(WaylandError::Io(_)) => break,
                read => drop(read?),
            }
        } else {
            drop(reading);
        }
        // From the last, as one that is all there goes.
        for (i, _) in ready[3..].iter().enumerate().rev().filter(|(_, r)| **r) {
            shell.read_text(i);
        }
        if news {
            let _ = woken.read(&mut [0; 64])?;
            // While hidden there is nothing to do: showing reads it all.
            if shell.view.is_some() {
                shell.app.list_changed();
                shell.redraw();
            }
        }
        if summons {
            while listener.accept().is_ok() {
                match shell.view {
                    Some(_) => shell.hide(),
                    None => shell.show(),
                }
            }
        }
    }
    if shell.quit == Some(ShellCommand::Restart) {
        // In place of this one, whose lock goes with it, and in sight.
        return Err(std::process::Command::new(crate::setup::own_path()?)
            .exec()
            .into());
    }
    Ok(())
}

struct Shell {
    app: App,
    conn: Connection,
    qh: QueueHandle<Self>,
    compositor: WlCompositor,
    shm: WlShm,
    layers: ZwlrLayerShellV1,
    scaling: Option<(WpFractionalScaleManagerV1, WpViewporter)>,
    cursors: Option<WpCursorShapeManagerV1>,
    clipboard: Option<(WlDataDeviceManager, WlDataDevice)>,
    /// What tells of everything that is copied, and does while some plugin
    /// wants to hear of it.
    copies: (
        Option<ZwlrDataControlManagerV1>,
        Option<ExtDataControlManagerV1>,
    ),
    watch: Option<Watch>,
    seat: WlSeat,
    /// The window, while it is there.
    view: Option<View>,

    keyboard: Option<WlKeyboard>,
    pointer: Option<WlPointer>,
    cursor: Option<WpCursorShapeDeviceV1>,
    xkb: Option<xkb::State>,
    /// What dead keys make of the letters after them, once one was pressed.
    compose: Option<compose::State>,
    /// The last key or button press, which putting something on the
    /// clipboard has to name.
    serial: u32,
    repeat_delay: Duration,
    repeat_every: Option<Duration>,
    /// The key that is held down, and when it counts as pressed again.
    repeat: Option<(u32, Instant)>,
    /// When the caret goes out or comes back.
    blink: Instant,
    /// When the window goes, unless the keyboard comes back to it.
    unfocused: Option<Instant>,
    /// Where the pointer is.
    at: (f32, f32),
    /// How far it has scrolled since the last `frame` event: in DIPs, and on
    /// a wheel with notches in 120ths of one.
    wheel: (f32, i32),

    /// What is on the clipboard.
    offer: Option<WlDataOffer>,
    arriving: Vec<Arriving>,
    /// When the desktop's settings last changed, and whether it was dark.
    theme: Option<(Option<SystemTime>, bool)>,
    quit: Option<ShellCommand>,
}

/// Hears of everything that is copied, by the one protocol or the other.
enum Watch {
    Wlr(ZwlrDataControlDeviceV1),
    Ext(ExtDataControlDeviceV1),
}

/// Text from the clipboard on its way here: whoever put it there sends it in
/// its own time.
struct Arriving {
    pipe: PipeReader,
    bytes: Vec<u8>,
    /// Whether it is to be pasted. Otherwise it is what was just copied.
    paste: bool,
}

/// The window on screen.
struct View {
    surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    scaling: Option<(WpFractionalScaleV1, WpViewport)>,
    /// Its height in DIPs.
    height: u32,
    frames: Option<Frames>,
    /// Whether the compositor has answered, which has to come first.
    configured: bool,
    /// Whether it has yet to show the last frame, and wants no other so far.
    waiting: bool,
    /// What there is to draw anew.
    dirty: Option<Band>,
    /// The frame that is drawn but not shown yet, and what is new in it.
    drawn: Option<(usize, Band)>,
}

impl Drop for View {
    fn drop(&mut self) {
        if let Some((scale, viewport)) = &self.scaling {
            scale.destroy();
            viewport.destroy();
        }
        self.layer.destroy();
        self.surface.destroy();
    }
}

/// Memory for two frames, shared with the compositor: one to draw in while
/// it still reads the other.
struct Frames {
    pixels: *mut u8,
    /// Of one frame, in bytes.
    size: usize,
    width: u32,
    height: u32,
    buffers: [WlBuffer; 2],
    busy: [bool; 2],
    /// What has changed since each was drawn.
    stale: [Option<Band>; 2],
}

impl Frames {
    fn new(shm: &WlShm, qh: &QueueHandle<Shell>, width: u32, height: u32) -> io::Result<Self> {
        let size = (width * height * 4) as usize;
        let file = rustix::fs::memfd_create("apex", rustix::fs::MemfdFlags::CLOEXEC)?;
        rustix::fs::ftruncate(&file, 2 * size as u64)?;
        let access = ProtFlags::READ | ProtFlags::WRITE;
        let pixels = unsafe {
            mmap(
                std::ptr::null_mut(),
                2 * size,
                access,
                MapFlags::SHARED,
                &file,
                0,
            )?
        };
        let pool = shm.create_pool(file.as_fd(), 2 * size as i32, qh, ());
        let buffers = [0, 1].map(|i| {
            let (width, height) = (width as i32, height as i32);
            let format = wl_shm::Format::Argb8888;
            pool.create_buffer((i * size) as i32, width, height, width * 4, format, qh, i)
        });
        pool.destroy();
        Ok(Self {
            pixels: pixels.cast(),
            size,
            width,
            height,
            buffers,
            busy: [false; 2],
            stale: [Some(Band::ALL); 2],
        })
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        for buffer in &self.buffers {
            buffer.destroy();
        }
        let _ = unsafe { munmap(self.pixels.cast(), 2 * self.size) };
    }
}

/// The slice of the window that has both, if there is a first.
fn joined(a: Option<Band>, b: Band) -> Band {
    a.map_or(b, |a| Band {
        top: a.top.min(b.top),
        bottom: a.bottom.max(b.bottom),
    })
}

impl Shell {
    /// Take up what of the config is the window's.
    fn read_config(&mut self, config: &crate::config::Config) {
        // Whether there is a blur behind the window is the compositor's
        // affair, and it does not say; `backdrop` in the config decides.
        self.app.look.translucent = config.acrylic();
        self.choose_theme();
        self.watch_clipboard();
    }

    fn choose_theme(&mut self) {
        self.app.look.dark = match self.app.forced_dark {
            Some(dark) => dark,
            None => self.desktop_is_dark(),
        };
    }

    fn show(&mut self) {
        self.choose_theme();
        self.app.caret_visible = true;
        self.blink = Instant::now() + CARET_BLINK;
        self.app.summon = self.app.animate.then(Instant::now);
        self.app.refresh_on_show();

        let qh = &self.qh;
        let height = self.app.content_height() as u32;
        let surface = self.compositor.create_surface(qh, ());
        let name = "apex".to_string();
        // Above a program that fills the screen, too.
        let layer = self
            .layers
            .get_layer_surface(&surface, None, Layer::Overlay, name, qh, ());
        layer.set_size(WINDOW_WIDTH as u32, height);
        // Like any other window, so that a click elsewhere takes the keyboard
        // away. Sway up to 1.12 would take it at once, unless told not to.
        layer.set_keyboard_interactivity(match std::env::var_os("SWAYSOCK") {
            Some(_) => KeyboardInteractivity::Exclusive,
            None => KeyboardInteractivity::OnDemand,
        });
        let scaling = self.scaling.as_ref().map(|(scales, viewports)| {
            (
                scales.get_fractional_scale(&surface, qh, ()),
                viewports.get_viewport(&surface, qh, ()),
            )
        });
        surface.commit();
        self.view = Some(View {
            surface,
            layer,
            scaling,
            height,
            frames: None,
            configured: false,
            waiting: false,
            dirty: Some(Band::ALL),
            drawn: None,
        });
        // Off to the compositor now: the first frame gets drawn while it
        // answers. Errors show up when reading.
        let _ = self.conn.flush();
    }

    fn hide(&mut self) {
        self.view = None;
        self.unfocused = None;
        self.repeat = None;
        self.compose = None;
        self.arriving.retain(|a| !a.paste);
        self.app.dismissed();
    }

    fn redraw(&mut self) {
        self.redraw_band(Band::ALL);
    }

    fn redraw_band(&mut self, band: Band) {
        if let Some(view) = &mut self.view {
            view.dirty = Some(joined(view.dirty, band));
        }
    }

    /// Draw what is new, and show it once the compositor is ready for it.
    fn draw(&mut self) {
        // It wants no other frame so far, and there may be more to draw by
        // the time it does.
        if self.view.as_ref().is_none_or(|v| v.waiting) {
            return;
        }
        self.draw_frame();
        self.show_frame();
    }

    fn draw_frame(&mut self) {
        let Some(view) = &mut self.view else { return };
        let Some(changed) = view.dirty else { return };
        let pixels = |dips: f32| (dips * self.app.dpi / 96.0).round() as u32;
        let (width, height) = (pixels(WINDOW_WIDTH), pixels(view.height as f32));
        if view
            .frames
            .as_ref()
            .is_none_or(|f| (f.width, f.height) != (width, height))
        {
            view.frames = Frames::new(&self.shm, &self.qh, width, height)
                .inspect_err(|e| crate::dlog!("window: no memory for frames: {e}"))
                .ok();
        }
        let Some(frames) = &mut view.frames else {
            return;
        };
        // Both in use: the one that is given back gets drawn in.
        let Some(free) = frames.busy.iter().position(|busy| !busy) else {
            return;
        };
        if self.app.ensure_renderer().is_none() {
            return;
        }
        let place = Placement {
            width,
            height,
            dpi: self.app.dpi,
            opacity: self.app.opacity(),
        };
        // The frame borrows the whole App, so the renderer leaves it while
        // it draws.
        let Some(mut renderer) = self.app.renderer.take() else {
            return;
        };
        for stale in &mut frames.stale {
            *stale = Some(joined(*stale, changed));
        }
        let stale = frames.stale[free].take().unwrap_or(changed);
        renderer.canvas.pixels = unsafe { frames.pixels.add(free * frames.size) };
        renderer.draw(&self.app.frame(), &place, stale);
        self.app.renderer = Some(renderer);
        view.drawn = Some((free, joined(view.drawn.map(|d| d.1), changed)));
        view.dirty = self.app.summon.map(|_| Band::ALL);
    }

    fn show_frame(&mut self) {
        let Some(view) = &mut self.view else { return };
        let Some(frames) = view.frames.as_mut().filter(|_| view.configured) else {
            return;
        };
        let Some((index, new)) = view.drawn.take() else {
            return;
        };
        frames.busy[index] = true;
        if let Some((_, viewport)) = &view.scaling {
            viewport.set_destination(WINDOW_WIDTH as i32, view.height as i32);
        }
        view.surface.attach(Some(&frames.buffers[index]), 0, 0);
        let scale = self.app.dpi / 96.0;
        let top = (new.top * scale).floor() as i32;
        let bottom = (new.bottom * scale).ceil().min(frames.height as f32) as i32;
        view.surface
            .damage_buffer(0, top, frames.width as i32, bottom - top);
        view.surface.frame(&self.qh, ());
        view.surface.commit();
        view.waiting = true;
    }

    /// When something is due next that no event announces.
    fn next_time(&self) -> Option<Instant> {
        self.view.as_ref()?;
        let repeat = self.repeat.map(|(_, at)| at);
        [Some(self.blink), repeat, self.unfocused]
            .into_iter()
            .flatten()
            .min()
    }

    fn on_time(&mut self) {
        let now = Instant::now();
        if self.unfocused.is_some_and(|at| at <= now) {
            self.hide();
        }
        if self.view.is_none() {
            return;
        }
        if let Some((code, at)) = self.repeat
            && at <= now
        {
            self.repeat = self.repeat_every.map(|every| (code, now + every));
            self.press(code);
        }
        if self.blink <= now {
            self.blink = now + CARET_BLINK;
            self.app.caret_visible = !self.app.caret_visible;
            if let Some(band) = self.app.caret_band() {
                self.redraw_band(band);
            }
        }
    }

    /// Whether the desktop is set to dark. Asking takes a while, so it is
    /// only done after its settings have changed.
    fn desktop_is_dark(&mut self) -> bool {
        let changed = crate::config::config_path()
            .and_then(|p| Some(p.ancestors().nth(2)?.join("dconf/user")))
            .and_then(|p| std::fs::metadata(p).ok()?.modified().ok());
        if let Some((at, dark)) = self.theme
            && at == changed
        {
            return dark;
        }
        // "default" is what a light desktop calls itself.
        let dark = crate::setup::desktop_setting("color-scheme")
            .is_none_or(|s| !s.contains("light") && !s.contains("default"));
        self.theme = Some((changed, dark));
        dark
    }

    /// Finish what a key or a click began.
    fn settle(&mut self, outcome: UiOutcome) {
        match outcome {
            UiOutcome::Hide => return self.hide(),
            UiOutcome::Shell(command @ (ShellCommand::Quit | ShellCommand::Restart)) => {
                self.quit = Some(command);
            }
            UiOutcome::Copy(text) => self.copy(text),
            UiOutcome::Take(text) => {
                self.copy(text);
                return self.hide();
            }
            UiOutcome::Shell(ShellCommand::Settings) => {
                self.read_config(&crate::config::Config::load());
            }
            UiOutcome::Paste => self.paste(),
            UiOutcome::Stay | UiOutcome::Shell(_) => {}
        }
        // The caret shows while typing, rather than blink off in the middle.
        self.app.caret_visible = true;
        self.blink = Instant::now() + CARET_BLINK;
        self.redraw();
    }

    // ---- keyboard --------------------------------------------------------

    /// A key went down, or is held down.
    fn press(&mut self, code: u32) {
        let Some(xkb) = &self.xkb else { return };
        let held = |name| xkb.mod_name_is_active(name, xkb::STATE_MODS_EFFECTIVE);
        let (ctrl, shift) = (held(xkb::MOD_NAME_CTRL), held(xkb::MOD_NAME_SHIFT));
        // AltGr is neither of these: `@` is AltGr+Q in Germany.
        let command = held(xkb::MOD_NAME_ALT) || held(xkb::MOD_NAME_LOGO);
        let symbol = xkb.key_get_one_sym(code.into());
        let key = match symbol {
            Keysym::Escape => Key::Escape,
            Keysym::Return | Keysym::KP_Enter => Key::Enter,
            Keysym::Tab | Keysym::ISO_Left_Tab => Key::Tab,
            Keysym::Up | Keysym::KP_Up => Key::Up,
            Keysym::Down | Keysym::KP_Down => Key::Down,
            Keysym::Page_Up | Keysym::KP_Page_Up => Key::PageUp,
            Keysym::Page_Down | Keysym::KP_Page_Down => Key::PageDown,
            Keysym::Left | Keysym::KP_Left => Key::Left,
            Keysym::Right | Keysym::KP_Right => Key::Right,
            Keysym::Home | Keysym::KP_Home => Key::Home,
            Keysym::End | Keysym::KP_End => Key::End,
            Keysym::Delete | Keysym::KP_Delete => Key::Delete,
            Keysym::Insert | Keysym::KP_Insert => Key::Insert,
            Keysym::BackSpace => {
                self.app.edit(Edit::Backspace { word: ctrl });
                return self.settle(UiOutcome::Stay);
            }
            _ if ctrl && !command => {
                // While typing in another alphabet, the letter the key has in
                // the first of the layouts with one.
                let keymap = xkb.get_keymap();
                let layouts = 0..keymap.num_layouts_for_key(code.into());
                let letter = std::iter::once(&symbol)
                    .chain(layouts.flat_map(|l| keymap.key_get_syms_by_level(code.into(), l, 0)))
                    .filter_map(|s| s.key_char())
                    .find(char::is_ascii_alphabetic);
                match letter {
                    Some(c) => Key::Ctrl(c.to_ascii_lowercase()),
                    None => return,
                }
            }
            _ if ctrl || command => return,
            _ => {
                let plain = xkb.key_get_utf8(code.into());
                let text = self.composed(symbol).unwrap_or(plain);
                for unit in text.encode_utf16().filter(|u| *u >= 0x20 && *u != 0x7F) {
                    self.app.edit(Edit::Char(unit));
                }
                return self.settle(UiOutcome::Stay);
            }
        };
        let outcome = self.app.key(key, ctrl, shift);
        self.settle(outcome);
    }

    /// What a key types when it is part of a sequence that began with a dead
    /// key, `´` and `e` making `é`; nothing until the sequence is complete.
    /// `None` when it is in no such sequence.
    fn composed(&mut self, symbol: Keysym) -> Option<String> {
        let dead = Keysym::dead_grave.raw()..=Keysym::dead_greek.raw();
        // Only now, as reading the table of all sequences takes a while.
        if self.compose.is_none() && (dead.contains(&symbol.raw()) || symbol == Keysym::Multi_key) {
            let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
                .into_iter()
                .find_map(|name| std::env::var_os(name).filter(|v| !v.is_empty()));
            let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
            let table = compose::Table::new_from_locale(
                &context,
                &locale.unwrap_or("C".into()),
                compose::COMPILE_NO_FLAGS,
            );
            self.compose = Some(compose::State::new(&table.ok()?, compose::STATE_NO_FLAGS));
        }
        let compose = self.compose.as_mut()?;
        // Shift and the like are no part of a sequence, nor do they end one.
        if let compose::FeedResult::Ignored = compose.feed(symbol) {
            return None;
        }
        match compose.status() {
            compose::Status::Nothing => None,
            compose::Status::Composing => Some(String::new()),
            compose::Status::Composed => compose.utf8(),
            compose::Status::Cancelled => Some(String::new()),
        }
    }

    // ---- clipboard -------------------------------------------------------

    fn copy(&self, text: String) {
        let Some((manager, device)) = &self.clipboard else {
            return;
        };
        let source = manager.create_data_source(&self.qh, text.into());
        for kind in TEXT_TYPES {
            source.offer(kind.to_string());
        }
        device.set_selection(Some(&source), self.serial);
    }

    fn paste(&mut self) {
        let Some(offer) = &self.offer else { return };
        let Some(kind) = first_of(&TEXT_TYPES, offer.data()) else {
            return;
        };
        if let Ok((pipe, writer)) = io::pipe() {
            offer.receive(kind.to_string(), writer.as_fd());
            self.expect_text(pipe, true);
        }
    }

    /// Hear of all that is copied, or no longer.
    fn watch_clipboard(&mut self) {
        let (seat, qh) = (&self.seat, &self.qh);
        self.watch = match (self.watch.take(), &self.copies) {
            (watch, _) if !self.app.watches_clipboard() => {
                match watch {
                    Some(Watch::Wlr(device)) => device.destroy(),
                    Some(Watch::Ext(device)) => device.destroy(),
                    None => {}
                }
                None
            }
            (None, (Some(m), _)) => Some(Watch::Wlr(m.get_data_device(seat, qh, ()))),
            (None, (_, Some(m))) => Some(Watch::Ext(m.get_data_device(seat, qh, ()))),
            (watch, _) => watch,
        };
    }

    /// Something was copied: ask for it, if it is text and no secret.
    fn copied(&mut self, kinds: Option<&Kinds>, receive: impl FnOnce(String, BorrowedFd)) {
        if first_of(&[SECRET], kinds).is_some() {
            return;
        }
        let Some(kind) = first_of(&TEXT_TYPES, kinds) else {
            return;
        };
        if let Ok((pipe, writer)) = io::pipe() {
            receive(kind.to_string(), writer.as_fd());
            self.expect_text(pipe, false);
        }
    }

    /// Only the last of its kind counts.
    fn expect_text(&mut self, pipe: PipeReader, paste: bool) {
        self.arriving.retain(|a| a.paste != paste);
        self.arriving.push(Arriving {
            pipe,
            bytes: Vec::new(),
            paste,
        });
    }

    /// Take in what has arrived of a text, and use it once that is all.
    fn read_text(&mut self, index: usize) {
        let Arriving { pipe, bytes, paste } = &mut self.arriving[index];
        let most = if *paste { MAX_PASTE * 4 } else { MAX_TEXT };
        let mut chunk = [0; 4096];
        if bytes.len() <= most
            && let Ok(n @ 1..) = pipe.read(&mut chunk)
        {
            bytes.extend_from_slice(&chunk[..n]);
            return;
        }
        let Arriving { bytes, paste, .. } = self.arriving.remove(index);
        let text = String::from_utf8_lossy(&bytes);
        if !paste {
            return self.app.copied(&text);
        }
        // Control characters go rather than turn into spaces: the common case
        // is a link copied with a line break after it.
        let text: String = text
            .chars()
            .take(MAX_PASTE)
            .filter(|c| !c.is_control())
            .collect();
        self.app.edit(Edit::Text(&text));
        self.settle(UiOutcome::Stay);
    }
}

/// The first of these types that something on the clipboard comes in.
fn first_of(types: &[&'static str], offered: Option<&Kinds>) -> Option<&'static str> {
    let offered = offered?.lock().unwrap_or_else(|e| e.into_inner());
    let is_offered = |kind: &&&str| offered.iter().any(|k| k == **kind);
    types.iter().find(is_offered).copied()
}

// ---- events ---------------------------------------------------------------

impl Dispatch<ZwlrLayerSurfaceV1, ()> for Shell {
    fn event(
        shell: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                layer.ack_configure(serial);
                if let Some(view) = &mut shell.view {
                    // Any but the first wants to see that it was heard.
                    if view.configured {
                        view.dirty = Some(Band::ALL);
                    }
                    view.configured = true;
                }
            }
            // Its screen is gone.
            zwlr_layer_surface_v1::Event::Closed => shell.hide(),
            _ => {}
        }
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for Shell {
    fn event(
        shell: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            // In 120ths. Kept for the next summon, which then need not begin
            // at the wrong one.
            let dpi = 96.0 * scale as f32 / 120.0;
            if dpi != shell.app.dpi {
                shell.app.dpi = dpi;
                shell.redraw();
            }
        }
    }
}

/// The last frame is on screen.
impl Dispatch<WlCallback, ()> for Shell {
    fn event(
        shell: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let (wl_callback::Event::Done { .. }, Some(view)) = (event, &mut shell.view) {
            view.waiting = false;
        }
    }
}

impl Dispatch<WlBuffer, usize> for Shell {
    fn event(
        shell: &mut Self,
        _: &WlBuffer,
        event: wl_buffer::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event
            && let Some(frames) = shell.view.as_mut().and_then(|v| v.frames.as_mut())
        {
            frames.busy[*index] = false;
        }
    }
}

impl Dispatch<WlSeat, ()> for Shell {
    fn event(
        shell: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(has),
        } = event
        else {
            return;
        };
        if !has.contains(Capability::Keyboard) {
            if let Some(keyboard) = shell.keyboard.take() {
                keyboard.release();
            }
        } else if shell.keyboard.is_none() {
            shell.keyboard = Some(seat.get_keyboard(qh, ()));
        }
        if !has.contains(Capability::Pointer) {
            if let Some(cursor) = shell.cursor.take() {
                cursor.destroy();
            }
            if let Some(pointer) = shell.pointer.take() {
                pointer.release();
            }
        } else if shell.pointer.is_none() {
            let pointer = seat.get_pointer(qh, ());
            shell.cursor = shell
                .cursors
                .as_ref()
                .map(|cursors| cursors.get_pointer(&pointer, qh, ()));
            shell.pointer = Some(pointer);
        }
    }
}

impl Dispatch<WlKeyboard, ()> for Shell {
    fn event(
        shell: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Keymap { fd, size, .. } => {
                let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                let keymap = unsafe {
                    xkb::Keymap::new_from_fd(
                        &context,
                        fd,
                        size as usize,
                        xkb::KEYMAP_FORMAT_TEXT_V1,
                        xkb::KEYMAP_COMPILE_NO_FLAGS,
                    )
                };
                if let Ok(Some(keymap)) = keymap {
                    shell.xkb = Some(xkb::State::new(&keymap));
                }
            }
            wl_keyboard::Event::Enter { .. } => shell.unfocused = None,
            wl_keyboard::Event::Leave { surface, .. } => {
                shell.repeat = None;
                // It also leaves a window that is gone already, by when the
                // next one may be there.
                if shell.view.as_ref().is_some_and(|v| v.surface == surface) {
                    shell.unfocused = Some(Instant::now() + FOCUS_GRACE);
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let Some(xkb) = &mut shell.xkb {
                    xkb.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                }
            }
            wl_keyboard::Event::Key {
                serial, key, state, ..
            } => {
                // Eight apart, for reasons of X11's.
                let code = key + 8;
                if state == WEnum::Value(KeyState::Pressed) {
                    shell.serial = serial;
                    let repeats = shell
                        .xkb
                        .as_ref()
                        .is_some_and(|x| x.get_keymap().key_repeats(code.into()));
                    if repeats && shell.repeat_every.is_some() {
                        shell.repeat = Some((code, Instant::now() + shell.repeat_delay));
                    }
                    if shell.view.is_some() {
                        shell.press(code);
                    }
                } else if shell.repeat.is_some_and(|(held, _)| held == code) {
                    shell.repeat = None;
                }
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                shell.repeat_delay = Duration::from_millis(delay.max(0) as u64);
                shell.repeat_every = Duration::from_secs(1).checked_div(rate.max(0) as u32);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for Shell {
    fn event(
        shell: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        /// `BTN_LEFT` in `linux/input-event-codes.h`
        const LEFT: u32 = 0x110;
        if shell.view.is_none() {
            return;
        }
        if let wl_pointer::Event::Enter { serial, .. } = event
            && let Some(cursor) = &shell.cursor
        {
            cursor.set_shape(serial, Shape::Default);
        }
        match event {
            wl_pointer::Event::Enter {
                surface_x: x,
                surface_y: y,
                ..
            }
            | wl_pointer::Event::Motion {
                surface_x: x,
                surface_y: y,
                ..
            } => {
                shell.at = (x as f32, y as f32);
                if shell.app.pointer_moved(shell.at.0, shell.at.1) {
                    shell.redraw();
                }
            }
            wl_pointer::Event::Button {
                serial,
                button: LEFT,
                state,
                ..
            } => {
                shell.serial = serial;
                let (x, y) = shell.at;
                if state == WEnum::Value(ButtonState::Pressed) {
                    if shell.app.pointer_pressed(x, y) {
                        shell.redraw();
                    }
                } else {
                    let shift = shell.xkb.as_ref().is_some_and(|x| {
                        x.mod_name_is_active(xkb::MOD_NAME_SHIFT, xkb::STATE_MODS_EFFECTIVE)
                    });
                    let outcome = shell.app.pointer_released(x, y, shift);
                    shell.settle(outcome);
                }
            }
            wl_pointer::Event::Axis {
                axis: WEnum::Value(Axis::VerticalScroll),
                value,
                ..
            } => shell.wheel.0 += value as f32,
            // Newer compositors send the second of these, older ones the first.
            wl_pointer::Event::AxisDiscrete {
                axis: WEnum::Value(Axis::VerticalScroll),
                discrete,
            } => shell.wheel.1 += discrete * 120,
            wl_pointer::Event::AxisValue120 {
                axis: WEnum::Value(Axis::VerticalScroll),
                value120,
            } => shell.wheel.1 += value120,
            wl_pointer::Event::Frame => {
                // Three rows to a notch. A touchpad has none and says how far
                // the finger went. Firefox takes that times 4 and Chrome times
                // 12, so for them people have the compositor slow it down.
                let down = match std::mem::take(&mut shell.wheel) {
                    (dips, 0) => dips * 5.0,
                    (_, notches) => notches as f32 / 120.0 * ROW_H * 3.0,
                };
                if down != 0.0 && shell.app.scroll_by(-down) {
                    shell.redraw();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for Shell {
    fn event(
        shell: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_device::Event::Selection { id } = event
            && let Some(old) = std::mem::replace(&mut shell.offer, id)
        {
            old.destroy();
        }
    }

    event_created_child!(Shell, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, Mutex::default()),
    ]);
}

impl Dispatch<WlDataOffer, Kinds> for Shell {
    fn event(
        _: &mut Self,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        kinds: &Kinds,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            let mut kinds = kinds.lock().unwrap_or_else(|e| e.into_inner());
            kinds.push(mime_type);
        }
    }
}

/// The two protocols that tell of what is copied differ only in their names.
macro_rules! hear_of_copies {
    ($device:ident in $devices:ident, $offer:ident in $offers:ident) => {
        impl Dispatch<$device, ()> for Shell {
            fn event(
                shell: &mut Self,
                _: &$device,
                event: $devices::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    $devices::Event::Selection { id: Some(offer) } => {
                        shell.copied(offer.data(), |kind, to| offer.receive(kind, to));
                        offer.destroy();
                    }
                    // Only selected, not copied.
                    $devices::Event::PrimarySelection { id: Some(offer) } => offer.destroy(),
                    $devices::Event::Finished => shell.watch = None,
                    _ => {}
                }
            }

            event_created_child!(Shell, $device, [
                $devices::EVT_DATA_OFFER_OPCODE => ($offer, Mutex::default()),
            ]);
        }

        impl Dispatch<$offer, Kinds> for Shell {
            fn event(
                _: &mut Self,
                _: &$offer,
                event: $offers::Event,
                kinds: &Kinds,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                if let $offers::Event::Offer { mime_type } = event {
                    let mut kinds = kinds.lock().unwrap_or_else(|e| e.into_inner());
                    kinds.push(mime_type);
                }
            }
        }
    };
}

hear_of_copies!(
    ZwlrDataControlDeviceV1 in zwlr_data_control_device_v1,
    ZwlrDataControlOfferV1 in zwlr_data_control_offer_v1
);
hear_of_copies!(
    ExtDataControlDeviceV1 in ext_data_control_device_v1,
    ExtDataControlOfferV1 in ext_data_control_offer_v1
);

/// Text that was copied from here, which is asked for when it is pasted.
impl Dispatch<WlDataSource, Arc<str>> for Shell {
    fn event(
        _: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        text: &Arc<str>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            // On the side: a pipe holds only so much, and whoever reads it may
            // be slow, or be apex itself, which has to get back to reading.
            wl_data_source::Event::Send { fd, .. } => {
                let text = text.clone();
                std::thread::spawn(move || File::from(fd).write_all(text.as_bytes()));
            }
            // Something else was copied since.
            wl_data_source::Event::Cancelled => source.destroy(),
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Shell {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Shell: ignore WlCompositor);
delegate_noop!(Shell: ignore WlShm);
delegate_noop!(Shell: ignore WlShmPool);
delegate_noop!(Shell: ignore WlSurface);
delegate_noop!(Shell: ignore WlDataDeviceManager);
delegate_noop!(Shell: ignore ZwlrDataControlManagerV1);
delegate_noop!(Shell: ignore ExtDataControlManagerV1);
delegate_noop!(Shell: ignore ZwlrLayerShellV1);
delegate_noop!(Shell: ignore WpFractionalScaleManagerV1);
delegate_noop!(Shell: ignore WpViewporter);
delegate_noop!(Shell: ignore WpViewport);
delegate_noop!(Shell: ignore WpCursorShapeManagerV1);
delegate_noop!(Shell: ignore WpCursorShapeDeviceV1);
