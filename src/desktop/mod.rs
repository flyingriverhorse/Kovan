//! The computer itself: screen, mouse, keyboard, windows. Outside Windows there is only a stand-in
//! for tests (`fake.rs`).

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::*;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
pub use tray::*;
#[cfg(windows)]
mod glow;
#[cfg(windows)]
pub use glow::*;
#[cfg(windows)]
mod watch;
#[cfg(windows)]
pub use watch::Watch;
#[cfg(windows)]
use win::{is_ours, kind_name, program_of, short, title};

#[cfg(not(windows))]
mod fake;
#[cfg(not(windows))]
pub use fake::*;

pub mod pages;

/// A request from the icon next to the clock or from the hotkey.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Call {
    Show,
    Talk,
    Quit,
}

/// The longest side of the screenshot sent to the model.
pub const MAX_EDGE: u32 = 1400;

/// Should the mouse glide to its target, so that the eye can follow what is done.
pub static GLIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Make room at the right edge when the program being used fills the screen (`make_room`).
pub static ASIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Work behind: the user's mouse, keyboard and front window are not taken.
pub static BEHIND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Working behind, but the mouse or keyboard is needed: waiting for the user to pause.
pub static WAITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn behind() -> bool {
    BEHIND.load(std::sync::atomic::Ordering::Relaxed)
}

/// The light on the edge of the screen.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u8)]
pub enum Glow {
    Off = 0,
    /// Listening.
    Soft = 1,
    /// Working.
    Work = 2,
    /// Waiting for the user.
    Call = 3,
    /// Watching the user.
    Watch = 4,
}

/// What is seen while the user shows the job.
#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    Click {
        what: String,
        place: String,
    },
    Double {
        what: String,
        place: String,
    },
    Right {
        what: String,
        place: String,
    },
    Drag {
        what: String,
        to: String,
        place: String,
    },
    /// Without `text` it was a hidden field.
    Typed {
        field: String,
        text: Option<String>,
        keys: usize,
        place: String,
    },
    Key {
        keys: String,
        place: String,
    },
    Page {
        address: String,
    },
    /// What was said while showing.
    Said {
        text: String,
    },
}

impl Seen {
    /// The line that goes into the recipe.
    pub fn line(&self) -> String {
        match self {
            Seen::Click { what, place } => crate::tr!("Tıkla: {what}, {place}", "Click: {what}, {place}"),
            Seen::Double { what, place } => crate::tr!("Çift tıkla: {what}, {place}", "Double-click: {what}, {place}"),
            Seen::Right { what, place } => crate::tr!("Sağ tıkla: {what}, {place}", "Right-click: {what}, {place}"),
            Seen::Drag { what, to, place } => crate::tr!("Sürükle: {what} → {to}, {place}", "Drag: {what} → {to}, {place}"),
            Seen::Typed { field, text: Some(text), place, .. } if !text.is_empty() => {
                crate::tr!("“{field}” alanına yaz: {text}, {place}", "Write in “{field}”: {text}, {place}")
            }
            Seen::Typed { field, text: Some(_), keys, place } => {
                crate::tr!("“{field}” alanına {keys} harf yazdı, {place}", "Wrote {keys} letters in “{field}”, {place}")
            }
            Seen::Typed { field, text: None, place, .. } => crate::tr!(
                "“{field}” alanına gizli bir bilgi yazdı (web_fill ya da kullanıcı), {place}",
                "Wrote something secret in “{field}” (web_fill or the user), {place}"
            ),
            Seen::Key { keys, place } => crate::tr!("Tuş: {keys}, {place}", "Keys: {keys}, {place}"),
            Seen::Said { text } => crate::tr!("Söylediği: {text}", "They said: {text}"),
            Seen::Page { address } => crate::tr!("Sayfa: {address}", "Page: {address}"),
        }
    }
}

/// Adds to the last lines; the first click of a double click does not stay separately.
pub fn add_seen(all: &mut Vec<Seen>, one: Seen) {
    if let (Some(Seen::Click { what, .. }), Seen::Double { what: again, .. } | Seen::Drag { what: again, .. }) = (all.last(), &one) {
        if what == again {
            all.pop();
        }
    }
    all.push(one);
}

/// Is `typed` in what the field holds `now`. `None` if nothing can be said: the field shows nothing, or Enter
/// or Tab took the text elsewhere.
pub fn same_text(now: &str, typed: &str) -> Option<bool> {
    let plain = |text: &str| text.replace("\r\n", "\n").replace(['\r', '\u{b}'], "\n").replace('\u{a0}', " ");
    let (now, typed) = (plain(now), plain(typed));
    if now.trim().is_empty() || typed.trim().is_empty() || typed.contains('\t') {
        return None;
    }
    if now.contains(typed.trim_end_matches('\n')) {
        return Some(true);
    }
    // (A line feed in a field of one line sends it away.)
    if typed.contains('\n') && !now.contains('\n') {
        return None;
    }
    Some(false)
}

/// A text filled in by Windows. The reported length is not trusted: some windows report more
/// than the room they were given, and Kovan closed at startup when it believed them.
pub fn text_in(place: &[u16], told: i32) -> String {
    let most = (told.max(0) as usize).min(place.len());
    let end = place[..most].iter().position(|c| *c == 0).unwrap_or(most);
    String::from_utf16_lossy(&place[..end])
}

pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub jpeg: Vec<u8>,
    /// The small picture in the interface: RGBA.
    pub thumb: Thumb,
}

#[derive(Clone)]
pub struct Thumb {
    pub width: usize,
    pub height: usize,
    pub rgba: std::sync::Arc<Vec<u8>>,
}

/// A rectangle of a window (from its upper left corner, so that it may move or be covered) or of the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub window: Option<i64>,
    /// left, top, width, height
    pub part: [i32; 4],
}

/// From a pixel of the last screenshot to a pixel of the screen.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

impl Frame {
    pub fn to_screen(self, x: f64, y: f64) -> Result<(i32, i32), String> {
        if !(x >= 0.0 && y >= 0.0 && x < self.width as f64 && y < self.height as f64) {
            return Err(format!("({x}, {y}) is outside the last screenshot, which is {} x {}", self.width, self.height));
        }
        Ok((self.left + ((x + 0.5) * self.scale) as i32, self.top + ((y + 0.5) * self.scale) as i32))
    }
}

/// A pixel of the whole desktop as Windows wants it for `MOUSEEVENTF_ABSOLUTE`: 65536 parts, the middle of the pixel.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn whole_share(at: i32, size: i32) -> i32 {
    ((at as i64 * 2 + 1) * 32768 / size.max(1) as i64) as i32
}

/// From raw RGB to the picture for the model and the small one.
pub fn make_shot(rgb: image::RgbImage) -> Result<(Shot, f64), String> {
    let (w, h) = rgb.dimensions();
    let scale = (w.max(h) as f64 / MAX_EDGE as f64).max(1.0);
    let (sw, sh) = (((w as f64 / scale) as u32).max(1), ((h as f64 / scale) as u32).max(1));
    let small = if scale > 1.0 { image::imageops::resize(&rgb, sw, sh, image::imageops::FilterType::Triangle) } else { rgb };
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85).encode_image(&small).map_err(|e| e.to_string())?;
    let tw = 520.min(sw);
    let th = ((sh as f64 * tw as f64 / sw as f64) as u32).max(1);
    let thumb = image::DynamicImage::ImageRgb8(image::imageops::thumbnail(&small, tw, th)).to_rgba8();
    Ok((
        Shot {
            width: sw,
            height: sh,
            jpeg,
            thumb: Thumb { width: tw as usize, height: th as usize, rgba: std::sync::Arc::new(thumb.into_raw()) },
        },
        scale,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_double_click_is_one_step() {
        let mut all = vec![];
        let (what, place) = ("“a.pdf” (ListItem)".to_string(), "explorer.exe “Belgeler”".to_string());
        add_seen(&mut all, Seen::Click { what: what.clone(), place: place.clone() });
        add_seen(&mut all, Seen::Double { what, place });
        assert_eq!(all.len(), 1);
        assert!(Seen::Typed { field: "Parola".into(), text: None, keys: 9, place: String::new() }.line().contains("gizli"));
    }

    #[test]
    fn mixed_up_letters_are_noticed() {
        assert_eq!(same_text("Dear Ada,\rthank you", "thank you"), Some(true));
        assert_eq!(same_text("thakn you", "thank you"), Some(false));
        assert_eq!(same_text("one\rtwo\r", "one\ntwo\n"), Some(true));
        assert_eq!((same_text("", "x"), same_text("search", "find me\n"), same_text("b", "a\tb")), (None, None, None));
    }

    #[test]
    fn every_pixel_is_reached_by_its_share_of_the_desktop() {
        for size in [800, 1366, 1920, 3840, 5760, 7680] {
            assert!((0..size).all(|at| (whole_share(at, size) as i64 * size as i64 / 65536) as i32 == at), "{size}");
        }
    }

    #[test]
    fn a_lying_length_does_no_harm() {
        let place: Vec<u16> = "Kovan\0\0\0".encode_utf16().collect();
        assert_eq!((text_in(&place, 22), text_in(&place, 3), text_in(&place, -1)), ("Kovan".into(), "Kov".into(), String::new()));
        assert_eq!(text_in(&[75, 75], 5000), "KK");
    }

    #[test]
    fn points_map_back_to_the_screen() {
        let (shot, scale) = make_shot(image::RgbImage::new(3840, 2160)).unwrap();
        let frame = Frame { left: -1920, top: 0, width: shot.width, height: shot.height, scale };
        assert_eq!(shot.width, 1400);
        let (x, y) = frame.to_screen(700.0, 393.0).unwrap();
        assert!((x - 1).abs() < 4 && (y - 1079).abs() < 4, "{x} {y}");
        assert!(frame.to_screen(1400.0, 1.0).is_err());
        assert!(frame.to_screen(f64::NAN, 1.0).is_err());
    }
}
