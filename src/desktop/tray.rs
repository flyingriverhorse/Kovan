//! The icon next to the clock, the talk hotkey that works everywhere, hiding and showing the window,
//! and starting with Windows.

#![allow(clippy::missing_const_for_thread_local)] // (it is const; on this target clippy does not see it)

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::Call;

const CLASS: PCWSTR = w!("KovanTray");
const FROM_ICON: u32 = WM_APP + 1;
const SHOW: u32 = WM_APP + 2;
const REFRESH: u32 = WM_APP + 3;
const BALLOON: u32 = WM_APP + 4;

#[derive(Default)]
struct Wanted {
    key: String,
    tip: String,
    /// Menu: open, talk, quit.
    menu: [String; 3],
    balloon: (String, String),
}

pub struct Tray {
    window: Arc<AtomicIsize>,
    wanted: Arc<Mutex<Wanted>>,
    /// Could the hotkey be taken (another program may hold it).
    pub key_works: Arc<AtomicBool>,
}

struct Inside {
    wanted: Arc<Mutex<Wanted>>,
    key_works: Arc<AtomicBool>,
    on: Box<dyn Fn(Call)>,
    icon: HICON,
    key: RefCell<String>,
    back: u32,
    held: Cell<bool>,
}
thread_local! {
    static INSIDE: RefCell<Option<Rc<Inside>>> = const { RefCell::new(None) };
}

/// A handle to the state; no Windows call is made while it is borrowed. (While a call to the shell
/// waits, new messages may enter this window: a second borrow there would close
/// the whole program.)
fn inside() -> Option<Rc<Inside>> {
    INSIDE.with(|i| i.try_borrow().ok().and_then(|i| i.clone()))
}

fn put(text: &str, place: &mut [u16]) {
    let most = place.len() - 1;
    for (slot, unit) in place.iter_mut().zip(text.encode_utf16().take(most).chain(Some(0))) {
        *slot = unit;
    }
}

fn about(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: 1, ..Default::default() }
}

/// "ctrl+shift+space" -> keys.
fn keys_of(text: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut with = MOD_NOREPEAT;
    let mut code = None;
    for part in text.split('+') {
        match part {
            "ctrl" => with |= MOD_CONTROL,
            "shift" => with |= MOD_SHIFT,
            "alt" => with |= MOD_ALT,
            "space" => code = Some(VK_SPACE.0 as u32),
            f if f.len() > 1 && f.starts_with('f') => code = f[1..].parse::<u32>().ok().filter(|n| (1..=24).contains(n)).map(|n| 0x6f + n),
            one if one.len() == 1 => code = Some(one.to_uppercase().as_bytes()[0] as u32),
            _ => return None,
        }
    }
    Some((with, code?))
}

impl Tray {
    /// `icon`: square RGBA. `on` is called from another thread.
    pub fn start(icon: (Vec<u8>, i32), on: impl Fn(Call) + Send + 'static) -> Tray {
        let tray = Tray { window: Arc::default(), wanted: Arc::default(), key_works: Arc::new(AtomicBool::new(true)) };
        let (window, wanted, key_works) = (tray.window.clone(), tray.wanted.clone(), tray.key_works.clone());
        std::thread::spawn(move || unsafe {
            let us: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let (rgba, side) = icon;
            let colors: Vec<u8> = rgba.chunks_exact(4).flat_map(|c| [c[2], c[1], c[0], c[3]]).collect();
            let mask = vec![0u8; (side * side / 8) as usize];
            let icon = CreateIcon(Some(us), side, side, 1, 32, mask.as_ptr(), colors.as_ptr()).unwrap_or_default();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(hear), hInstance: us, lpszClassName: CLASS, ..Default::default() });
            let Ok(made) = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, w!(""), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(us), None) else {
                return;
            };
            let back = RegisterWindowMessageW(w!("TaskbarCreated"));
            INSIDE.set(Some(Rc::new(Inside {
                wanted,
                key_works,
                on: Box::new(on),
                icon,
                key: RefCell::default(),
                back,
                held: Cell::new(false),
            })));
            window.store(made.0 as isize, Ordering::SeqCst);
            add(made);
            refresh(made);
            #[cfg(feature = "wine")]
            SetTimer(Some(made), 1, 50, None);
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                DispatchMessageW(&message);
            }
        });
        tray
    }

    fn post(&self, message: u32) {
        let window = self.window.load(Ordering::SeqCst);
        if window != 0 {
            let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), message, WPARAM(0), LPARAM(0)) };
        }
    }

    /// The hotkey, the tooltip and the texts of the menu (open, talk, quit).
    pub fn set(&self, key: &str, tip: &str, menu: [&str; 3]) {
        {
            let mut wanted = self.wanted.lock().unwrap();
            (wanted.key, wanted.tip, wanted.menu) = (key.into(), tip.into(), menu.map(String::from));
        }
        self.post(REFRESH);
    }

    pub fn say(&self, title: &str, text: &str) {
        self.wanted.lock().unwrap().balloon = (title.into(), text.into());
        self.post(BALLOON);
    }

    pub fn remove(&self) {
        let window = self.window.load(Ordering::SeqCst);
        if window != 0 {
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &about(HWND(window as *mut _))) };
        }
    }
}

unsafe fn add(window: HWND) {
    let Some(inside) = inside() else { return };
    let mut icon = about(window);
    icon.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    icon.uCallbackMessage = FROM_ICON;
    icon.hIcon = inside.icon;
    put("Kovan", &mut icon.szTip);
    let _ = Shell_NotifyIconW(NIM_ADD, &icon);
}

unsafe fn refresh(window: HWND) {
    let Some(inside) = inside() else { return };
    let (key, tip) = match inside.wanted.lock() {
        Ok(wanted) => (wanted.key.clone(), wanted.tip.clone()),
        Err(_) => return,
    };
    let mut icon = about(window);
    icon.uFlags = NIF_TIP;
    put(if tip.is_empty() { "Kovan" } else { &tip }, &mut icon.szTip);
    let _ = Shell_NotifyIconW(NIM_MODIFY, &icon);
    if inside.key.replace(key.clone()) != key {
        #[cfg(not(feature = "wine"))]
        {
            let _ = UnregisterHotKey(Some(window), 1);
            let works = keys_of(&key).is_none_or(|(with, code)| RegisterHotKey(Some(window), 1, with, code).is_ok());
            inside.key_works.store(works, Ordering::SeqCst);
        }
    }
}

fn tell(call: Call) {
    if let Some(inside) = inside() {
        (inside.on)(call);
    }
}

/// If an error crosses this border Windows closes the program silently: it is stopped and logged here.
unsafe extern "system" fn hear(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    std::panic::catch_unwind(|| listen(window, message, wide, long)).unwrap_or(LRESULT(0))
}

unsafe fn listen(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    match message {
        FROM_ICON => match long.0 as u32 & 0xffff {
            WM_LBUTTONUP => tell(Call::Show),
            WM_RBUTTONUP | WM_CONTEXTMENU => menu(window),
            _ => {}
        },
        SHOW => {
            tell(Call::Show);
            // If the window is frozen, a second instance should notice and take its place.
            return LRESULT(if alive() { ALIVE } else { 0 });
        }
        REFRESH => refresh(window),
        BALLOON => {
            let text = inside().and_then(|i| i.wanted.lock().ok().map(|w| w.balloon.clone()));
            if let Some((title, text)) = text {
                let mut icon = about(window);
                icon.uFlags = NIF_INFO;
                put(&title, &mut icon.szInfoTitle);
                put(&text, &mut icon.szInfo);
                let _ = Shell_NotifyIconW(NIM_MODIFY, &icon);
            }
        }
        WM_HOTKEY => tell(Call::Talk),
        WM_TIMER => {
            // Only in tests under Wine: the keys are watched instead of registering the hotkey.
            let pressed = inside().is_some_and(|inside| {
                let Some((with, code)) = keys_of(&inside.key.borrow()) else { return false };
                let down = |k: u32| GetAsyncKeyState(k as i32) < 0;
                let all = down(code)
                    && (with.0 & MOD_CONTROL.0 == 0 || down(VK_CONTROL.0 as u32))
                    && (with.0 & MOD_SHIFT.0 == 0 || down(VK_SHIFT.0 as u32));
                all && !inside.held.replace(all) || !all && inside.held.replace(false) && false
            });
            if pressed {
                tell(Call::Talk);
            }
        }
        WM_ENDSESSION | WM_CLOSE => {}
        other if inside().is_some_and(|i| i.back == other) => {
            add(window); // Explorer restarted: the icon is gone
            refresh(window);
        }
        _ => return DefWindowProcW(window, message, wide, long),
    }
    LRESULT(0)
}

unsafe fn menu(window: HWND) {
    let Some(names) = inside().and_then(|i| i.wanted.lock().ok().map(|w| w.menu.clone())) else { return };
    let Ok(menu) = CreatePopupMenu() else { return };
    for (n, name) in names.iter().enumerate() {
        if n == 2 {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        }
        let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let _ = AppendMenuW(menu, MF_STRING, n + 1, PCWSTR(name.as_ptr()));
    }
    let mut at = POINT::default();
    let _ = GetCursorPos(&mut at);
    let _ = SetForegroundWindow(window); // (otherwise the menu does not close on a click outside)
    let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, window, None);
    let _ = DestroyMenu(menu);
    match chosen.0 {
        1 => tell(Call::Show),
        2 => tell(Call::Talk),
        3 => tell(Call::Quit),
        _ => {}
    }
}

const ALIVE: isize = 77;
static LAST_FRAME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn clock() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

/// The interface calls this in every frame: it shows whether it is frozen.
pub fn beat() {
    LAST_FRAME.store(clock(), Ordering::Relaxed);
}

fn alive() -> bool {
    // (Even while hidden a frame is drawn every five seconds.)
    clock().saturating_sub(LAST_FRAME.load(Ordering::Relaxed)) < 25_000
}

/// If Kovan is already open, shows its window. If that one is frozen, closes it: this one takes its place.
pub fn already_open() -> bool {
    unsafe {
        let Ok(other) = FindWindowW(CLASS, PCWSTR::null()) else { return false };
        let mut process = 0;
        GetWindowThreadProcessId(other, Some(&mut process));
        let _ = AllowSetForegroundWindow(process);
        let mut answer = 0usize;
        let sent = SendMessageTimeoutW(other, SHOW, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 4_000, Some(&mut answer));
        if sent.0 != 0 && answer as isize == ALIVE {
            return true;
        }
        crate::store::crash("the Kovan that was open did not answer and was closed");
        use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
        if let Ok(old) = OpenProcess(PROCESS_TERMINATE, false, process) {
            let _ = TerminateProcess(old, 1);
            let _ = CloseHandle(old);
        }
        std::thread::sleep(std::time::Duration::from_millis(600));
        false
    }
}

/// The only place left to say it when the window could not be opened.
pub fn say_plainly(text: &str) {
    let text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), w!("Kovan"), MB_OK | MB_ICONERROR | MB_SETFOREGROUND) };
}

/// After an update: waits for the old Kovan to close.
pub fn wait_for_the_old() {
    for _ in 0..100 {
        if unsafe { FindWindowW(CLASS, PCWSTR::null()) }.is_err() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

// --- Kovan's window ------------------------------------------------------------------------------

fn main_window() -> Option<HWND> {
    static FOUND: AtomicIsize = AtomicIsize::new(0);
    // (Only a list is kept in the function Windows calls: an error there would close the program.)
    unsafe extern "system" fn each(window: HWND, all: LPARAM) -> BOOL {
        (*(all.0 as *mut Vec<isize>)).push(window.0 as isize);
        true.into()
    }
    unsafe {
        let known = HWND(FOUND.load(Ordering::Relaxed) as *mut _);
        if !known.is_invalid() && IsWindow(Some(known)).as_bool() {
            return Some(known);
        }
        let mut all: Vec<isize> = vec![];
        let _ = EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize));
        let ours = |window: &isize| {
            let window = HWND(*window as *mut _);
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            let mut class = [0u16; 64];
            let count = GetClassNameW(window, &mut class);
            // (Not the windows of the icon and the light.)
            if process != std::process::id() || super::text_in(&class, count).starts_with("Kovan") {
                return false;
            }
            let mut title = [0u16; 64];
            let count = GetWindowTextW(window, &mut title);
            super::text_in(&title, count) == "Kovan"
        };
        let found = all.into_iter().find(ours).unwrap_or(0);
        FOUND.store(found, Ordering::Relaxed);
        (found != 0).then_some(HWND(found as *mut _))
    }
}

/// Show it, but do not bring it to the front.
pub fn show_hidden() {
    if let Some(window) = main_window() {
        unsafe {
            let mut rect = RECT::default();
            let _ = GetWindowRect(window, &mut rect);
            if rect.left < -15_000 && !IsIconic(window).as_bool() {
                // It was off the screen when started hidden: put it in the middle.
                let (wide, high) = (rect.right - rect.left, rect.bottom - rect.top);
                let (screen_wide, screen_high) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
                let _ = SetWindowPos(
                    window,
                    None,
                    ((screen_wide - wide) / 2).max(0),
                    ((screen_high - high) / 2 - 20).max(0),
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            let _ = ShowWindow(window, if IsIconic(window).as_bool() { SW_RESTORE } else { SW_SHOW });
        }
    }
}

pub fn show_self() {
    show_hidden();
    super::raise_self();
}

pub fn hide_self() {
    if let Some(window) = main_window() {
        let _ = unsafe { ShowWindow(window, SW_HIDE) };
    }
}

pub fn is_hidden() -> bool {
    main_window().is_some_and(|window| unsafe { !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() })
}

/// Windows does not tell a hidden or minimised window to draw, and the interface handles no events either.
/// A size message makes it run once even while invisible.
pub fn nudge() {
    let _ = std::panic::catch_unwind(nudge_now); // (the waking thread must not die of an error)
}

fn nudge_now() {
    let Some(window) = main_window() else { return };
    unsafe {
        if IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() {
            return;
        }
        let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let _ = GetWindowPlacement(window, &mut place);
        let zoomed = IsZoomed(window).as_bool() || (place.flags & WPF_RESTORETOMAXIMIZED) == WPF_RESTORETOMAXIMIZED;
        let mut rect = RECT::default();
        let _ = GetClientRect(window, &mut rect);
        let (wide, high) = if rect.right > 0 && rect.bottom > 0 { (rect.right, rect.bottom) } else { (900, 760) };
        let _ = PostMessageW(
            Some(window),
            WM_SIZE,
            WPARAM(if zoomed { SIZE_MAXIMIZED } else { SIZE_RESTORED } as usize),
            LPARAM((wide | high << 16) as isize),
        );
    }
}

// --- starting with Windows -----------------------------------------------------------------------

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn starts_with_windows() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, w!("Kovan"), RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

pub fn start_with_windows(on: bool) -> Result<(), String> {
    unsafe {
        if !on {
            let gone = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Kovan"));
            return if gone.is_ok() || gone == ERROR_FILE_NOT_FOUND { Ok(()) } else { Err(gone.to_hresult().message()) };
        }
        let here = std::env::current_exe().map_err(|e| e.to_string())?;
        let line: Vec<u16> = format!("\"{}\" --tray", here.display()).encode_utf16().chain(Some(0)).collect();
        RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("Kovan"), REG_SZ.0, Some(line.as_ptr() as *const _), (line.len() * 2) as u32)
            .ok()
            .map_err(|e| e.message())
    }
}
