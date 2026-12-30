//! Window creation, global hotkey, input routing, and the message loop.
//!
//! The global hotkey uses a low-level keyboard hook (WH_KEYBOARD_LL) rather
//! than RegisterHotKey: the hook sees the combo before the shell does, which
//! lets Apex claim system-reserved combos like Ctrl+Esc (Start menu) exactly
//! the way Raycast does - and it can never fail with "hotkey already
//! registered".
//!
//! The hook runs on its own thread whose only job is to host it. A
//! `WH_KEYBOARD_LL` proc must return within `LowLevelHooksTimeout` (capped
//! at 1s), or Windows silently drops that event and passes the chord
//! through to the shell - so a hook sharing the UI thread misses summons
//! whenever the UI thread is mid-render, mid-launch, or broadcasting a
//! setting change. A dedicated thread never stalls, so the chord is never
//! missed. It only posts to the window; all the work stays on the UI thread.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering::Relaxed};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
    RemoveClipboardFormatListener, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{AttachThreadInput, CreateMutexW, GetCurrentThreadId};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{
    AppVisibility, IAppVisibility, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::app::{App, Key, UiOutcome};
use crate::editor::Edit;
use crate::plugin::ShellCommand;
use crate::plugins::clipboard::MAX_TEXT;
use crate::scene;

const CARET_TIMER_ID: usize = 1;
const CARET_BLINK_MS: u32 = 530;
/// Drives the summon animation; fires as fast as USER timers go (~10ms).
const ANIM_TIMER_ID: usize = 2;
const HOTKEY_ID: i32 = 1;

/// Posted by the keyboard hook when the hotkey combo fires.
const WM_APP_TOGGLE: u32 = WM_APP + 1;
/// Posted by either hook when the user interacts outside the window.
const WM_APP_DISMISS: u32 = WM_APP + 2;
/// Tray icon callback; the mouse event arrives in lparam.
const WM_APP_TRAY: u32 = WM_APP + 3;
/// Posted by [`list_changed`].
const WM_APP_LIST: u32 = WM_APP + 4;

const TRAY_UID: u32 = 1;
// Tray menu command ids.
const IDM_OPEN: usize = 1;
const IDM_RELOAD: usize = 2;
const IDM_CONFIG: usize = 3;
const IDM_QUIT: usize = 4;

// Hook state (the hook procs are free functions, so this lives in statics).
static HOOK_HWND: AtomicIsize = AtomicIsize::new(0);
static HOOK_MODS: AtomicU32 = AtomicU32::new(0);
static HOOK_VK: AtomicU32 = AtomicU32::new(0);
/// Suppresses autorepeat while the hotkey chord is held.
static HOOK_HELD: AtomicBool = AtomicBool::new(false);
/// Window is currently shown (intent, set the instant `show` begins its
/// work - not a promise that focus has landed yet).
static VISIBLE: AtomicBool = AtomicBool::new(false);
/// Held for the duration of `show`/`hide` so a `WM_ACTIVATE` delivered
/// synchronously from inside a foreground call can't re-enter and hide the
/// window mid-show (or re-hide mid-hide).
static BUSY: AtomicBool = AtomicBool::new(false);
/// `GetTickCount64` value before which automatic dismissals are ignored.
/// Set just after a summon: focus is grabbed a few ms into `show`, and until
/// it lands a keystroke or activation bounce would otherwise dismiss the
/// window the user just opened (and wipe what they typed). The explicit
/// toggle chord is exempt - closing on purpose should be instant.
static GUARD_UNTIL: AtomicU64 = AtomicU64::new(0);
/// How long that guard lasts. Comfortably longer than the ~50ms it takes to
/// show and win foreground, short enough to never swallow a real dismissal.
const GUARD_MS: u64 = 250;
/// `GetTickCount64` value before which toggle requests (hook chord, hotkey
/// fallback) are ignored. Set while apex closes the Start menu by sending it
/// Escape: with Ctrl still held from the summon chord that keystroke is
/// Ctrl+Esc, which for a default-chord user is apex's own toggle.
static SUPPRESS_TOGGLE_UNTIL: AtomicU64 = AtomicU64::new(0);
/// Mouse hook handle; installed only while the window is visible.
static MOUSE_HOOK: AtomicIsize = AtomicIsize::new(0);
/// Single-instance mutex, kept so Restart can release it before relaunching.
static INSTANCE_MUTEX: AtomicIsize = AtomicIsize::new(0);
/// Thread id of the keyboard-hook thread, so shutdown can post it WM_QUIT.
static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);
/// Embedded app icon, reused for the tray.
static APP_ICON: AtomicIsize = AtomicIsize::new(0);
/// Whether the tray icon is currently registered.
static TRAY_SHOWN: AtomicBool = AtomicBool::new(false);

/// Something the list draws from has been read anew: bring the window up to
/// date. For the background threads that did the reading.
pub fn list_changed() {
    let hwnd = HWND(HOOK_HWND.load(Relaxed) as *mut core::ffi::c_void);
    if !hwnd.is_invalid() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_LIST, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn run(config: &crate::config::Config) -> Result<()> {
    unsafe {
        // Single instance: bail silently if apex is already running. A dev
        // build (APEX_NO_MANIFEST, see build.rs) takes a different name so it
        // can run beside the installed apex for local UI testing - the
        // installed one is elevated and cannot be stopped from a normal shell.
        let name = if option_env!("APEX_NO_MANIFEST").is_some() {
            w!("Local\\apex-launcher-mutex-dev")
        } else {
            w!("Local\\apex-launcher-mutex")
        };
        let mutex = CreateMutexW(None, true, name)?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        INSTANCE_MUTEX.store(mutex.0 as isize, Relaxed);

        // Shell launches (shell:AppsFolder) want COM on the calling thread.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);

        // Start menu entry + run-at-login, per config.
        crate::setup::ensure(config);

        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class_name = w!("ApexWindow");

        // Embedded app icon (id 1, from build.rs / assets/apex.ico).
        // MAKEINTRESOURCE(1): the integer *is* the "pointer".
        let icon = LoadImageW(
            Some(instance),
            PCWSTR(std::ptr::without_provenance(1)),
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE,
        )
        .map(|h| HICON(h.0))
        .unwrap_or_default();
        APP_ICON.store(icon.0 as isize, Relaxed);

        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class_name,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(Error::from_thread());
        }

        // WS_EX_TOOLWINDOW keeps apex out of the taskbar and Alt+Tab.
        // WS_CAPTION is there only so DWM will put its live backdrop behind
        // the window (see `setup_frame`): no frame is ever laid out.
        // Deliberately not WS_EX_LAYERED - see the backdrop section.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class_name,
            w!("Apex"),
            WS_POPUP | WS_CAPTION,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;

        // Windows 11 rounded corners; harmless no-op on Windows 10.
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const core::ffi::c_void,
            size_of_val(&corner) as u32,
        );
        // Attach application state to the window.
        let app = Box::new(App::new(config));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(app) as isize);
        read_config(hwnd, config);

        // Global hotkey via low-level keyboard hook, on its own thread so it
        // can never miss the chord (see module docs).
        HOOK_HWND.store(hwnd.0 as isize, Relaxed);
        let hook_thread = spawn_hook_thread();
        crate::dlog!("hooks installed, entering message loop");

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID);
        // Wake the hook thread out of GetMessage so it unhooks and exits.
        let hook_tid = HOOK_THREAD.swap(0, Relaxed);
        if hook_tid != 0 {
            let _ = PostThreadMessageW(hook_tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        let _ = hook_thread.join();
        let mouse = MOUSE_HOOK.swap(0, Relaxed);
        if mouse != 0 {
            let _ = UnhookWindowsHookEx(HHOOK(mouse as *mut core::ffi::c_void));
        }
        Ok(())
    }
}

/// Take up what of the config is the window's: at the start, and again each
/// time it was read anew.
unsafe fn read_config(hwnd: HWND, config: &crate::config::Config) {
    unsafe {
        let Some(app) = app_mut(hwnd) else { return };
        app.look.dark = app.forced_dark.unwrap_or_else(|| !system_light_theme());
        // Theme first: the backdrop's material is chosen by it.
        set_dark_mode(hwnd, app.look.dark);
        // Frame attributes and, if configured, the live backdrop - one
        // ordered sequence (see `setup_frame`). If the system can't provide
        // a backdrop, the renderer paints solid.
        let watch = app.watches_clipboard();
        let live = setup_frame(hwnd, config.acrylic());
        if let Some(app) = app_mut(hwnd) {
            app.look.translucent = live;
        }

        if config.general_flag("tray_icon", true) {
            add_tray(hwnd);
        } else {
            remove_tray(hwnd);
        }

        let (mods, key) = config.hotkey;
        HOOK_MODS.store(mods, Relaxed);
        HOOK_VK.store(key, Relaxed);
        // Belt-and-suspenders: UIPI skips our hook while an elevated window
        // (e.g. Task Manager) has focus, but registered hotkeys still fire.
        // In the normal case the hook swallows the chord before hotkey
        // matching runs, so both never fire together. Non-fatal if taken.
        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID);
        let mods = HOT_KEY_MODIFIERS(mods) | MOD_NOREPEAT;
        if RegisterHotKey(Some(hwnd), HOTKEY_ID, mods, key).is_err() {
            crate::dlog!("RegisterHotKey fallback unavailable (combo in use elsewhere)");
        }

        // Asked for twice, it would tell twice.
        let _ = RemoveClipboardFormatListener(hwnd);
        if watch {
            let _ = AddClipboardFormatListener(hwnd);
        }
    }
}

/// Host the low-level keyboard hook on a thread that does nothing else, so
/// its proc always returns well within `LowLevelHooksTimeout` and Windows
/// never drops the chord. The proc only reads the `HOOK_*` statics and posts
/// to the window, so no state has to cross the thread boundary here.
fn spawn_hook_thread() -> std::thread::JoinHandle<()> {
    std::thread::spawn(|| unsafe {
        HOOK_THREAD.store(GetCurrentThreadId(), Relaxed);
        let hook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), None, 0) {
            Ok(h) => h,
            Err(e) => {
                crate::dlog!("keyboard hook install failed: {e}");
                return;
            }
        };
        crate::dlog!("keyboard hook installed on its own thread");
        // No windows live on this thread, so nothing needs dispatching; the
        // loop exists only to keep the queue pumped and to catch the WM_QUIT
        // posted at shutdown.
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
        let _ = UnhookWindowsHookEx(hook);
    })
}

// --- Live backdrop ---------------------------------------------------------
//
// The frosted background is the compositor's, not ours, and it is live: DWM
// re-samples whatever is behind the window every frame, so a video, another
// window or a workspace switch behind apex blurs through as it happens.
//
// It is the documented Windows 11 system backdrop (DWMWA_SYSTEMBACKDROP_TYPE,
// the material Flow Launcher and PowerToys use) on an ordinary, non-layered
// window. Three things make that work which are easy to get wrong - each
// cost an earlier attempt:
//  * DWM silently ignores the attribute on a frameless WS_POPUP. The window
//    carries WS_CAPTION purely so DWM treats it as framed; WM_NCCALCSIZE
//    returns 0 so no frame is laid out, and WM_NCHITTEST answers HTCLIENT
//    everywhere so nothing behaves like a caption.
//  * DWM flattens the material to a solid tint on a window it considers
//    inactive, and some show paths reset that state: WM_NCACTIVATE is always
//    answered as "active", and re-asserted after every show.
//  * A normal window can't be painted while hidden, and DWM composes a new
//    window before its first paint: show() cloaks, shows, paints, uncloaks.
// The window's own pixels are a premultiplied DIB copied in with BitBlt; DWM
// honours their alpha because the frame is extended over the whole client
// area (and, on 26100+, DWMWA_REDIRECTIONBITMAP_ALPHA says so explicitly).
// A layered window (UpdateLayeredWindow) is deliberately NOT used: the
// undocumented accent policy over one only refreshed its blur when we
// repainted, which read as a frozen snapshot.
//
// Windows before 22621 has no system backdrop; there the accent policy's
// plain blur is used, and if that is unavailable too the window paints
// itself solid.

/// `DWMWA_REDIRECTIONBITMAP_ALPHA` (Windows 11 26100+): the window's
/// redirection bitmap carries premultiplied alpha. Not in `windows` 0.62.
const DWMWA_REDIRECTIONBITMAP_ALPHA: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(39);

unsafe fn dwm_set<T>(hwnd: HWND, attr: DWMWINDOWATTRIBUTE, value: &T) -> bool {
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attr,
            value as *const T as *const core::ffi::c_void,
            size_of::<T>() as u32,
        )
        .is_ok()
    }
}

/// Pick the backdrop's dark or light material. Set before the backdrop
/// type, and again whenever the theme changes.
unsafe fn set_dark_mode(hwnd: HWND, dark: bool) {
    unsafe {
        dwm_set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &BOOL(dark as i32));
    }
}

/// Set up the window's frame for DWM, and ask for the live backdrop when
/// `acrylic` is on. Returns whether a live blur is in place; when false the
/// renderer paints a solid background.
///
/// ORDER MATTERS. The glass (frame extended into the whole client area,
/// alpha honoured) must be established before anything triggers a frame
/// change: a `SWP_FRAMECHANGED` issued earlier - even a harmless-looking one
/// after only setting the border colour - left the compositor with an
/// opaque, non-glass frame and the backdrop never showed, reading as a
/// solid window. That regression shipped once; this function is one
/// sequence so it cannot be split that way again.
unsafe fn setup_frame(hwnd: HWND, acrylic: bool) -> bool {
    unsafe {
        if acrylic {
            // Sheet of glass: the whole client area counts as frame, so DWM
            // composes our pixels with their alpha instead of as opaque.
            let glass = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &glass);
            dwm_set(hwnd, DWMWA_REDIRECTIONBITMAP_ALPHA, &BOOL(1));
        }
        // Neutralise the WS_CAPTION the window carries for DWM's sake: no
        // border, no caption colour, no DWM show/hide fade. Applied whether
        // or not there is a backdrop - the style is there either way.
        dwm_set(hwnd, DWMWA_BORDER_COLOR, &DWMWA_COLOR_NONE);
        dwm_set(hwnd, DWMWA_CAPTION_COLOR, &DWMWA_COLOR_NONE);
        dwm_set(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &BOOL(1));
        let backdrop = if acrylic {
            DWMSBT_TRANSIENTWINDOW
        } else {
            DWMSBT_NONE
        };
        let set = dwm_set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop);
        let live = acrylic && (set || set_accent_blur(hwnd));
        // Only now: one frame change so DWM applies all of the above.
        frame_changed(hwnd);
        live
    }
}

/// DWM applies attribute changes lazily to a window whose size did not
/// change; a no-op frame change makes it take them now.
unsafe fn frame_changed(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// Tell DWM to render the window as active. The system backdrop is
/// flattened to a solid tint on an "inactive" window, and some show paths
/// reset that state right after SWP_SHOWWINDOW. A rendering hint only; real
/// focus is unaffected.
unsafe fn nc_activate(hwnd: HWND) {
    unsafe {
        SendMessageW(hwnd, WM_NCACTIVATE, Some(WPARAM(1)), Some(LPARAM(0)));
    }
}

/// Hide the window from the user while DWM keeps composing it.
unsafe fn cloak(hwnd: HWND, on: bool) {
    unsafe {
        dwm_set(hwnd, DWMWA_CLOAK, &BOOL(on as i32));
    }
}

// Fallback for Windows before the system backdrop existed: the accent policy,
// an undocumented user32 export resolved by name. Plain blur (state 3), not
// the acrylic variant (4), whose backdrop only re-renders when the window is
// invalidated.

#[repr(C)]
struct AccentPolicy {
    state: u32,
    flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct CompositionAttribData {
    attrib: u32,
    data: *mut core::ffi::c_void,
    size: usize,
}

const ACCENT_ENABLE_BLURBEHIND: u32 = 3;
const WCA_ACCENT_POLICY: u32 = 19;

unsafe fn set_accent_blur(hwnd: HWND) -> bool {
    unsafe {
        type SetAttr = unsafe extern "system" fn(HWND, *mut CompositionAttribData) -> BOOL;
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else {
            return false;
        };
        let Some(proc) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) else {
            return false;
        };
        let set_attr: SetAttr = std::mem::transmute(proc);
        let mut accent = AccentPolicy {
            state: ACCENT_ENABLE_BLURBEHIND,
            flags: 0,
            gradient_color: 0,
            animation_id: 0,
        };
        let mut data = CompositionAttribData {
            attrib: WCA_ACCENT_POLICY,
            data: &mut accent as *mut _ as *mut core::ffi::c_void,
            size: size_of::<AccentPolicy>(),
        };
        set_attr(hwnd, &mut data).as_bool()
    }
}

/// Whether Windows is set to light mode for apps (the Colors page under
/// Settings, Personalization). Read from the registry on every show - a few
/// microseconds - rather than cached, so flipping the setting takes effect
/// at the next summon without a restart. Missing value (older systems)
/// means dark.
fn system_light_theme() -> bool {
    let mut value: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    status == ERROR_SUCCESS && value != 0
}

fn is_modifier_vk(vk: u32) -> bool {
    matches!(
        VIRTUAL_KEY(vk as u16),
        VK_CONTROL
            | VK_LCONTROL
            | VK_RCONTROL
            | VK_SHIFT
            | VK_LSHIFT
            | VK_RSHIFT
            | VK_MENU
            | VK_LMENU
            | VK_RMENU
            | VK_LWIN
            | VK_RWIN
    )
}

/// Exact-match the chord: every configured modifier down, every other
/// modifier up. Exactness matters - with Ctrl+Esc configured, Ctrl+Shift+Esc
/// (Task Manager) must pass through untouched.
fn chord_matches(mods: u32) -> bool {
    let down = |vk: VIRTUAL_KEY| unsafe { (GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000) != 0 };
    let win = down(VK_LWIN) || down(VK_RWIN);
    down(VK_MENU) == (mods & 0x1 != 0)
        && down(VK_CONTROL) == (mods & 0x2 != 0)
        && down(VK_SHIFT) == (mods & 0x4 != 0)
        && win == (mods & 0x8 != 0)
}

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            let msg = wparam.0 as u32;
            let is_down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
            let hwnd = HWND(HOOK_HWND.load(Relaxed) as *mut core::ffi::c_void);

            // The keystroke apex injects itself (Escape to close the Start
            // menu, see `dismiss_start_menu`) is not the chord and must reach
            // the shell rather than be swallowed here. Only apex's own is
            // excluded - injected keys from a macro tool still summon apex.
            let own_injection = (info.flags.0 & LLKHF_INJECTED.0) != 0 && toggle_suppressed();
            if info.vkCode == HOOK_VK.load(Relaxed) && !own_injection {
                if is_down {
                    if chord_matches(HOOK_MODS.load(Relaxed)) {
                        if !HOOK_HELD.swap(true, Relaxed) {
                            let _ = PostMessageW(Some(hwnd), WM_APP_TOGGLE, WPARAM(0), LPARAM(0));
                        }
                        // Swallow so the shell never sees the combo
                        // (e.g. Ctrl+Esc won't open the Start menu).
                        return LRESULT(1);
                    }
                    // Hotkey key pressed without its modifiers: not the chord,
                    // and a good moment to clear the held latch in case the
                    // matching key-up was ever missed (which would otherwise
                    // wedge the next real chord into a no-op).
                    HOOK_HELD.store(false, Relaxed);
                } else {
                    HOOK_HELD.store(false, Relaxed);
                }
            }

            // Typing that lands elsewhere while we're shown means the user is
            // interacting outside Apex (activation can be denied over an
            // elevated window): dismiss. Foreground is checked live rather
            // than cached - activation state updates asynchronously, and a
            // stale flag here silently dismissed the window mid-typing.
            // Modifier keys are ignored so the toggle chord doesn't
            // dismiss-then-retoggle.
            if is_down
                && VISIBLE.load(Relaxed)
                && !is_modifier_vk(info.vkCode)
                && GetForegroundWindow() != hwnd
            {
                crate::dlog!("dismiss: key {:#x} went elsewhere", info.vkCode);
                let _ = PostMessageW(Some(hwnd), WM_APP_DISMISS, WPARAM(1), LPARAM(0));
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}

/// Installed only while the window is visible: any click outside the window
/// rect dismisses, independent of Win32 activation (which we may never get
/// when shown over an elevated window).
unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            match wparam.0 as u32 {
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => {
                    let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
                    let hwnd = HWND(HOOK_HWND.load(Relaxed) as *mut core::ffi::c_void);
                    let mut rc = RECT::default();
                    if GetWindowRect(hwnd, &mut rc).is_ok() {
                        let p = info.pt;
                        let outside =
                            p.x < rc.left || p.x >= rc.right || p.y < rc.top || p.y >= rc.bottom;
                        if outside {
                            crate::dlog!("dismiss: click outside at ({},{})", p.x, p.y);
                            let _ = PostMessageW(Some(hwnd), WM_APP_DISMISS, WPARAM(2), LPARAM(0));
                        }
                    }
                }
                _ => {}
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}

/// Borrow the App attached to the window. Callers must not overlap two
/// mutable borrows; wndproc arms fetch it locally and drop it before any
/// call that fetches it again (show/hide re-fetch internally).
unsafe fn app_mut(hwnd: HWND) -> Option<&'static mut App> {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
        ptr.as_mut()
    }
}

/// Take in what a frame depends on outside Apex: the theme, and the scale of
/// the monitor it is for. True when either has changed.
fn look_around(app: &mut App, scale: f32) -> bool {
    let before = (app.dpi, app.look.dark);
    app.dpi = 96.0 * scale;
    app.look.dark = app.forced_dark.unwrap_or_else(|| !system_light_theme());
    before != (app.dpi, app.look.dark)
}

/// Draw what the next summon will show, as that takes longer than the rest of
/// a summon, and now nobody waits for it. The pixels are 1.2 MB, more on a
/// display that is scaled.
unsafe fn draw_ahead(hwnd: HWND) {
    let (scale, _) = unsafe { cursor_monitor_metrics() };
    // An animation begins with a fainter frame.
    if let Some(app) = unsafe { app_mut(hwnd) }
        && !app.animate
    {
        look_around(app, scale);
        app.caret_visible = true;
        draw(app, scene::Band::ALL);
    }
}

/// Draw what of the current state is in `band` into the canvas's DIB. Returns
/// what was drawn: all of it, when there was nothing of the last frame.
fn draw(app: &mut App, band: scene::Band) -> Option<(scene::Placement, scene::Band)> {
    let band = match app.renderer {
        Some(_) => band,
        None => scene::Band::ALL,
    };
    app.ensure_renderer()?;
    let scale = app.dpi / 96.0;
    let place = scene::Placement {
        width: (scene::WINDOW_WIDTH * scale) as u32,
        height: (app.content_height() * scale) as u32,
        dpi: app.dpi,
        // Fade only: the window is painted in place, so a scale would mean
        // moving the window every frame.
        opacity: app.opacity(),
    };
    // The frame borrows the whole App, so the renderer leaves it while it
    // draws.
    let mut renderer = app.renderer.take()?;
    renderer.draw(&app.frame(), &place, band);
    app.renderer = Some(renderer);
    Some((place, band))
}

/// Draw the current state and put it on screen.
///
/// Draws the frame into the canvas's DIB, resizes the window to the frame if
/// the content height changed, then pumps a synchronous `WM_PAINT` that
/// copies the DIB in (`Canvas::blit`). That `UpdateWindow` is issued only
/// after this function's `App` borrow is over, because `WM_PAINT` fetches the
/// `App` again. Called directly wherever the old design invalidated; each
/// call is well under a millisecond.
unsafe fn repaint(hwnd: HWND) {
    unsafe { repaint_band(hwnd, scene::Band::ALL) }
}

/// [`repaint`], when all that has changed since the last time is in `band`.
unsafe fn repaint_band(hwnd: HWND, band: scene::Band) {
    unsafe {
        if !VISIBLE.load(Relaxed) {
            return;
        }
        let Some(app) = app_mut(hwnd) else { return };
        let Some((place, band)) = draw(app, band) else {
            return;
        };
        if app.summon.is_none() {
            let _ = KillTimer(Some(hwnd), ANIM_TIMER_ID);
        }

        // The frame is painted in place, so the window must be the frame's
        // size by then: a form can make the content taller than the list.
        let (width, height) = (place.width as i32, place.height as i32);
        let mut rc = RECT::default();
        let _ = GetWindowRect(hwnd, &mut rc);
        if rc.right - rc.left != width || rc.bottom - rc.top != height {
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                width,
                height,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        // Pump the paint now that the App borrow above is done: WM_PAINT
        // fetches the App again to copy the frame in (see `Canvas::blit`).
        let scale = place.dpi / 96.0;
        let changed = RECT {
            left: 0,
            top: (band.top * scale).floor() as i32,
            right: width,
            bottom: (band.bottom * scale).ceil().min(height as f32) as i32,
        };
        let _ = InvalidateRect(Some(hwnd), Some(&changed), false);
        let _ = UpdateWindow(hwnd);
    }
}

/// Restart the caret blink with the caret showing, so it never blinks off
/// in the middle of typing.
unsafe fn nudge_caret(hwnd: HWND) {
    unsafe {
        if let Some(app) = app_mut(hwnd) {
            app.caret_visible = true;
        }
        SetTimer(Some(hwnd), CARET_TIMER_ID, CARET_BLINK_MS, None);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_APP_TOGGLE => {
                if !toggle_suppressed() {
                    toggle(hwnd);
                }
                LRESULT(0)
            }
            WM_HOTKEY if wparam.0 as i32 == HOTKEY_ID => {
                // Fallback path: fires when UIPI bypassed the keyboard hook
                // (elevated window had focus); the hook swallows the chord
                // otherwise, so this can't double-fire.
                if !toggle_suppressed() {
                    toggle(hwnd);
                }
                LRESULT(0)
            }
            WM_APP_TRAY => {
                match lparam.0 as u32 {
                    WM_LBUTTONUP => toggle(hwnd),
                    WM_RBUTTONUP => tray_menu(hwnd),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                match wparam.0 & 0xFFFF {
                    IDM_OPEN => show(hwnd),
                    IDM_RELOAD => reload_plugins(hwnd),
                    IDM_CONFIG => crate::plugins::commands::open_config_file(),
                    IDM_QUIT => {
                        let _ = DestroyWindow(hwnd);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_APP_DISMISS => {
                dismiss(hwnd);
                LRESULT(0)
            }
            WM_APP_LIST => {
                if let Some(app) = app_mut(hwnd) {
                    app.list_changed();
                }
                if VISIBLE.load(Relaxed) {
                    repaint(hwnd);
                } else {
                    draw_ahead(hwnd);
                }
                LRESULT(0)
            }
            WM_CLIPBOARDUPDATE => {
                if let Some(text) = copied_text(hwnd)
                    && let Some(app) = app_mut(hwnd)
                {
                    app.copied(&text);
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                on_keydown(hwnd, VIRTUAL_KEY(wparam.0 as u16));
                LRESULT(0)
            }
            WM_CHAR => {
                on_char(hwnd, wparam.0 as u16);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == CARET_TIMER_ID => {
                let band = app_mut(hwnd).and_then(|app| {
                    app.caret_visible = !app.caret_visible;
                    app.caret_band()
                });
                if let Some(band) = band {
                    repaint_band(hwnd, band);
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == ANIM_TIMER_ID => {
                repaint(hwnd);
                LRESULT(0)
            }
            // Copy the last drawn frame into the window. DWM honours its
            // alpha (see `setup_frame`), so the live backdrop shows
            // through wherever the frame is transparent.
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                if let Some(app) = app_mut(hwnd)
                    && let Some(r) = app.renderer.as_ref()
                {
                    r.canvas.blit(hdc);
                }
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            // WS_CAPTION exists only so DWM applies the system backdrop (it
            // ignores frameless popups): lay out no frame, and let nothing
            // behave like a caption.
            WM_NCCALCSIZE if wparam.0 != 0 => LRESULT(0),
            WM_NCHITTEST => LRESULT(HTCLIENT as isize),
            // DWM flattens the backdrop on an "inactive" window; always render
            // as active. lparam -1 skips the (empty) frame repaint.
            WM_NCACTIVATE => DefWindowProcW(hwnd, msg, WPARAM(1), LPARAM(-1)),
            WM_MOUSEMOVE => {
                let (x, y) = client_dips(hwnd, lparam);
                if app_mut(hwnd).is_some_and(|a| a.pointer_moved(x, y)) {
                    repaint(hwnd);
                }
                LRESULT(0)
            }
            // Capture the mouse so that a scrollbar drag survives leaving the
            // window; WM_LBUTTONUP / WM_CAPTURECHANGED end it.
            WM_LBUTTONDOWN => {
                let (x, y) = client_dips(hwnd, lparam);
                if app_mut(hwnd).is_some_and(|a| a.pointer_pressed(x, y)) {
                    SetCapture(hwnd);
                    repaint(hwnd);
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                if let Some(app) = app_mut(hwnd) {
                    app.scroll_drag = None;
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = client_dips(hwnd, lparam);
                let outcome = app_mut(hwnd).map(|a| a.pointer_released(x, y, key_down(VK_SHIFT)));
                // Same care as hide(): no App borrow across ReleaseCapture,
                // whose WM_CAPTURECHANGED re-enters app_mut.
                let _ = ReleaseCapture();
                if let Some(outcome) = outcome {
                    settle(hwnd, outcome);
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
                // Three rows per notch, the usual Windows convention.
                let dips = delta / WHEEL_DELTA as f32 * scene::ROW_H * 3.0;
                if let Some(app) = app_mut(hwnd)
                    && app.scroll_by(dips)
                {
                    repaint(hwnd);
                }
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            // Dismiss when the window loses activation (click elsewhere,
            // Alt+Tab), Raycast-style - through the same guarded funnel as
            // the hook-driven dismissals, so an activation bounce during the
            // summon itself doesn't hide the window before it settles.
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    dismiss(hwnd);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                remove_tray(hwnd);
                let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut App;
                if !ptr.is_null() {
                    drop(Box::from_raw(ptr));
                }
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Client-space mouse position from a message's lparam, in logical DIPs -
/// what all the layout maths uses.
unsafe fn client_dips(hwnd: HWND, lparam: LPARAM) -> (f32, f32) {
    unsafe {
        let x = (lparam.0 & 0xFFFF) as i16 as f32;
        let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
        let scale = 96.0 / GetDpiForWindow(hwnd) as f32;
        (x * scale, y * scale)
    }
}

/// Finish what a key or a click began: dismiss, refit and repaint, or do
/// something only the window can.
unsafe fn settle(hwnd: HWND, outcome: UiOutcome) {
    unsafe {
        match outcome {
            UiOutcome::Hide => return hide(hwnd),
            UiOutcome::Shell(cmd) => return run_shell_command(hwnd, cmd),
            UiOutcome::Stay => {}
            UiOutcome::Copy(text) => set_clipboard_text(hwnd, &text),
            UiOutcome::Take(text) => {
                set_clipboard_text(hwnd, &text);
                return hide(hwnd);
            }
            UiOutcome::Paste => {
                // Control characters go rather than turn into spaces: the
                // common case is a URL copied with a line break after it.
                let text = clipboard_text(hwnd, MAX_PASTE);
                if let Some(mut text) = text
                    && let Some(app) = app_mut(hwnd)
                {
                    text.retain(|c| !c.is_control());
                    app.edit(Edit::Text(&text));
                }
            }
        }
        nudge_caret(hwnd);
        repaint(hwnd);
    }
}

unsafe fn run_shell_command(hwnd: HWND, cmd: ShellCommand) {
    unsafe {
        match cmd {
            ShellCommand::Quit => {
                let _ = DestroyWindow(hwnd);
            }
            ShellCommand::Restart => restart(hwnd),
            ShellCommand::ToggleTray => {
                toggle_tray(hwnd);
                hide(hwnd);
            }
            ShellCommand::Settings => {
                read_config(hwnd, &crate::config::Config::load());
                repaint(hwnd);
            }
            // The rest is answered by App.
            _ => repaint(hwnd),
        }
    }
}

/// Relaunch apex and exit.
///
/// The single-instance mutex has to go first: the replacement checks it
/// immediately on startup and would otherwise see this process still holding
/// it and quit silently. Closing our only handle destroys the named object.
unsafe fn restart(hwnd: HWND) {
    unsafe {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let mutex = INSTANCE_MUTEX.swap(0, Relaxed);
        if mutex != 0 {
            let _ = CloseHandle(HANDLE(mutex as *mut core::ffi::c_void));
        }
        if let Err(e) = std::process::Command::new(&exe).spawn() {
            crate::dlog!("restart: failed to spawn {}: {e}", exe.display());
        }
        let _ = DestroyWindow(hwnd);
    }
}

// ---- tray icon --------------------------------------------------------

unsafe fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_UID,
        ..Default::default()
    }
}

unsafe fn add_tray(hwnd: HWND) {
    unsafe {
        if TRAY_SHOWN.load(Relaxed) {
            return;
        }
        let mut nid = tray_data(hwnd);
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = HICON(APP_ICON.load(Relaxed) as *mut core::ffi::c_void);
        for (i, c) in "Apex".encode_utf16().enumerate() {
            nid.szTip[i] = c;
        }
        if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
            TRAY_SHOWN.store(true, Relaxed);
        }
    }
}

unsafe fn remove_tray(hwnd: HWND) {
    unsafe {
        if !TRAY_SHOWN.swap(false, Relaxed) {
            return;
        }
        let nid = tray_data(hwnd);
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

unsafe fn toggle_tray(hwnd: HWND) {
    unsafe {
        let shown = TRAY_SHOWN.load(Relaxed);
        if shown {
            remove_tray(hwnd);
        } else {
            add_tray(hwnd);
        }
        let value = if shown { "false" } else { "true" };
        crate::config::set_value_file("general", "tray_icon", value);
    }
}

unsafe fn tray_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, IDM_OPEN, w!("Open Apex"));
        let _ = AppendMenuW(menu, MF_STRING, IDM_RELOAD, w!("Reload"));
        let _ = AppendMenuW(menu, MF_STRING, IDM_CONFIG, w!("Open Config"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, IDM_QUIT, w!("Quit"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // Required foreground dance: without it the menu refuses to close
        // when you click elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }
}

unsafe fn reload_plugins(hwnd: HWND) {
    unsafe {
        if let Some(app) = app_mut(hwnd) {
            app.reload();
        }
        run_shell_command(hwnd, ShellCommand::Settings);
    }
}

// CF_UNICODETEXT, spelled out to avoid pulling in the Ole feature.
const CF_UNICODETEXT: u32 = 13;

/// Longest text to paste, in UTF-16 units: these are all one-line fields, not
/// a document editor.
const MAX_PASTE: usize = 4096;

/// The text on the clipboard, up to `most` UTF-16 units of it.
unsafe fn clipboard_text(hwnd: HWND, most: usize) -> Option<String> {
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return None;
        }
        let text = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let units = std::slice::from_raw_parts(ptr, GlobalSize(hglobal) / 2);
            let end = units.iter().take(most).position(|unit| *unit == 0);
            let end = end.unwrap_or(most.min(units.len()));
            let s = String::from_utf16_lossy(&units[..end]);
            let _ = GlobalUnlock(hglobal);
            Some(s)
        })();
        // Always close, even if reading failed: leaving the clipboard open
        // blocks every other process from using it.
        let _ = CloseClipboard();
        text
    }
}

/// Text that was just copied, in this program or another, unless it is marked
/// as a secret: with one of the first two formats, or a zero in the last.
/// Password managers do, for it not to be kept.
unsafe fn copied_text(hwnd: HWND) -> Option<String> {
    unsafe {
        let format = |name| RegisterClipboardFormatW(name);
        let marked = |format| IsClipboardFormatAvailable(format).is_ok();
        if marked(format(w!("ExcludeClipboardContentFromMonitorProcessing")))
            || marked(format(w!("Clipboard Viewer Ignore")))
        {
            return None;
        }
        // Others are told of it at the same moment, and may be reading it.
        for _ in 0..5 {
            if OpenClipboard(Some(hwnd)).is_ok() {
                let allowed = GetClipboardData(format(w!("CanIncludeInClipboardHistory")))
                    .ok()
                    .and_then(|handle| {
                        let hglobal = HGLOBAL(handle.0);
                        let ptr = GlobalLock(hglobal) as *const u8;
                        let first = (!ptr.is_null() && GlobalSize(hglobal) > 0).then(|| *ptr);
                        let _ = GlobalUnlock(hglobal);
                        first
                    });
                let _ = CloseClipboard();
                if allowed == Some(0) {
                    return None;
                }
                // More than is kept, for what is too long to be told by.
                return clipboard_text(hwnd, MAX_TEXT + 1);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        None
    }
}

/// Put `text` on the clipboard, for Ctrl+C / Ctrl+X.
unsafe fn set_clipboard_text(hwnd: HWND, text: &str) {
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return;
        }
        let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        if EmptyClipboard().is_ok()
            && let Ok(hglobal) = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2)
        {
            let ptr = GlobalLock(hglobal) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(units.as_ptr(), ptr, units.len());
                let _ = GlobalUnlock(hglobal);
                // On success the system owns the memory; on failure it is
                // still ours to free.
                if SetClipboardData(CF_UNICODETEXT, Some(HANDLE(hglobal.0))).is_err() {
                    let _ = GlobalFree(Some(hglobal));
                }
            } else {
                let _ = GlobalFree(Some(hglobal));
            }
        }
        let _ = CloseClipboard();
    }
}

fn key_down(key: VIRTUAL_KEY) -> bool {
    unsafe { (GetKeyState(key.0 as i32) as u16 & 0x8000) != 0 }
}

/// The keys that do something other than type text. The Ctrl chords are
/// handled here rather than in `on_char` because they arrive there as control
/// codes, which it correctly ignores.
unsafe fn on_keydown(hwnd: HWND, key: VIRTUAL_KEY) {
    let ctrl = key_down(VK_CONTROL);
    let key = match key {
        VK_ESCAPE => Key::Escape,
        VK_RETURN => Key::Enter,
        VK_TAB => Key::Tab,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_DELETE => Key::Delete,
        VK_INSERT => Key::Insert,
        // AltGr reads as Ctrl+Alt, and types: `@` is AltGr+Q in Germany.
        VIRTUAL_KEY(letter @ 0x41..=0x5A) if ctrl && !key_down(VK_MENU) => {
            Key::Ctrl((letter as u8).to_ascii_lowercase() as char)
        }
        _ => return,
    };
    unsafe {
        if let Some(outcome) = app_mut(hwnd).map(|a| a.key(key, ctrl, key_down(VK_SHIFT))) {
            settle(hwnd, outcome);
        }
    }
}

/// Typed text goes to whichever field has focus; the actions panel has none,
/// so there it is dropped.
///
/// Only Backspace (0x08), Ctrl+Backspace (0x7F) and printable units are
/// edits. Every other control code - Tab, Enter, Escape, the Ctrl chords -
/// is a command, already handled in `on_keydown`.
unsafe fn on_char(hwnd: HWND, unit: u16) {
    let edit = match unit {
        0x08 => Edit::Backspace { word: false },
        0x7F => Edit::Backspace { word: true },
        u if u >= 0x20 => Edit::Char(u),
        _ => return,
    };
    unsafe {
        if let Some(app) = app_mut(hwnd) {
            app.edit(edit);
        }
        settle(hwnd, UiOutcome::Stay);
    }
}

unsafe fn toggle(hwnd: HWND) {
    unsafe {
        if !VISIBLE.load(Relaxed) {
            show(hwnd);
        } else if GetForegroundWindow() == hwnd {
            // Up and focused: the chord dismisses it.
            hide(hwnd);
        } else {
            // Up but not frontmost - a previous summon lost the race for
            // foreground, or an elevated window held it. Bring it forward
            // and focus it rather than toggling off, so the chord always
            // leaves apex ready to type into instead of needing a re-press.
            // Same interlock as show(): arm the guard before grabbing
            // foreground and hold BUSY across it, so a keystroke right after
            // re-focus (or a synchronous activation bounce) can't dismiss.
            BUSY.store(true, Relaxed);
            GUARD_UNTIL.store(GetTickCount64() + GUARD_MS, Relaxed);
            force_foreground(hwnd);
            let _ = SetFocus(Some(hwnd));
            BUSY.store(false, Relaxed);
            repaint(hwnd);
        }
    }
}

/// DPI scale factor for the monitor under the cursor, plus its work area.
unsafe fn cursor_monitor_metrics() -> (f32, RECT) {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);

        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut mi);

        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        (dpi_x as f32 / 96.0, mi.rcWork)
    }
}

/// Whether a toggle request arrived while apex was closing the Start menu -
/// its own injected Escape read back as the chord.
fn toggle_suppressed() -> bool {
    unsafe { GetTickCount64() < SUPPRESS_TOGGLE_UNTIL.load(Relaxed) }
}

/// Whether the Start menu is open, per the shell's own `IAppVisibility`.
unsafe fn start_menu_visible() -> bool {
    unsafe {
        CoCreateInstance::<_, IAppVisibility>(&AppVisibility, None, CLSCTX_ALL)
            .and_then(|av| av.IsLauncherVisible())
            .is_ok_and(|v| v.as_bool())
    }
}

/// Text of a window's class or title, for identifying the Start window.
unsafe fn window_str(hwnd: HWND, f: unsafe fn(HWND, &mut [u16]) -> i32) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { f(hwnd, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

/// Close the Start menu if it is open. It sits in a shell band above every
/// topmost window and keeps the foreground, so apex would come up behind it.
///
/// The only reliable way to close it is a keystroke: Escape, sent only when
/// Start itself is the foreground window so it can't land anywhere else.
/// With Ctrl still held from the summon chord that reads as Ctrl+Esc, the
/// shell's own Start toggle - which also closes it. A Win-key tap, the other
/// obvious choice, does nothing while Ctrl is down. Toggle requests are
/// ignored for a moment because for a default-chord user that Ctrl+Esc is
/// apex's own hotkey.
unsafe fn dismiss_start_menu() {
    unsafe {
        if !start_menu_visible() {
            return;
        }
        // The focused window is Start's own CoreWindow - titled "Search"
        // (its search box) on Windows 11, "Start" on older builds.
        let fg = GetForegroundWindow();
        let is_start = window_str(fg, |h, b| GetClassNameW(h, b)) == "Windows.UI.Core.CoreWindow"
            && matches!(
                window_str(fg, |h, b| GetWindowTextW(h, b)).as_str(),
                "Start" | "Search"
            );
        if !is_start {
            crate::dlog!("start menu visible but not foreground; leaving it");
            return;
        }
        crate::dlog!("closing the Start menu");
        SUPPRESS_TOGGLE_UNTIL.store(GetTickCount64() + 250, Relaxed);
        keybd_event(VK_ESCAPE.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(VK_ESCAPE.0 as u8, 0, KEYEVENTF_KEYUP, 0);
        // Give it a moment to actually go, so the foreground grab below
        // isn't fighting the shell.
        for _ in 0..30 {
            if !start_menu_visible() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

/// Show centered (upper third) on the monitor containing the cursor,
/// scaled to that monitor's DPI.
unsafe fn show(hwnd: HWND) {
    unsafe {
        // Held across the whole summon so a synchronous WM_ACTIVATE from
        // inside force_foreground cannot re-enter and hide the window.
        BUSY.store(true, Relaxed);
        dismiss_start_menu();
        let (scale, work) = cursor_monitor_metrics();

        // Rebuild the most-used list before measuring: the app index may have
        // finished loading, and the last launch may have reordered it. When
        // all is as it was, the frame that was drawn ahead is the right one.
        let (content_h, drawn) = match app_mut(hwnd) {
            Some(a) => {
                let mut drawn = a.renderer.as_ref().is_some_and(|r| r.canvas.is_drawn());
                drawn &= !look_around(a, scale);
                drawn &= !a.refresh_on_show();
                a.caret_visible = true;
                a.summon = a.animate.then(std::time::Instant::now);
                (a.content_height(), drawn)
            }
            None => (scene::INPUT_H, false),
        };
        let w = (scene::WINDOW_WIDTH * scale) as i32;
        let h = (content_h * scale) as i32;
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.top + (work.bottom - work.top) / 5;

        crate::dlog!("show: x={x} y={y} w={w} h={h} scale={scale} drawn={drawn}");
        // The backdrop's material follows the theme, which may have changed.
        if let Some(dark) = app_mut(hwnd).map(|a| a.look.dark) {
            set_dark_mode(hwnd, dark);
        }
        // A normal window can't be painted before it is visible, and DWM
        // composes a new window before its first paint. So: cloak, show,
        // paint synchronously, uncloak - the first frame the user sees is
        // complete, backdrop included.
        cloak(hwnd, true);
        VISIBLE.store(true, Relaxed);
        let flags = SWP_SHOWWINDOW | SWP_NOACTIVATE;
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, flags);
        if drawn {
            let _ = UpdateWindow(hwnd);
        } else {
            repaint(hwnd);
        }
        nc_activate(hwnd);
        cloak(hwnd, false);
        force_foreground(hwnd);
        let _ = SetFocus(Some(hwnd));

        // Outside-click dismissal, active only while shown.
        if MOUSE_HOOK.load(Relaxed) == 0
            && let Ok(h) = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), None, 0)
        {
            MOUSE_HOOK.store(h.0 as isize, Relaxed);
        }

        SetTimer(Some(hwnd), CARET_TIMER_ID, CARET_BLINK_MS, None);
        if app_mut(hwnd).is_some_and(|a| a.summon.is_some()) {
            SetTimer(Some(hwnd), ANIM_TIMER_ID, USER_TIMER_MINIMUM, None);
        }

        // Open the guard window and release the interlock only now that the
        // window is up, focused, and painted: any activation bounce or early
        // keystroke from the last few ms is ignored rather than dismissing.
        GUARD_UNTIL.store(GetTickCount64() + GUARD_MS, Relaxed);
        BUSY.store(false, Relaxed);
    }
}

/// Bring the window to the foreground reliably.
///
/// A background process may not steal foreground (SetForegroundWindow is
/// blocked unless the process received the last input), and the keyboard
/// hook posts to us from outside any input grant. Ladder:
/// 1. plain SetForegroundWindow
/// 2. drop the foreground lock timeout, then AttachThreadInput to the
///    current foreground thread and retry (restoring the timeout after)
///
/// Deliberately never injects synthetic keystrokes: the classic "tap Alt to
/// earn focus" trick fires a real key event that lands in whatever window is
/// focused - with Ctrl held (as during Ctrl+Esc) it reads as AltGr and can
/// emit a stray character into the query.
unsafe fn force_foreground(hwnd: HWND) -> bool {
    unsafe {
        if SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd {
            let _ = SetFocus(Some(hwnd));
            return true;
        }

        // Remember and clear the foreground lock timeout - but only if we can
        // actually read it back, so a failed read never leaves us "restoring"
        // it to 0 and pinning the lock open system-wide.
        let mut prev: u32 = 0;
        let has_prev = SystemParametersInfoW(
            SPI_GETFOREGROUNDLOCKTIMEOUT,
            0,
            Some(&mut prev as *mut u32 as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok();
        if has_prev {
            let _ = SystemParametersInfoW(
                SPI_SETFOREGROUNDLOCKTIMEOUT,
                0,
                Some(std::ptr::null_mut()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }

        let fg = GetForegroundWindow();
        let our_tid = GetCurrentThreadId();
        let fg_tid = if fg.is_invalid() {
            0
        } else {
            GetWindowThreadProcessId(fg, None)
        };
        let attached = fg_tid != 0 && fg_tid != our_tid;
        if attached {
            let _ = AttachThreadInput(our_tid, fg_tid, true);
        }
        // With the input queues attached, all four take effect against the
        // shared foreground state, so keyboard focus lands on us in one go.
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetActiveWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        if attached {
            let _ = AttachThreadInput(our_tid, fg_tid, false);
        }

        if has_prev {
            let _ = SystemParametersInfoW(
                SPI_SETFOREGROUNDLOCKTIMEOUT,
                0,
                Some(prev as usize as *mut core::ffi::c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
        let won = GetForegroundWindow() == hwnd;
        crate::dlog!(
            "force_foreground: has_prev={has_prev} prev={prev} attached={attached} fg_tid={fg_tid} our_tid={our_tid} won={won}"
        );
        won
    }
}

/// Bring another program's window to the front. False when it is gone.
///
/// Apex loses the focus by it, which must not hide it just yet: this is in the
/// middle of a key press, at the end of which it hides.
pub fn hand_over(to: HWND) -> bool {
    unsafe {
        if !IsWindow(Some(to)).as_bool() {
            return false;
        }
        if IsIconic(to).as_bool() {
            let _ = ShowWindowAsync(to, SW_RESTORE);
        }
        BUSY.store(true, Relaxed);
        let done = SetForegroundWindow(to).as_bool();
        BUSY.store(false, Relaxed);
        done
    }
}

/// The single gate every *automatic* dismissal passes through - focus loss,
/// a click outside, a keystroke that landed elsewhere. Refused while hidden,
/// while a show/hide is mid-flight (re-entrancy), or inside the post-summon
/// guard window. The explicit toggle chord does not come here: closing on
/// purpose is never guarded.
unsafe fn dismiss(hwnd: HWND) {
    unsafe {
        if !VISIBLE.load(Relaxed) || BUSY.load(Relaxed) {
            return;
        }
        if GetTickCount64() < GUARD_UNTIL.load(Relaxed) {
            crate::dlog!("dismiss ignored: within post-summon guard window");
            return;
        }
        hide(hwnd);
    }
}

unsafe fn hide(hwnd: HWND) {
    unsafe {
        BUSY.store(true, Relaxed);
        VISIBLE.store(false, Relaxed);
        let mouse = MOUSE_HOOK.swap(0, Relaxed);
        if mouse != 0 {
            let _ = UnhookWindowsHookEx(HHOOK(mouse as *mut core::ffi::c_void));
        }
        let _ = KillTimer(Some(hwnd), CARET_TIMER_ID);
        let _ = KillTimer(Some(hwnd), ANIM_TIMER_ID);
        let _ = ShowWindow(hwnd, SW_HIDE);
        // A drag can't outlive the window (Esc mid-drag). Released with no
        // App borrow live: ReleaseCapture delivers WM_CAPTURECHANGED
        // synchronously, and that handler fetches the App again.
        if app_mut(hwnd).is_some_and(|a| a.scrollbar_release()) {
            let _ = ReleaseCapture();
        }
        if let Some(app) = app_mut(hwnd) {
            app.dismissed();
        }
        BUSY.store(false, Relaxed);
        draw_ahead(hwnd);
    }
}
