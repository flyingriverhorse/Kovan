//! Kovan's ear and voice. Everything happens on this computer: sound is sent nowhere and not recorded.
//!
//! Talks to Kovan in JSON, line by line. Input: `say`, `hush`, `sleep`, `mute`, `config`, `end`.
//! Output: `state`, `level`, `partial`, `final`, `interrupted`, `quiet`, `hearing`, `woke`, `works`, `ears`, `switched`, `microphones`, `speakers`, `log`.

mod brain;
mod card;
mod sound;
mod words;

use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// An event for Kovan.
pub fn tell(event: Value) {
    let mut out = std::io::stdout().lock();
    if out.write_all(format!("{event}\n").as_bytes()).and_then(|()| out.flush()).is_err() {
        std::process::exit(0); // Kovan is gone
    }
}

pub fn note(text: impl AsRef<str>) {
    tell(json!({"type": "log", "text": text.as_ref()}));
}

/// There can be no voice with this: Kovan should say so as well.
pub fn broken(text: &str) {
    note(text);
    tell(json!({"type": "state", "text": text, "bad": true, "fatal": true}));
}

pub fn state(text: &str, bad: bool) {
    tell(json!({"type": "state", "text": text, "bad": bad}));
}

static ENGLISH: AtomicBool = AtomicBool::new(false);

/// A text shown in Kovan's window, in the language of the interface.
pub fn t(turkish: &'static str, english: &'static str) -> &'static str {
    if english_now() {
        english
    } else {
        turkish
    }
}
pub fn english_now() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}
#[macro_export]
macro_rules! tr {
    ($tr:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::english_now() { format!($en $(, $arg)*) } else { format!($tr $(, $arg)*) }
    };
}

#[derive(Clone)]
pub struct Config {
    /// "": Turkish or English, told apart by itself.
    pub language: String,
    pub voice: i32,
    pub rate: f32,
    pub interrupt: bool,
    /// This much silence after speech ends the sentence; see `words::wait_after`.
    pub pause: Duration,
    pub microphone: String,
    /// The speaker; the default one if empty or not there.
    pub output: String,
}

impl Config {
    fn read(value: &Value) -> Config {
        ENGLISH.store(value["english"].as_bool().unwrap_or(false), Ordering::Relaxed);
        Config {
            language: value["language"].as_str().unwrap_or("").into(),
            voice: value["voice"].as_i64().unwrap_or(0).clamp(0, 9) as i32,
            rate: value["rate"].as_f64().unwrap_or(1.1).clamp(0.5, 2.0) as f32,
            interrupt: value["interrupt"].as_bool().unwrap_or(true),
            pause: Duration::from_secs_f64(value["pause"].as_f64().unwrap_or(1.5).clamp(0.6, 3.0)),
            microphone: value["microphone"].as_str().unwrap_or("").into(),
            output: value["output"].as_str().unwrap_or("").into(),
        }
    }
}

fn main() {
    card::ahead();
    let models = std::env::args_os().nth(1).map(PathBuf::from).unwrap_or_else(|| "voice-models".into());
    let first: Value = std::env::args().nth(2).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let config = Arc::new(Mutex::new(Config::read(&first)));
    let begun = if first["only_speaks"] == true {
        sound::start_speaker(config.clone()).map(|play| brain::Brain::speaker(&models, config.clone(), play))
    } else {
        sound::start(config.clone()).and_then(|(play, record)| {
            let card = first["card"].as_str().map(PathBuf::from);
            brain::Brain::start(&models, card, first["asleep"].as_bool().unwrap_or(false), config.clone(), play, record)
        })
    };
    let brain = match begun {
        Ok(brain) => brain,
        Err(why) => {
            broken(&why);
            wait_for_end();
            return;
        }
    };
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(told) = serde_json::from_str::<Value>(&line) else { continue };
        match told["type"].as_str().unwrap_or("") {
            "say" => brain.say(told["text"].as_str().unwrap_or("")),
            "hush" => brain.hush(),
            "mute" => brain.mute(told["value"].as_bool().unwrap_or(false)),
            "sleep" => brain.sleep(told["value"].as_bool().unwrap_or(true)),
            "config" => *config.lock().unwrap() = Config::read(&told["config"]),
            "end" => break,
            _ => {}
        }
    }
    std::process::exit(0);
}

/// If it could not start, keep the reason on screen: wait until Kovan closes it.
fn wait_for_end() {
    for line in std::io::stdin().lock().lines() {
        if line.is_err() || line.is_ok_and(|l| l.contains("\"end\"")) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pause_is_read_and_kept_sensible() {
        let pause = |value: Value| Config::read(&value).pause.as_millis();
        assert_eq!(pause(json!({})), 1500);
        assert_eq!(pause(json!({"pause": 2.0})), 2000);
        assert_eq!(pause(json!({"pause": 0})), 600);
        assert_eq!(pause(json!({"pause": 60})), 3000);
    }
}
