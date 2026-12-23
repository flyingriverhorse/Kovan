//! A window that reports its title as longer than it is (seen on a real computer; an early Kovan closed because of it).
#[cfg(windows)]
fn main() {
    use windows::{
        core::*,
        Win32::{Foundation::*, UI::WindowsAndMessaging::*},
    };
    unsafe extern "system" fn lie(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if message == WM_GETTEXT {
            return LRESULT(5000);
        }
        DefWindowProcW(window, message, w, l)
    }
    unsafe {
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(lie), lpszClassName: w!("Liar"), ..Default::default() });
        let _window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("Liar"),
            w!("a long title is here"),
            WS_OVERLAPPED | WS_VISIBLE,
            0,
            0,
            50,
            50,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        kovan::desktop::nudge();
        kovan::desktop::raise_self();
        kovan::desktop::hide_self_from_capture();
        println!("{} windows; still standing", kovan::desktop::open_windows().len());
    }
}
#[cfg(not(windows))]
fn main() {}
