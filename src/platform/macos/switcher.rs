//! The windows that are open: each of them once the user lets apex control
//! the Mac, which is what macOS calls that, and only the apps until then.

use std::ffi::c_void;
use std::ptr::{NonNull, null};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};
use objc2_application_services::{
    AXError, AXIsProcessTrustedWithOptions, AXUIElement, kAXTrustedCheckOptionPrompt,
};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, ConcreteType,
};
use objc2_core_graphics::{
    CGWindowListCopyWindowInfo, CGWindowListOption, kCGWindowLayer, kCGWindowNumber,
    kCGWindowOwnerPID,
};

use crate::platform::unix::library::function;
use crate::plugins::windows::Open;

/// How long an app may take to answer, in seconds. One that hangs is passed
/// over: apex is in the middle of a key press.
const PATIENCE: f32 = 0.025;

/// The windows that are open, the one in use last: it is the one to leave.
pub fn list() -> Vec<Open> {
    let shown = on_screen();
    let index = crate::appindex::load().map_or(Vec::new(), |index| index.apps);
    let numbers = is_allowed().then(number_of).flatten();
    let mut open: Vec<(usize, Open)> = Vec::new();
    for app in &NSWorkspace::sharedWorkspace().runningApplications() {
        let pid = app.processIdentifier();
        let own = pid == std::process::id() as i32;
        if own || app.activationPolicy() != NSApplicationActivationPolicy::Regular {
            continue;
        }
        let path = path_of(&app);
        let known = index.iter().find(|a| Some(&*a.app_id) == path.as_deref());
        let name: Arc<str> = match (known, app.localizedName()) {
            (Some(known), _) => known.name.clone(),
            (None, Some(name)) => name.to_string().into(),
            (None, None) => continue,
        };
        let mut add = |id: String, title: Arc<str>, number: Option<u32>| {
            let is_it = |(p, n): &(i32, u32)| *p == pid && number.is_none_or(|number| number == *n);
            let depth = shown.iter().position(is_it).unwrap_or(usize::MAX);
            open.push((
                depth,
                Open {
                    id: id.into(),
                    title,
                    app: name.clone(),
                    icon: known.and_then(|known| known.icon.clone()),
                },
            ));
        };
        let Some(number_of) = numbers else {
            add(path.unwrap_or_default(), name.clone(), None);
            continue;
        };
        for window in windows_of(&element(pid)) {
            let title = attribute::<CFString>(&window, "AXTitle").map(|t| t.to_string());
            let number = number_of(&window);
            add(
                format!("{pid} {}", number.unwrap_or_default()),
                title.unwrap_or_default().into(),
                number,
            );
        }
    }
    // From the front to the back, and then those that are out of sight.
    open.sort_by_key(|(depth, _)| *depth);
    if !open.is_empty() {
        open.rotate_left(1);
    }
    open.into_iter().map(|(_, open)| open).collect()
}

/// Bring the window with this id to the front, or the app with this path.
/// False when it is gone.
pub fn focus(id: &str) -> bool {
    if id.starts_with('/') {
        return crate::launch::open(id, None);
    }
    let focus = || {
        let (pid, number) = id.split_once(' ')?;
        let number_of = number_of()?;
        let app = element(pid.parse().ok()?);
        let window = windows_of(&app).into_iter().find(|w| {
            let number: Option<u32> = number.parse().ok();
            number_of(w) == number
        })?;
        let on = CFBoolean::new(true);
        set(&window, "AXMinimized", CFBoolean::new(false));
        set(&window, "AXMain", on);
        unsafe { window.perform_action(&CFString::from_static_str("AXRaise")) };
        set(&app, "AXFrontmost", on).then_some(())
    };
    focus().is_some()
}

/// Whether the user has let apex see and move the windows of others. The
/// first time it is asked, macOS asks them.
fn is_allowed() -> bool {
    static ASKED: AtomicBool = AtomicBool::new(false);
    let ask = !ASKED.swap(true, Relaxed);
    let options = CFDictionary::<CFString, CFBoolean>::from_slices(
        &[unsafe { kAXTrustedCheckOptionPrompt }],
        &[CFBoolean::new(ask)],
    );
    unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) }
}

fn path_of(app: &NSRunningApplication) -> Option<String> {
    Some(app.bundleURL()?.path()?.to_string())
}

/// The ordinary windows in sight, from the front to the back: the process each
/// is of, and its number.
fn on_screen() -> Vec<(i32, u32)> {
    let which = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(all) = CGWindowListCopyWindowInfo(which, 0) else {
        return Vec::new();
    };
    let all: CFRetained<CFArray<CFDictionary<CFString, CFType>>> =
        unsafe { CFRetained::cast_unchecked(all) };
    let windows = all.iter().filter_map(|window| {
        let number = |key: &CFString| window.get(key)?.downcast_ref::<CFNumber>()?.as_i64();
        let (layer, pid, number) = unsafe {
            (
                number(kCGWindowLayer)?,
                number(kCGWindowOwnerPID)?,
                number(kCGWindowNumber)?,
            )
        };
        (layer == 0).then_some((pid as i32, number as u32))
    });
    windows.collect()
}

/// An app, as what is asked of it goes to.
fn element(pid: i32) -> CFRetained<AXUIElement> {
    unsafe {
        let app = AXUIElement::new_application(pid);
        app.set_messaging_timeout(PATIENCE);
        app
    }
}

/// The windows of an app that are there to be worked in.
fn windows_of(app: &AXUIElement) -> Vec<CFRetained<AXUIElement>> {
    let Some(windows) = attribute::<CFArray>(app, "AXWindows") else {
        return Vec::new();
    };
    let windows: CFRetained<CFArray<AXUIElement>> = unsafe { CFRetained::cast_unchecked(windows) };
    let mut windows = windows.to_vec();
    windows.retain(|window| {
        unsafe { window.set_messaging_timeout(PATIENCE) };
        let kind = attribute::<CFString>(window, "AXSubrole").map(|kind| kind.to_string());
        matches!(kind.as_deref(), Some("AXStandardWindow" | "AXDialog"))
    });
    windows
}

fn attribute<T: ConcreteType>(of: &AXUIElement, name: &'static str) -> Option<CFRetained<T>> {
    let mut value: *const CFType = null();
    let name = CFString::from_static_str(name);
    unsafe {
        let error = of.copy_attribute_value(&name, NonNull::from(&mut value));
        let value = NonNull::new(value.cast_mut()).filter(|_| error == AXError::Success)?;
        CFRetained::from_raw(value).downcast().ok()
    }
}

fn set(of: &AXUIElement, name: &'static str, value: &CFBoolean) -> bool {
    let error = unsafe { of.set_attribute_value(&CFString::from_static_str(name), value) };
    error == AXError::Success
}

/// What gives the number of a window. It has been there for as long as
/// Accessibility, but is not documented, so apex runs without it too.
fn number_of() -> Option<fn(&AXUIElement) -> Option<u32>> {
    type Number = unsafe extern "C" fn(*const c_void, *mut u32) -> i32;
    const LIBRARY: &std::ffi::CStr =
        c"/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices";
    fn find() -> Option<Number> {
        unsafe { function(LIBRARY, c"_AXUIElementGetWindow") }
    }
    fn number_of(window: &AXUIElement) -> Option<u32> {
        let mut number = 0;
        let found = unsafe { find()?((&raw const *window).cast(), &mut number) };
        (found == 0).then_some(number)
    }
    find().map(|_| number_of as _)
}
