//! The windows that are open, as Alt+Tab has them.

use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GCLP_HICON, GW_OWNER, GWL_EXSTYLE, GetClassLongPtrW, GetWindow, GetWindowLongPtrW,
    GetWindowTextW, GetWindowThreadProcessId, HICON, ICON_BIG, IsWindowVisible, SMTO_ABORTIFHUNG,
    SMTO_BLOCK, SendMessageTimeoutW, WM_GETICON, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

use crate::plugin::Icon;
use crate::plugins::windows::Open;

/// What puts the windows of packaged apps on screen for them.
const FRAME_HOST: &str = "ApplicationFrameHost";

/// The windows that are open, the one in use last: it is the one to leave.
pub fn list() -> Vec<Open> {
    unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
        let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
        if unsafe { is_listed(hwnd) } {
            list.push(hwnd);
        }
        BOOL(1)
    }
    // From the front to the back.
    let mut windows: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&raw mut windows as isize));
    }
    if !windows.is_empty() {
        windows.rotate_left(1);
    }
    let open = |hwnd| unsafe {
        let title = title(hwnd);
        // Their titles say which app it is.
        let app = program(hwnd).filter(|p| p != FRAME_HOST);
        Open {
            id: (hwnd.0 as isize).to_string().into(),
            app: app.unwrap_or_else(|| title.clone()).into(),
            title: title.into(),
            icon: icon(hwnd).map(Into::into),
        }
    };
    windows.into_iter().map(open).collect()
}

/// Bring the window with this id to the front. False when it is gone.
pub fn focus(id: &str) -> bool {
    id.parse::<isize>()
        .is_ok_and(|id| crate::window::hand_over(HWND(id as *mut _)))
}

unsafe fn is_listed(hwnd: HWND) -> bool {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let has = |flag: u32| style & flag != 0;
        let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
        // On another desktop, or an app that is suspended.
        let mut cloaked = 0u32;
        let size = size_of_val(&cloaked) as u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size);
        IsWindowVisible(hwnd).as_bool()
            && cloaked == 0
            && !has(WS_EX_TOOLWINDOW.0)
            && (!owned || has(WS_EX_APPWINDOW.0))
            && !title(hwnd).is_empty()
    }
}

unsafe fn title(hwnd: HWND) -> String {
    let mut text = [0u16; 256];
    let length = unsafe { GetWindowTextW(hwnd, &mut text) }.max(0) as usize;
    String::from_utf16_lossy(&text[..length])
}

/// The name of the program a window is of: its file's, without the extension.
unsafe fn program(hwnd: HWND) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let path = PWSTR(path.as_mut_ptr());
        let named = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, path, &mut length);
        let _ = CloseHandle(process);
        named.ok()?;
    }
    let path = String::from_utf16_lossy(&path[..length as usize]);
    Some(Path::new(&path).file_stem()?.to_str()?.to_string())
}

unsafe fn icon(hwnd: HWND) -> Option<Icon> {
    unsafe {
        let mut icon = 0;
        // One that hangs is not waited for, and nothing else is let in
        // meanwhile: apex is in the middle of a key press.
        SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            WPARAM(ICON_BIG as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            20,
            Some(&mut icon),
        );
        if icon == 0 {
            icon = GetClassLongPtrW(hwnd, GCLP_HICON);
        }
        crate::icon::from_hicon(HICON(icon as *mut _))
    }
}
