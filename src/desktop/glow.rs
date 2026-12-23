//! A faint light on the edges of the screens while Kovan works: clicks pass through it, and it does not
//! appear in the screenshots Kovan takes.

use super::Glow;
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use windows::core::{w, BOOL};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::*;

static WANTED: AtomicU8 = AtomicU8::new(0);
static SHOWN: AtomicU32 = AtomicU32::new(0);

/// The state of the light. Its own thread is started at the first request.
pub fn glow(state: Glow) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    WANTED.store(state as u8, Ordering::Relaxed);
    if state != Glow::Off {
        ONCE.call_once(|| drop(std::thread::spawn(|| unsafe { live() })));
    }
}

/// The number of strips visible now (for the self-test).
pub fn glow_shown() -> u32 {
    SHOWN.load(Ordering::Relaxed)
}

struct Strip {
    window: HWND,
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    bits: *mut u32,
    at: POINT,
    size: SIZE,
    /// The brightness of a pixel by its distance from the edge, 0-255.
    light: Vec<u8>,
}

impl Strip {
    unsafe fn new(us: HINSTANCE, monitor: RECT, part: RECT, thick: i32) -> Option<Strip> {
        let size = SIZE { cx: part.right - part.left, cy: part.bottom - part.top };
        let window = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("KovanGlow"),
            w!(""),
            WS_POPUP,
            part.left,
            part.top,
            size.cx,
            size.cy,
            None,
            None,
            Some(us),
            None,
        )
        .ok()?;
        let _ = SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE);
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        SelectObject(memory, bitmap.into());
        let mut light = Vec::with_capacity((size.cx * size.cy) as usize);
        for y in part.top..part.bottom {
            for x in part.left..part.right {
                // The light of each edge falls separately; in the corner the two blend softly.
                let fall = |far: i32| {
                    let t = 1.0 - (far as f32 / thick as f32).min(1.0);
                    t * t * t
                };
                let dark = [x - monitor.left, monitor.right - 1 - x, y - monitor.top, monitor.bottom - 1 - y]
                    .map(|d| 1.0 - fall(d))
                    .iter()
                    .product::<f32>();
                light.push(((1.0 - dark) * 255.0) as u8);
            }
        }
        Some(Strip { window, screen, memory, bitmap, bits: bits as *mut u32, at: POINT { x: part.left, y: part.top }, size, light })
    }

    /// Paints a colour on the strip (with premultiplied alpha).
    unsafe fn paint(&self, [r, g, b]: [u32; 3], most: f32) {
        let pixels = std::slice::from_raw_parts_mut(self.bits, self.light.len());
        for (pixel, light) in pixels.iter_mut().zip(&self.light) {
            let a = (*light as f32 * most) as u32;
            *pixel = a << 24 | (r * a / 255) << 16 | (g * a / 255) << 8 | (b * a / 255);
        }
    }

    unsafe fn show(&self, strength: u8) {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: strength,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        let _ = UpdateLayeredWindow(
            self.window,
            Some(self.screen),
            Some(&self.at),
            Some(&self.size),
            Some(self.memory),
            Some(&POINT::default()),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.window);
            let _ = DeleteDC(self.memory);
            let _ = DeleteObject(self.bitmap.into());
            ReleaseDC(None, self.screen);
        }
    }
}

unsafe fn monitors() -> Vec<RECT> {
    unsafe extern "system" fn each(_: HMONITOR, _: HDC, rect: *mut RECT, list: LPARAM) -> BOOL {
        (*(list.0 as *mut Vec<RECT>)).push(*rect);
        true.into()
    }
    let mut all: Vec<RECT> = vec![];
    let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut all as *mut _ as isize));
    all
}

unsafe fn strips(us: HINSTANCE, monitors: &[RECT]) -> Vec<Strip> {
    let thick = (26.0 * GetDpiForSystem().max(96) as f32 / 96.0) as i32;
    let mut all = vec![];
    for m in monitors {
        for part in [
            RECT { bottom: m.top + thick, ..*m },
            RECT { top: m.bottom - thick, ..*m },
            RECT { top: m.top + thick, bottom: m.bottom - thick, right: m.left + thick, ..*m },
            RECT { top: m.top + thick, bottom: m.bottom - thick, left: m.right - thick, ..*m },
        ] {
            all.extend(Strip::new(us, *m, part, thick));
        }
    }
    all
}

unsafe fn live() {
    let us: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
    unsafe extern "system" fn hear(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
        DefWindowProcW(window, message, wide, long)
    }
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(hear), hInstance: us, lpszClassName: w!("KovanGlow"), ..Default::default() });
    let mut all: Vec<Strip> = vec![];
    let mut known: Vec<RECT> = vec![];
    let (mut strength, mut painted, mut time) = (0f32, 0u8, 0f32);
    loop {
        let wanted = WANTED.load(Ordering::Relaxed);
        if wanted == 0 && strength <= 0.0 {
            if !all.is_empty() {
                all.clear();
                SHOWN.store(0, Ordering::Relaxed);
            }
            std::thread::sleep(std::time::Duration::from_millis(80));
            continue;
        }
        let now = monitors();
        if all.is_empty() || now != known {
            all.clear();
            all = strips(us, &now);
            known = now;
            painted = 0;
            SHOWN.store(all.len() as u32, Ordering::Relaxed);
            for strip in &all {
                let _ = ShowWindow(strip.window, SW_SHOWNOACTIVATE);
            }
        }
        if wanted != 0 && wanted != painted {
            let (color, most) = match wanted {
                w if w == Glow::Soft as u8 => ([240, 178, 62], 0.32),
                w if w == Glow::Watch as u8 => ([226, 86, 72], 0.6),
                _ => ([240, 178, 62], 0.62),
            };
            all.iter().for_each(|s| s.paint(color, most));
            painted = wanted;
        }
        strength = if wanted == 0 { strength - 0.14 } else { (strength + 0.10).min(1.0) };
        time += 0.05;
        // Clear while it waits for you, breathing very faintly while it works.
        let depth = if wanted == Glow::Call as u8 { 0.45 } else { 0.14 };
        let speed = if wanted == Glow::Call as u8 { 5.0 } else { 1.8 };
        let breath = 1.0 - depth * (0.5 + 0.5 * (time * speed).cos());
        all.iter().for_each(|s| s.show((strength.max(0.0) * breath * 255.0) as u8));
        let mut message = MSG::default();
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}
