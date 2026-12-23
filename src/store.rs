//! Settings and the log. Keys are not here but in the Windows Credential Manager.

use crate::policy::Mode;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The language of the interface: "tr", "en" or empty (that of Windows).
    pub interface: String,
    /// "auto", "claude", "codex", "copilot", "agy" or "api".
    pub engine: String,
    pub mode: Mode,
    /// Engine -> model name; the CLI's own default if empty.
    pub models: BTreeMap<String, String>,
    /// Engine -> path of the program; searched for if empty.
    pub paths: BTreeMap<String, String>,
    /// Path of the browser for the web tools; if empty Chrome, Edge and Brave are searched for.
    pub browser: String,
    /// Web pages are opened in the browser the user uses every day, not in Kovan's own window.
    pub own_browser: bool,
    pub api_url: String,
    /// Does the local model understand pictures.
    pub api_images: bool,
    /// May other agents use Kovan as an MCP server.
    pub guests: bool,
    /// Always do it in windows, before the user's eyes; otherwise the model chooses the way.
    pub visible: bool,
    /// Behind, while the user uses the computer, without taking the mouse and keyboard (not together with the one above).
    pub background: bool,
    /// A light on the edges of the screen while working.
    pub glow: bool,
    /// Move to the right edge while the program being used fills the screen.
    pub aside: bool,
    /// "dark", "light" or empty (that of Windows).
    pub theme: String,
    /// Stay next to the clock when closed.
    pub stay: bool,
    /// This was said (it is said once).
    pub told_stay: bool,
    /// The hotkey that starts a conversation anywhere; none if empty.
    pub talk_key: String,
    /// Wait for "Hey Kovan".
    pub wake: bool,
    /// Keep the chats.
    pub history: bool,
    /// The GitHub repository for updates (owner/name); if empty Kovan's own (`update::OURS`); "off" for none.
    pub update_repo: String,
    /// The sidebar is open.
    pub side: bool,
    pub voice: Voice,
    /// The engine that looks at risky steps too; none if empty. Its model is `models["second"]`.
    pub second: String,
    /// Is it a voice conversation right now (not saved).
    #[serde(skip)]
    pub speaking: bool,
    /// These are the settings of the second look: no tools, one question (not saved).
    #[serde(skip)]
    pub judging: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Voice {
    /// If empty it tells Turkish and English apart by itself; "tr" or "en" fixes it.
    pub language: String,
    /// Which of the ten voices.
    pub speaker: i32,
    /// The default microphone of Windows if empty.
    pub microphone: String,
    /// Where Kovan is heard; the default output of Windows if empty.
    pub output: String,
    pub rate: f32,
    /// Can Kovan be interrupted while speaking.
    pub interrupt: bool,
    /// Seconds of silence after which what the user says is finished.
    pub pause: f32,
    /// What writes speech down: "card", "cpu", or empty: the graphics card if it is NVIDIA's.
    pub ears: String,
}

impl Default for Voice {
    fn default() -> Self {
        Voice {
            language: String::new(),
            speaker: 0,
            microphone: String::new(),
            output: String::new(),
            rate: 1.1,
            interrupt: true,
            pause: 1.5,
            ears: String::new(),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            interface: String::new(),
            engine: "auto".into(),
            mode: Mode::Balanced,
            models: BTreeMap::new(),
            paths: BTreeMap::new(),
            browser: String::new(),
            own_browser: false,
            api_url: "http://127.0.0.1:11434/v1".into(),
            api_images: false,
            guests: false,
            visible: false,
            background: false,
            glow: true,
            aside: true,
            theme: String::new(),
            stay: true,
            told_stay: false,
            talk_key: "ctrl+shift+space".into(),
            wake: false,
            history: true,
            update_repo: String::new(),
            side: true,
            voice: Voice::default(),
            second: String::new(),
            speaking: false,
            judging: false,
        }
    }
}

pub fn folder(variable: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .or_else(|| crate::proc::home().map(|h| h.join(".kovan")))
        .unwrap_or_else(std::env::temp_dir)
        .join("Kovan")
}

fn file() -> PathBuf {
    folder("APPDATA").join("settings.json")
}

/// The port and key for those who connect from outside; exist only while the door is open.
pub fn door_file() -> PathBuf {
    folder("APPDATA").join("outside-door.json")
}

pub fn load() -> Settings {
    let mut settings: Settings = std::fs::read_to_string(file()).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    if settings.engine != "auto" && !crate::engines::ENGINES.iter().any(|(id, _)| *id == settings.engine) {
        settings.engine = "auto".into();
    }
    // Full auto is not carried from one start to the next: it is chosen knowingly each time.
    if settings.mode == Mode::FullAuto {
        settings.mode = Mode::Balanced;
    }
    settings
}

pub fn save(settings: &Settings) -> Result<(), String> {
    write_whole(&file(), &serde_json::to_string_pretty(settings).unwrap())
}

/// An unfinished write must not damage the old file: written beside it, then put in its place.
pub fn write_whole(file: &std::path::Path, text: &str) -> Result<(), String> {
    std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
    let fresh = file.with_extension("new");
    std::fs::write(&fresh, text).map_err(|e| e.to_string())?;
    std::fs::rename(&fresh, file).map_err(|e| e.to_string())
}

pub fn log_folder() -> PathBuf {
    folder("LOCALAPPDATA").join("logs")
}

/// Failures to start and unexpected errors, in `crash-log.txt` beside `kovan.exe` (or else in the logs).
pub fn crash(text: &str) {
    let beside = std::env::current_exe().ok().map(|e| e.with_file_name("crash-log.txt"));
    for place in [beside, Some(log_folder().join("crash-log.txt"))].into_iter().flatten() {
        let _ = place.parent().map(std::fs::create_dir_all);
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&place) {
            if file.metadata().is_ok_and(|m| m.len() > 200_000) {
                let _ = file.set_len(0);
            }
            let _ = write!(file, "{}  {}  {text}\r\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), env!("CARGO_PKG_VERSION"));
            return;
        }
    }
}

/// An unexpected error in any thread is written with its place.
pub fn write_crashes() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |about| {
        let what = about
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| about.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let place = about.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        crash(&format!("error in {}: {what} ({place})", std::thread::current().name().unwrap_or("a thread")));
        before(about);
    }));
}

/// The log of what was done: one file per day, one JSON per line.
/// Of typed text only the length is written, not the text; it may contain a password.
pub fn log(what: &str, mut details: Value) {
    let now = chrono::Local::now();
    if let Some(args) = details.get_mut("args").and_then(Value::as_object_mut) {
        for key in ["text", "content", "then_type"] {
            if let Some(count) = args.get(key).and_then(Value::as_str).map(|t| t.chars().count()) {
                args.insert(key.into(), json!(format!("({count} characters)")));
            }
        }
    }
    for field in details.pointer_mut("/args/fields").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(count) = field["value"].as_str().map(|t| t.chars().count()) {
            field["value"] = json!(format!("({count} characters)"));
        }
    }
    let line = json!({"time": now.format("%Y-%m-%d %H:%M:%S").to_string(), "event": what, "details": details});
    let folder = log_folder();
    let _ = std::fs::create_dir_all(&folder);
    if let Ok(mut file) =
        std::fs::OpenOptions::new().create(true).append(true).open(folder.join(format!("{}.jsonl", now.format("%Y-%m-%d"))))
    {
        let _ = writeln!(file, "{line}");
    }
}
