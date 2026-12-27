// The parts of Windows that Blood has no library for: the global hotkey, the tray icon, the
// installed programs and their icons, starting things without apex's own administrator rights,
// and the Start menu and sign-in entries. Text crosses as UTF-8 with a length.

#include <windows.h>
#include <exdisp.h>
#include <servprov.h>
#include <shellapi.h>
#include <shldisp.h>
#include <shlobj.h>
#include <shobjidl.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <wchar.h>

#define LISTENER_CLASS L"ApexListener"
#define WM_TRAY (WM_APP + 1)
#define WM_SET_TRAY (WM_APP + 2)
#define TASK_NAME L"Apex Elevated Logon"

// What the listener has to tell the launcher. Also the tray menu's command ids.
enum { EV_SUMMON = 1, EV_RELOAD = 2, EV_CONFIG = 4, EV_QUIT = 8 };

static wchar_t *wide(const uint8_t *s, uint64_t n) {
    int len = n ? MultiByteToWideChar(CP_UTF8, 0, (const char *)s, (int)n, NULL, 0) : 0;
    wchar_t *w = calloc((size_t)len + 1, sizeof *w);
    if (w && len) MultiByteToWideChar(CP_UTF8, 0, (const char *)s, (int)n, w, len);
    return w;
}

static void exe_path(wchar_t *out, DWORD cap) {
    DWORD n = GetModuleFileNameW(NULL, out, cap);
    if (n == 0 || n >= cap) out[0] = 0;
}

// ---- the listener: hotkey, tray icon, and other copies of apex ----

static volatile LONG g_events;
static DWORD g_ui_thread;
static HWND g_listener;
static HWND g_launcher;
static HANDLE g_listener_thread;
static HANDLE g_listener_ready;
static UINT g_summon_msg;
static UINT g_taskbar_msg;
static uint32_t g_mods, g_key;
static bool g_tray_wanted, g_tray_shown, g_held;

static UINT summon_message(void) { return RegisterWindowMessageW(L"ApexSummon"); }

// The launcher asks for events each time the toolkit's loop turns. A hotkey message turns it, as
// the toolkit queues those; it could drop any other just before it goes to sleep.
static void tell(LONG event) {
    InterlockedOr(&g_events, event);
    if (g_launcher) PostMessageW(g_launcher, WM_HOTKEY, 0, 0);
}

static bool down(int vk) { return (GetAsyncKeyState(vk) & 0x8000) != 0; }

// Every modifier asked for is down and every other one is up, so that Ctrl+Shift+Esc still opens
// Task Manager when the hotkey is Ctrl+Esc.
static bool chord(void) {
    return down(VK_MENU) == ((g_mods & 1u) != 0) && down(VK_CONTROL) == ((g_mods & 2u) != 0) &&
           down(VK_SHIFT) == ((g_mods & 4u) != 0) && (down(VK_LWIN) || down(VK_RWIN)) == ((g_mods & 8u) != 0);
}

// A hook rather than RegisterHotKey, because the shell takes Ctrl+Esc for itself.
static LRESULT CALLBACK on_key(int code, WPARAM wp, LPARAM lp) {
    const KBDLLHOOKSTRUCT *k = (const KBDLLHOOKSTRUCT *)lp;
    if (code == HC_ACTION && k->vkCode == g_key) {
        if ((wp == WM_KEYDOWN || wp == WM_SYSKEYDOWN) && chord()) {
            if (!g_held) tell(EV_SUMMON);
            g_held = true;
            return 1;
        }
        g_held = false;
    }
    return CallNextHookEx(NULL, code, wp, lp);
}

static void set_tray(HWND w, bool on) {
    NOTIFYICONDATAW n = { .cbSize = sizeof n, .hWnd = w, .uID = 1 };
    if (on && !g_tray_shown) {
        n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        n.uCallbackMessage = WM_TRAY;
        n.hIcon = LoadIconW(GetModuleHandleW(NULL), MAKEINTRESOURCEW(1));
        wcscpy(n.szTip, L"Apex");
        g_tray_shown = Shell_NotifyIconW(NIM_ADD, &n);
    } else if (!on && g_tray_shown) {
        Shell_NotifyIconW(NIM_DELETE, &n);
        g_tray_shown = false;
    }
}

static void tray_menu(HWND w) {
    HMENU m = CreatePopupMenu();
    if (!m) return;
    AppendMenuW(m, MF_STRING, EV_SUMMON, L"Open Apex");
    AppendMenuW(m, MF_STRING, EV_RELOAD, L"Reload");
    AppendMenuW(m, MF_STRING, EV_CONFIG, L"Open Config");
    AppendMenuW(m, MF_SEPARATOR, 0, NULL);
    AppendMenuW(m, MF_STRING, EV_QUIT, L"Quit");
    POINT p;
    GetCursorPos(&p);
    // Without the foreground, the menu would not close when the user clicks elsewhere.
    SetForegroundWindow(w);
    int picked = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, p.x, p.y, 0, w, NULL);
    DestroyMenu(m);
    if (picked) tell(picked);
}

static LRESULT CALLBACK on_message(HWND w, UINT msg, WPARAM wp, LPARAM lp) {
    if (msg == WM_TRAY) {
        if (lp == WM_LBUTTONUP) tell(EV_SUMMON);
        if (lp == WM_RBUTTONUP) tray_menu(w);
        return 0;
    }
    if (msg == WM_SET_TRAY) {
        g_tray_wanted = wp != 0;
        set_tray(w, g_tray_wanted);
        return 0;
    }
    if (msg == WM_CLOSE) {
        set_tray(w, false);
        DestroyWindow(w);
        return 0;
    }
    if (msg == WM_DESTROY) {
        PostQuitMessage(0);
        return 0;
    }
    if (g_summon_msg && msg == g_summon_msg) {
        tell(EV_SUMMON);
        return 0;
    }
    if (g_taskbar_msg && msg == g_taskbar_msg) {
        // Explorer restarted and forgot every tray icon.
        g_tray_shown = false;
        set_tray(w, g_tray_wanted);
        return 0;
    }
    return DefWindowProcW(w, msg, wp, lp);
}

static DWORD WINAPI run_listener(void *arg) {
    (void)arg;
    WNDCLASSW c = { .lpfnWndProc = on_message, .hInstance = GetModuleHandleW(NULL), .lpszClassName = LISTENER_CLASS };
    RegisterClassW(&c);
    g_summon_msg = summon_message();
    g_taskbar_msg = RegisterWindowMessageW(L"TaskbarCreated");
    HWND w = CreateWindowExW(WS_EX_TOOLWINDOW, LISTENER_CLASS, L"", WS_POPUP, 0, 0, 0, 0, NULL, NULL, c.hInstance, NULL);
    if (w) {
        // Windows drops messages from programs with fewer rights unless they are let in.
        ChangeWindowMessageFilterEx(w, g_summon_msg, MSGFLT_ALLOW, NULL);
        ChangeWindowMessageFilterEx(w, g_taskbar_msg, MSGFLT_ALLOW, NULL);
        set_tray(w, g_tray_wanted);
    }
    HHOOK hook = SetWindowsHookExW(WH_KEYBOARD_LL, on_key, c.hInstance, 0);
    g_listener = w;
    SetEvent(g_listener_ready);
    MSG m;
    while (w && GetMessageW(&m, NULL, 0, 0) > 0) DispatchMessageW(&m);
    if (hook) UnhookWindowsHookEx(hook);
    return 0;
}

// Asks an apex that is already running to show itself; 1 if there was one.
int32_t apex_win_summon_running(void) {
    HWND w = FindWindowW(LISTENER_CLASS, NULL);
    if (!w) return 0;
    DWORD pid = 0;
    GetWindowThreadProcessId(w, &pid);
    AllowSetForegroundWindow(pid);
    return PostMessageW(w, summon_message(), 0, 0) ? 1 : 0;
}

// Call on the thread that runs the event loop.
int32_t apex_win_begin(uint32_t mods, uint32_t key, uint32_t tray) {
    MSG m;
    PeekMessageW(&m, NULL, WM_USER, WM_USER, PM_NOREMOVE); // gives this thread its message queue
    g_ui_thread = GetCurrentThreadId();
    g_mods = mods;
    g_key = key;
    g_tray_wanted = tray != 0;
    g_listener_ready = CreateEventW(NULL, TRUE, FALSE, NULL);
    g_listener_thread = CreateThread(NULL, 0, run_listener, NULL, 0, NULL);
    if (!g_listener_ready || !g_listener_thread) return 0;
    WaitForSingleObject(g_listener_ready, INFINITE);
    return g_listener != NULL;
}

void apex_win_end(void) {
    if (g_listener) PostMessageW(g_listener, WM_CLOSE, 0, 0);
    if (g_listener_thread) WaitForSingleObject(g_listener_thread, 2000);
}

void apex_win_tray(uint32_t on) {
    if (g_listener) PostMessageW(g_listener, WM_SET_TRAY, on, 0);
}

// ---- the launcher's window ----

static BOOL CALLBACK match_launcher(HWND w, LPARAM out) {
    wchar_t title[8];
    GetWindowTextW(w, title, 8);
    if (wcscmp(title, L"Apex") != 0) return TRUE;
    *(HWND *)out = w;
    return FALSE;
}

static HWND launcher(void) {
    if (!IsWindow(g_launcher)) {
        g_launcher = NULL;
        EnumThreadWindows(g_ui_thread, match_launcher, (LPARAM)&g_launcher);
    }
    return g_launcher;
}

uint32_t apex_win_events(void) {
    launcher(); // so that `tell` has somewhere to post
    return (uint32_t)InterlockedExchange(&g_events, 0);
}

// Blurs what is behind the window. The documented backdrops need a window with a title bar, which
// the toolkit's panels do not have, so this is the older, undocumented way.
static void blur(HWND w) {
    struct { UINT state, flags, color, animation; } accent = { 3, 0, 0, 0 }; // ACCENT_ENABLE_BLURBEHIND
    struct { UINT attribute; void *data; SIZE_T size; } change = { 19, &accent, sizeof accent }; // WCA_ACCENT_POLICY
    typedef BOOL(WINAPI * set_fn)(HWND, void *);
    set_fn set = (set_fn)(void *)GetProcAddress(GetModuleHandleW(L"user32.dll"), "SetWindowCompositionAttribute");
    if (set) set(w, &change);
}

// Puts the window on the monitor the mouse is on, a fifth of the way down.
void apex_win_place(void) {
    HWND w = launcher();
    POINT p;
    MONITORINFO m = { .cbSize = sizeof m };
    if (!w || !GetCursorPos(&p) || !GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &m)) return;
    blur(w);
    RECT r;
    // Twice, as moving to a monitor with another scale changes the window's size.
    for (int i = 0; i < 2 && GetWindowRect(w, &r); i++) {
        SetWindowPos(w, HWND_TOPMOST, m.rcWork.left + (m.rcWork.right - m.rcWork.left - (r.right - r.left)) / 2,
                     m.rcWork.top + (m.rcWork.bottom - m.rcWork.top) / 5, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

// Takes the keyboard. Windows refuses that to a program the user was not just using, unless it
// shares its input queue with the one they were. Returns 1 once the window has it.
int32_t apex_win_focus(void) {
    HWND w = launcher();
    HWND was = GetForegroundWindow();
    if (!w || !IsWindowVisible(w)) return 0;
    if (w == was) return 1;
    if (SetForegroundWindow(w) && GetForegroundWindow() == w) return 1;
    // The wait Windows imposes on taking the foreground, put back below if it could be read.
    DWORD wait = 0;
    bool lifted = SystemParametersInfoW(SPI_GETFOREGROUNDLOCKTIMEOUT, 0, &wait, 0) &&
                  SystemParametersInfoW(SPI_SETFOREGROUNDLOCKTIMEOUT, 0, NULL, 0);
    DWORD theirs = was ? GetWindowThreadProcessId(was, NULL) : 0;
    bool joined = theirs && theirs != g_ui_thread && AttachThreadInput(g_ui_thread, theirs, TRUE);
    BringWindowToTop(w);
    SetForegroundWindow(w);
    SetActiveWindow(w);
    SetFocus(w);
    if (joined) AttachThreadInput(g_ui_thread, theirs, FALSE);
    if (GetForegroundWindow() != w) SetForegroundWindow(w);
    if (lifted) SystemParametersInfoW(SPI_SETFOREGROUNDLOCKTIMEOUT, 0, (void *)(uintptr_t)wait, 0);
    return GetForegroundWindow() == w;
}

int32_t apex_win_light_theme(void) {
    DWORD v = 0, n = sizeof v;
    LSTATUS s = RegGetValueW(HKEY_CURRENT_USER, L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
                             L"AppsUseLightTheme", RRF_RT_REG_DWORD, NULL, &v, &n);
    return s == ERROR_SUCCESS && v != 0;
}

// ---- starting things ----

static bool elevated(void) {
    HANDLE t;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &t)) return false;
    TOKEN_ELEVATION e = { 0 };
    DWORD n = 0;
    bool ok = GetTokenInformation(t, TokenElevation, &e, sizeof e, &n) && e.TokenIsElevated;
    CloseHandle(t);
    return ok;
}

static bool execute(const wchar_t *verb, const wchar_t *file, const wchar_t *args, const wchar_t *dir, int show) {
    return (INT_PTR)ShellExecuteW(NULL, verb, file, args && *args ? args : NULL, dir && *dir ? dir : NULL, show) > 32;
}

static VARIANT text_variant(const wchar_t *s) {
    VARIANT v;
    VariantInit(&v);
    v.vt = VT_BSTR;
    v.bstrVal = SysAllocString(s);
    return v;
}

// What an elevated program starts is elevated too. So the desktop's own Explorer, which runs as
// the user, is asked to do it: https://devblogs.microsoft.com/oldnewthing/20131118-00/?p=2643
static bool start_from_desktop(const wchar_t *file, const wchar_t *args, const wchar_t *dir, int show) {
    IShellWindows *windows = NULL;
    IDispatch *desktop = NULL, *background = NULL, *app = NULL;
    IServiceProvider *services = NULL;
    IShellBrowser *browser = NULL;
    IShellView *view = NULL;
    IShellFolderViewDual *dual = NULL;
    IShellDispatch2 *shell = NULL;
    HRESULT hr = CoCreateInstance(&CLSID_ShellWindows, NULL, CLSCTX_ALL, &IID_IShellWindows, (void **)&windows);
    if (SUCCEEDED(hr)) {
        VARIANT where = { 0 }, none = { 0 };
        where.vt = VT_I4;
        where.lVal = CSIDL_DESKTOP;
        long hwnd = 0;
        hr = IShellWindows_FindWindowSW(windows, &where, &none, SWC_DESKTOP, &hwnd, SWFO_NEEDDISPATCH, &desktop);
        // S_FALSE means there is no desktop window to ask.
        if (SUCCEEDED(hr) && !desktop) hr = E_FAIL;
    }
    if (SUCCEEDED(hr)) hr = IDispatch_QueryInterface(desktop, &IID_IServiceProvider, (void **)&services);
    if (SUCCEEDED(hr)) hr = IServiceProvider_QueryService(services, &SID_STopLevelBrowser, &IID_IShellBrowser, (void **)&browser);
    if (SUCCEEDED(hr)) hr = IShellBrowser_QueryActiveShellView(browser, &view);
    if (SUCCEEDED(hr)) hr = IShellView_GetItemObject(view, SVGIO_BACKGROUND, &IID_IDispatch, (void **)&background);
    if (SUCCEEDED(hr)) hr = IDispatch_QueryInterface(background, &IID_IShellFolderViewDual, (void **)&dual);
    if (SUCCEEDED(hr)) hr = IShellFolderViewDual_get_Application(dual, &app);
    if (SUCCEEDED(hr)) hr = IDispatch_QueryInterface(app, &IID_IShellDispatch2, (void **)&shell);
    if (SUCCEEDED(hr)) {
        BSTR f = SysAllocString(file);
        VARIANT a = text_variant(args), d = text_variant(dir), verb = text_variant(L"open"), s = { 0 };
        s.vt = VT_I4;
        s.lVal = show;
        hr = IShellDispatch2_ShellExecute(shell, f, a, d, verb, s);
        SysFreeString(f);
        VariantClear(&a);
        VariantClear(&d);
        VariantClear(&verb);
    }
    if (shell) IShellDispatch2_Release(shell);
    if (app) IDispatch_Release(app);
    if (dual) IShellFolderViewDual_Release(dual);
    if (background) IDispatch_Release(background);
    if (view) IShellView_Release(view);
    if (browser) IShellBrowser_Release(browser);
    if (services) IServiceProvider_Release(services);
    if (desktop) IDispatch_Release(desktop);
    if (windows) IShellWindows_Release(windows);
    return SUCCEEDED(hr);
}

// Starts a program with a command line, as the user or, with `admin`, as administrator.
int32_t apex_win_start(const uint8_t *file, uint64_t file_n, const uint8_t *args, uint64_t args_n,
                       const uint8_t *dir, uint64_t dir_n, uint32_t hidden, uint32_t admin) {
    CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    wchar_t *f = wide(file, file_n), *a = wide(args, args_n), *d = wide(dir, dir_n);
    int show = hidden ? SW_HIDE : SW_SHOWNORMAL;
    bool ok = false;
    if (f && a && d) {
        bool up = elevated();
        if (admin) ok = execute(up ? L"open" : L"runas", f, a, d, show);
        else ok = (up && start_from_desktop(f, a, d, show)) || execute(L"open", f, a, d, show);
    }
    free(f);
    free(a);
    free(d);
    return ok;
}

// Opens a link, file, folder or `shell:` name with whatever handles it.
int32_t apex_win_open(const uint8_t *target, uint64_t n) {
    CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    wchar_t *t = wide(target, n);
    if (!t) return 0;
    bool ok = false;
    size_t len = wcslen(t);
    wchar_t *quoted = calloc(len + 3, sizeof *quoted);
    // A second Explorer hands its argument to the desktop's own and exits, so what opens runs as
    // the user. A quote cannot be part of a path, and would end the argument early.
    if (quoted && !wcschr(t, L'"')) {
        swprintf(quoted, len + 3, L"\"%ls\"", t);
        ok = elevated() ? execute(L"open", L"explorer.exe", quoted, NULL, SW_SHOWNORMAL)
                        : execute(L"open", t, NULL, NULL, SW_SHOWNORMAL);
    }
    free(quoted);
    free(t);
    return ok;
}

// Starts this program again as administrator: 1 if that worked and this copy should go, 0 if it
// already is one or the user said no.
int32_t apex_win_elevate(const uint8_t *args, uint64_t n) {
    if (elevated()) return 0;
    wchar_t exe[1024];
    exe_path(exe, 1024);
    wchar_t *a = wide(args, n);
    bool ok = a && exe[0] && execute(L"runas", exe, a, NULL, SW_SHOWNORMAL);
    free(a);
    return ok;
}

// ---- programs and icons ----

// Icon extraction can deadlock on a single-threaded COM thread that is not pumping messages, so
// the shell is questioned from a thread of its own.
static void off_thread(LPTHREAD_START_ROUTINE fn, void *arg) {
    HANDLE t = CreateThread(NULL, 0, fn, arg, 0, NULL);
    if (!t) return;
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
}

struct listing { uint8_t *out; uint64_t cap, len; };

// Adds `text` and `end`, or nothing when it does not fit.
static bool put(struct listing *l, const wchar_t *text, char end) {
    int n = WideCharToMultiByte(CP_UTF8, 0, text, -1, NULL, 0, NULL, NULL);
    if (n <= 1 || l->len + (uint64_t)n > l->cap) return false;
    WideCharToMultiByte(CP_UTF8, 0, text, -1, (char *)l->out + l->len, n, NULL, NULL);
    l->len += (uint64_t)n;
    l->out[l->len - 1] = (uint8_t)end;
    return true;
}

static DWORD WINAPI list_apps(void *arg) {
    struct listing *l = arg;
    CoInitializeEx(NULL, COINIT_MULTITHREADED | COINIT_DISABLE_OLE1DDE);
    IShellItem *folder = NULL;
    IEnumShellItems *items = NULL;
    if (SUCCEEDED(SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, NULL, &IID_IShellItem, (void **)&folder)) &&
        SUCCEEDED(IShellItem_BindToHandler(folder, NULL, &BHID_EnumItems, &IID_IEnumShellItems, (void **)&items))) {
        IShellItem *item = NULL;
        while (IEnumShellItems_Next(items, 1, &item, NULL) == S_OK) {
            wchar_t *id = NULL, *name = NULL;
            uint64_t start = l->len;
            if (SUCCEEDED(IShellItem_GetDisplayName(item, SIGDN_PARENTRELATIVEPARSING, &id)) &&
                SUCCEEDED(IShellItem_GetDisplayName(item, SIGDN_NORMALDISPLAY, &name)) &&
                !(put(l, id, '\t') && put(l, name, '\n'))) {
                l->len = start;
            }
            CoTaskMemFree(id);
            CoTaskMemFree(name);
            IShellItem_Release(item);
        }
    }
    if (items) IEnumShellItems_Release(items);
    if (folder) IShellItem_Release(folder);
    CoUninitialize();
    return 0;
}

// The Start menu's programs as `id TAB name LF` lines; returns how many bytes that took.
uint64_t apex_win_apps(uint8_t *out, uint64_t cap) {
    struct listing l = { out, cap, 0 };
    off_thread(list_apps, &l);
    return l.len;
}

struct icon { wchar_t *name; uint8_t *out; int side; bool ok; };

static bool copy_pixels(HBITMAP bmp, struct icon *i) {
    BITMAP b;
    if (!GetObjectW(bmp, sizeof b, &b) || b.bmWidth <= 0 || b.bmHeight <= 0 || b.bmWidth > i->side || b.bmHeight > i->side) return false;
    BITMAPINFO info = { .bmiHeader = { .biSize = sizeof(BITMAPINFOHEADER), .biWidth = b.bmWidth, .biHeight = -b.bmHeight, .biPlanes = 1, .biBitCount = 32 } };
    uint8_t *src = calloc((size_t)b.bmWidth * (size_t)b.bmHeight, 4);
    if (!src) return false;
    HDC dc = GetDC(NULL);
    bool ok = GetDIBits(dc, bmp, 0, (UINT)b.bmHeight, src, &info, DIB_RGB_COLORS) != 0;
    ReleaseDC(NULL, dc);
    bool opaque = true;
    for (long p = 0; p < b.bmWidth * b.bmHeight; p++) opaque = opaque && src[p * 4 + 3] == 0;
    memset(i->out, 0, (size_t)i->side * (size_t)i->side * 4);
    long left = (i->side - b.bmWidth) / 2, top = (i->side - b.bmHeight) / 2;
    for (long y = 0; ok && y < b.bmHeight; y++) {
        for (long x = 0; x < b.bmWidth; x++) {
            const uint8_t *s = src + (y * b.bmWidth + x) * 4;
            uint8_t *d = i->out + ((y + top) * i->side + x + left) * 4;
            // Blue first and multiplied by alpha there, red first and plain here.
            unsigned a = opaque ? 255u : s[3];
            for (int c = 0; c < 3 && a; c++) {
                unsigned v = s[2 - c] * 255u / a;
                d[c] = (uint8_t)(v > 255u ? 255u : v);
            }
            d[3] = (uint8_t)a;
        }
    }
    free(src);
    return ok;
}

static DWORD WINAPI read_icon(void *arg) {
    struct icon *i = arg;
    CoInitializeEx(NULL, COINIT_MULTITHREADED | COINIT_DISABLE_OLE1DDE);
    IShellItemImageFactory *f = NULL;
    HBITMAP bmp = NULL;
    if (SUCCEEDED(SHCreateItemFromParsingName(i->name, NULL, &IID_IShellItemImageFactory, (void **)&f))) {
        SIZE size = { i->side, i->side };
        if (SUCCEEDED(IShellItemImageFactory_GetImage(f, size, SIIGBF_ICONONLY, &bmp))) i->ok = copy_pixels(bmp, i);
        IShellItemImageFactory_Release(f);
    }
    if (bmp) DeleteObject(bmp);
    CoUninitialize();
    return 0;
}

// The icon of a path or `shell:` name into `side` by `side` RGBA pixels.
int32_t apex_win_icon(const uint8_t *name, uint64_t n, uint32_t side, uint8_t *out, uint64_t cap) {
    struct icon i = { wide(name, n), out, (int)side, false };
    if (i.name && cap >= (uint64_t)side * side * 4u) off_thread(read_icon, &i);
    free(i.name);
    return i.ok;
}

// ---- the Start menu entry and starting at sign-in ----

static bool schtasks(const wchar_t *args) {
    wchar_t line[2048];
    if (swprintf(line, 2048, L"schtasks.exe %ls", args) < 0) return false;
    STARTUPINFOW si = { .cb = sizeof si };
    PROCESS_INFORMATION pi;
    if (!CreateProcessW(NULL, line, NULL, NULL, FALSE, CREATE_NO_WINDOW, NULL, NULL, &si, &pi)) return false;
    DWORD code = 1;
    WaitForSingleObject(pi.hProcess, 30000);
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    return code == 0;
}

// The defaults of `schtasks /sc onlogon` do not suit a program that stays: it would not start on
// battery, would stop when unplugged, and would be ended after three days.
static const wchar_t TASK_XML[] =
    L"\xFEFF<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n"
    L"<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">"
    L"<Triggers><LogonTrigger /></Triggers>"
    L"<Principals><Principal id=\"Author\"><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>"
    L"<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>"
    L"<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"
    L"<ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>4</Priority></Settings>"
    L"<Actions Context=\"Author\"><Exec><Command>%ls</Command><Arguments>daemon</Arguments></Exec></Actions></Task>";

static void start_at_logon(const wchar_t *exe, bool on) {
    if (!on) {
        if (schtasks(L"/query /tn \"" TASK_NAME L"\"")) schtasks(L"/delete /tn \"" TASK_NAME L"\" /f");
        return;
    }
    wchar_t escaped[2048];
    size_t n = 0;
    for (const wchar_t *c = exe; *c && n < 2040; c++) {
        // `<` and `>` cannot be in a file name.
        if (*c == L'&') n += (size_t)swprintf(escaped + n, 2048 - n, L"&amp;");
        else escaped[n++] = *c;
    }
    escaped[n] = 0;
    wchar_t xml[4096], dir[MAX_PATH], path[MAX_PATH], args[1024];
    int len = swprintf(xml, 4096, TASK_XML, escaped);
    if (len < 0 || !GetTempPathW(MAX_PATH, dir) || !GetTempFileNameW(dir, L"apx", 0, path)) return;
    HANDLE f = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (f == INVALID_HANDLE_VALUE) return;
    DWORD wrote = 0;
    WriteFile(f, xml, (DWORD)len * 2u, &wrote, NULL);
    CloseHandle(f);
    swprintf(args, 1024, L"/create /tn \"" TASK_NAME L"\" /xml \"%ls\" /f", path);
    schtasks(args);
    DeleteFileW(path);
}

static void start_menu_entry(const wchar_t *exe, bool on) {
    wchar_t *programs = NULL, path[1024];
    HRESULT hr = SHGetKnownFolderPath(&FOLDERID_Programs, 0, NULL, &programs);
    int n = SUCCEEDED(hr) ? swprintf(path, 1024, L"%ls\\Apex.lnk", programs) : -1;
    CoTaskMemFree(programs);
    if (n < 0) return;
    if (!on) {
        DeleteFileW(path);
        return;
    }
    IShellLinkW *link = NULL;
    IPersistFile *file = NULL;
    if (SUCCEEDED(CoCreateInstance(&CLSID_ShellLink, NULL, CLSCTX_INPROC_SERVER, &IID_IShellLinkW, (void **)&link))) {
        IShellLinkW_SetPath(link, exe);
        IShellLinkW_SetDescription(link, L"Apex launcher");
        if (SUCCEEDED(IShellLinkW_QueryInterface(link, &IID_IPersistFile, (void **)&file))) {
            IPersistFile_Save(file, path, TRUE);
            IPersistFile_Release(file);
        }
        IShellLinkW_Release(link);
    }
}

static DWORD WINAPI setup(void *arg) {
    uintptr_t flags = (uintptr_t)arg;
    CoInitializeEx(NULL, COINIT_MULTITHREADED | COINIT_DISABLE_OLE1DDE);
    wchar_t exe[1024];
    exe_path(exe, 1024);
    if (exe[0]) {
        start_menu_entry(exe, (flags & 1u) != 0);
        start_at_logon(exe, (flags & 2u) != 0);
    }
    CoUninitialize();
    return 0;
}

// Makes the Start menu entry and sign-in task match the config, in the background.
void apex_win_setup(uint32_t start_menu, uint32_t at_logon) {
    HANDLE t = CreateThread(NULL, 0, setup, (void *)(uintptr_t)((start_menu ? 1u : 0u) | (at_logon ? 2u : 0u)), 0, NULL);
    if (t) CloseHandle(t);
}
