//! A stand-in computer for tests outside Windows: touches nothing.

use super::{make_shot, Frame, Shot};
use crate::policy::Target;
use crate::proc::Stop;

#[derive(Default)]
pub struct Desktop {
    pub frame: Option<Frame>,
}

impl Desktop {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn screenshot(&mut self, _window: Option<i64>) -> Result<Shot, String> {
        let mut picture = image::RgbImage::from_pixel(1600, 900, image::Rgb([30, 60, 120]));
        for x in 700..900 {
            for y in 400..500 {
                picture.put_pixel(x, y, image::Rgb([240, 180, 40]));
            }
        }
        let (shot, scale) = make_shot(picture)?;
        self.frame = Some(Frame { left: 0, top: 0, width: shot.width, height: shot.height, scale });
        Ok(shot)
    }
    pub fn zoom(&mut self, _a: (i32, i32), _b: (i32, i32)) -> Result<Shot, String> {
        make_shot(image::RgbImage::from_pixel(200, 100, image::Rgb([240, 180, 40]))).map(|(shot, _)| shot)
    }
    pub fn hover(&mut self, _x: i32, _y: i32) -> Result<String, String> {
        Ok("moved".into())
    }
    pub fn list_windows(&self) -> Result<String, String> {
        Ok("id 101  notepad.exe  \"Untitled - Notepad\"  0,0 800x600  active".into())
    }
    pub fn read_ui(&mut self, _w: Option<i64>, _stop: &Stop) -> Result<String, String> {
        Ok("[1] Document \"Text editor\"\n[2] Button \"Save\"".into())
    }
    pub fn click_element(&mut self, n: usize, _r: bool, _d: bool, _s: &Stop) -> Result<String, String> {
        Ok(format!("clicked [{n}]"))
    }
    pub fn set_text(&mut self, n: usize, text: &str, _s: &Stop) -> Result<String, String> {
        Ok(format!("[{n}] now holds {} characters", text.chars().count()))
    }
    pub fn click(&mut self, x: i32, y: i32, _b: &str, _d: bool, _s: &Stop) -> Result<String, String> {
        Ok(format!("clicked at {x},{y}"))
    }
    pub fn drag(&mut self, _a: (i32, i32), _b: (i32, i32), _s: &Stop) -> Result<String, String> {
        Ok("dragged".into())
    }
    pub fn scroll(&mut self, _x: i32, _y: i32, _n: i32, _s: &Stop) -> Result<String, String> {
        Ok("scrolled".into())
    }
    pub fn type_text(&mut self, text: &str, _s: &Stop) -> Result<String, String> {
        Ok(format!("typed {} characters", text.chars().count()))
    }
    pub fn press_keys(&mut self, keys: &str, _t: u32, _then: &str, _s: &Stop) -> Result<String, String> {
        Ok(format!("pressed {keys}"))
    }
    pub fn window(&mut self, _id: i64, action: &str, _r: [Option<i32>; 4]) -> Result<String, String> {
        Ok(format!("window: {action}"))
    }
    pub fn open(&self, target: &str, _a: &str) -> Result<String, String> {
        Ok(format!("opened {target}"))
    }
    pub fn show_files(&self, paths: &[String]) -> Result<String, String> {
        Ok(format!("shown {}", paths.len()))
    }
    pub fn list_processes(&self, _n: &str) -> Result<String, String> {
        Ok("4242 notepad.exe".into())
    }
    pub fn end_process(&self, pid: u32) -> Result<String, String> {
        Ok(format!("ended {pid}"))
    }
    pub fn element_name(&self, n: usize) -> Option<String> {
        [None, Some("Text editor".to_string()), Some("Save".to_string())].get(n).cloned().flatten()
    }
    pub fn target_at(&self, _p: Option<(i32, i32)>) -> Target {
        Target::default()
    }
    pub fn target_of_element(&self, n: usize) -> Target {
        Target { element: self.element_name(n).unwrap_or_default(), ..Default::default() }
    }
    pub fn target_of_window(&self, _id: i64) -> Target {
        Target::default()
    }
}

pub fn speaks_turkish() -> bool {
    true
}
pub fn file_id(path: &std::path::Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).map_or(0, |m| m.ino())
}
pub fn mouse_at() -> (i32, i32) {
    (0, 0)
}
pub fn beat() {}
pub fn say_plainly(text: &str) {
    eprintln!("{text}");
}
pub fn raise_self() {}
pub fn glow(_state: super::Glow) {}
pub fn glow_shown() -> u32 {
    0
}
pub fn open_windows() -> Vec<(String, String)> {
    vec![]
}
pub struct Watch;
impl Drop for Watch {
    fn drop(&mut self) {}
}
impl Watch {
    pub fn start(on: impl Fn(super::Seen) + Send + 'static) -> Watch {
        on(super::Seen::Click { what: "“Save” (Button)".into(), place: "notepad.exe “Untitled”".into() });
        on(super::Seen::Typed { field: "Name".into(), text: Some("report".into()), keys: 6, place: "notepad.exe “Save as”".into() });
        Watch
    }
}
pub fn show_self() {}
pub fn show_hidden() {}
pub fn hide_self() {}
pub fn windows_now() -> Vec<(i64, String)> {
    vec![(101, "Untitled - Notepad".into()), (102, "Studio Render - harbour_final.scene".into())]
}
pub fn picture_of(_window: Option<i64>) -> Result<(image::RgbImage, i32, i32), String> {
    if let Some(file) = std::env::var_os("KOVAN_PICTURE") {
        return image::open(file).map(|p| (p.into_rgb8(), 0, 0)).map_err(|e| e.to_string());
    }
    let shot = Desktop::new().screenshot(None)?;
    image::load_from_memory(&shot.jpeg).map(|p| (p.into_rgb8(), 0, 0)).map_err(|e| e.to_string())
}
pub fn place_at(a: (i32, i32), b: (i32, i32)) -> Result<super::Place, String> {
    Ok(super::Place { window: None, part: [a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs()] })
}
pub fn look_at(place: &super::Place) -> Result<image::RgbImage, (String, bool)> {
    let [_, _, w, h] = place.part;
    Ok(image::RgbImage::from_pixel(w.max(8) as u32, h.max(8) as u32, image::Rgb([240, 180, 40])))
}
pub fn is_running(name: &str) -> bool {
    name == "notepad"
}
pub fn is_alive(pid: u32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}
pub fn stay_awake(_on: bool) {}
pub fn power_off(_sleep: bool) -> Result<(), String> {
    Err("Windows only".into())
}
pub fn recycle(path: &std::path::Path) -> Result<(), String> {
    let bin = std::env::temp_dir().join("kovan-recycled");
    std::fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
    let to = bin.join(format!("{}-{}", file_id(path), path.file_name().unwrap_or_default().to_string_lossy()));
    std::fs::rename(path, to).map_err(|e| e.to_string())
}
pub fn make_room() -> bool {
    false
}
pub fn on_edge() -> bool {
    false
}
pub fn nudge() {}
pub fn is_hidden() -> bool {
    false
}
pub fn already_open() -> bool {
    false
}
pub fn wait_for_the_old() {}
pub fn starts_with_windows() -> bool {
    false
}
pub fn start_with_windows(_on: bool) -> Result<(), String> {
    Err("Windows only".into())
}
pub struct Tray {
    pub key_works: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl Tray {
    pub fn start(_icon: (Vec<u8>, i32), _on: impl Fn(super::Call) + Send + 'static) -> Tray {
        Tray { key_works: std::sync::Arc::new(true.into()) }
    }
    pub fn set(&self, _key: &str, _tip: &str, _menu: [&str; 3]) {}
    pub fn say(&self, _title: &str, _text: &str) {}
    pub fn remove(&self) {}
}
pub fn dock(_small: bool) {}
pub fn come_back() {}
pub fn remember_foreground() -> isize {
    0
}
pub fn back_to(_window: isize) {}
pub fn hide_self_from_capture() {}
pub fn prepare_process() {}
pub fn stop_key(_on: impl Fn() + Send + 'static) -> Result<(), String> {
    Ok(())
}
static KEPT: std::sync::Mutex<std::collections::BTreeMap<String, String>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

pub fn save_key(name: &str, value: &str) -> Result<(), String> {
    let mut kept = KEPT.lock().unwrap();
    if value.is_empty() {
        kept.remove(name);
    } else {
        kept.insert(name.into(), value.into());
    }
    Ok(())
}
pub fn load_key(name: &str) -> Option<String> {
    if name == "api" {
        return std::env::var("KOVAN_API_KEY").ok();
    }
    KEPT.lock().unwrap().get(name).cloned()
}
pub fn list_keys(prefix: &str) -> Vec<String> {
    KEPT.lock().unwrap().keys().filter(|k| k.starts_with(prefix)).cloned().collect()
}
