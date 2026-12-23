//! Keeps sending messages to the window of Kovan's tray icon while Kovan starts, as the shell and other programs do on Windows.
#[cfg(windows)]
fn main() {
    use windows::{
        core::*,
        Win32::{Foundation::*, UI::WindowsAndMessaging::*},
    };
    let began = std::time::Instant::now();
    let (mut sent, mut seen) = (0u64, false);
    while began.elapsed().as_secs() < 14 {
        unsafe {
            match FindWindowW(w!("KovanTray"), PCWSTR::null()) {
                Ok(window) => {
                    seen = true;
                    for _ in 0..200 {
                        let mut text = [0u16; 8];
                        SendMessageTimeoutW(window, WM_GETTEXT, WPARAM(8), LPARAM(text.as_mut_ptr() as isize), SMTO_NORMAL, 50, None);
                        SendMessageTimeoutW(window, WM_SETTINGCHANGE, WPARAM(0), LPARAM(0), SMTO_NORMAL, 50, None);
                        sent += 2;
                    }
                }
                Err(_) if seen => {
                    println!("{:.1} s: the window is gone ({sent} messages)", began.elapsed().as_secs_f32());
                    return;
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_micros(200)),
            }
        }
    }
    println!("still standing ({sent} messages)");
}
#[cfg(not(windows))]
fn main() {}
