//! Voice conversation. The `kovan-voice` program beside this one listens and speaks: it runs the Whisper and
//! Supertonic models inside this computer. Sound is sent nowhere and not recorded.

use crate::lang::t;
use crate::proc::{spawn, Proc};
use crate::store::{self, Voice};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, PartialEq)]
pub enum Heard {
    /// The text while speaking (erased if empty) / a finished sentence.
    Partly(String),
    Said(String),
    /// The user interrupted Kovan.
    Interrupted,
    /// What is awaited or what went wrong; all is well if empty.
    /// `fatal`: there can be no voice at all.
    State {
        text: String,
        bad: bool,
        fatal: bool,
    },
    /// Speech is going on or being transcribed.
    Busy(bool),
    /// The sound reaching the microphone, 0-1.
    Level(f32),
    Microphones(Vec<String>),
    Speakers(Vec<String>),
    /// What writes speech down now: the name of the graphics card, or why it cannot (then the processor does).
    Ears {
        text: String,
        bad: bool,
    },
    /// The chosen microphone was silent and the voice came from the other: switched to it.
    Switched {
        to: String,
        from: String,
    },
    /// "Hey Kovan" was heard: from now on everything said is listened to.
    Woke,
    Closed,
}

pub struct Talker {
    input: Arc<Mutex<Option<ChildStdin>>>,
    process: Arc<Mutex<Option<Proc>>>,
    closed: Arc<AtomicBool>,
}

/// The voice program ended by itself while it used the graphics card: until Kovan is started again it does without.
static CARD_BROKE: AtomicBool = AtomicBool::new(false);

/// The voice program and the folder of the models: beside `kovan.exe`.
pub fn places() -> Result<(PathBuf, PathBuf), String> {
    let here = std::env::current_exe().map_err(|e| e.to_string())?;
    let program = here.with_file_name(if cfg!(windows) { "kovan-voice.exe" } else { "kovan-voice" });
    if !program.is_file() {
        return Err(t(
            "kovan-voice.exe bulunamadı: kovan.exe ile aynı klasörde durmalı.",
            "kovan-voice.exe was not found: it must be in the same folder as kovan.exe.",
        )
        .into());
    }
    let models = crate::voice_models::ready().ok_or(t(
        "Ses modelleri eksik: Kovan'da mikrofona bas, inmeleri için izin ver.",
        "The voice models are missing: press the microphone in Kovan and let it download them.",
    ))?;
    Ok((program, models))
}

/// What happens with the voice, in the file beside the program. What was said is not written.
pub fn note(text: &str) {
    let beside = std::env::current_exe().ok().map(|e| e.with_file_name("voice-log.txt"));
    let places = [beside, Some(store::log_folder().with_file_name("voice-log.txt"))];
    for place in places.into_iter().flatten() {
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&place) {
            if file.metadata().is_ok_and(|m| m.len() > 400_000) {
                let _ = file.set_len(0);
            }
            let _ = write!(file, "{}  {text}\r\n", chrono::Local::now().format("%m-%d %H:%M:%S"));
            return;
        }
    }
}

impl Talker {
    /// `hear` receives what is heard; called from another thread.
    /// `asleep`: nothing said is transcribed until "Hey Kovan" is heard.
    pub fn start(voice: &Voice, asleep: bool, hear: Arc<dyn Fn(Heard) + Send + Sync>) -> Result<Talker, String> {
        let mut first = config_of(voice);
        first["asleep"] = json!(asleep);
        if let Some(model) = crate::voice_models::card_model(&voice.ears).filter(|_| !CARD_BROKE.load(Ordering::SeqCst)) {
            first["card"] = json!(model.to_string_lossy());
        }
        Talker::open(first, if asleep { ", waiting for \"Hey Kovan\"" } else { "" }, hear)
    }

    /// Only speaks, with the microphone closed: for trying out a voice in Settings.
    pub fn sample(voice: &Voice, hear: Arc<dyn Fn(Heard) + Send + Sync>) -> Result<Talker, String> {
        let mut first = config_of(voice);
        first["only_speaks"] = json!(true);
        Talker::open(first, " to try it out", hear)
    }

    fn open(first: Value, why: &str, hear: Arc<dyn Fn(Heard) + Send + Sync>) -> Result<Talker, String> {
        let (program, models) = places()?;
        let on_card = first["card"].is_string();
        note(&format!("--- Kovan {} starts the voice{why}", env!("CARGO_PKG_VERSION")));
        let mut run = Command::new(&program);
        run.arg(&models).arg(first.to_string()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(folder) = program.parent() {
            run.current_dir(folder);
        }
        let mut process = spawn(&mut run, true)
            .map_err(|e| crate::tr!("Ses programı başlatılamadı: {e}", "The voice program could not be started: {e}"))?;
        let talker = Talker { input: Arc::new(Mutex::new(process.child.stdin.take())), process: Arc::default(), closed: Arc::default() };
        let out = BufReader::new(process.child.stdout.take().unwrap());
        let mut errors = process.child.stderr.take().unwrap();
        *talker.process.lock().unwrap() = Some(process);
        std::thread::spawn(move || {
            // The library's own warnings: the last part of them, in case something goes wrong.
            let mut text = Vec::new();
            let _ = errors.read_to_end(&mut text);
            let text = String::from_utf8_lossy(&text);
            let last: Vec<&str> = text.lines().rev().filter(|l| !l.trim().is_empty()).take(4).collect();
            if !last.is_empty() {
                note(&format!("engine: {}", last.into_iter().rev().collect::<Vec<_>>().join(" / ")));
            }
        });
        let closed = talker.closed.clone();
        let own = talker.process.clone();
        std::thread::spawn(move || {
            for line in out.lines().map_while(Result::ok) {
                let Ok(told) = serde_json::from_str::<Value>(&line) else { continue };
                let text = told["text"].as_str().unwrap_or("").trim().to_string();
                match told["type"].as_str().unwrap_or("") {
                    "partial" | "level" | "quiet" | "hearing" => {}
                    "state" if text.is_empty() => {}
                    "final" => note(&format!("sentence: {} letters", text.chars().count())),
                    "log" => note(&text),
                    "ears" if told["bad"] == true => note(&format!("the graphics card cannot be used, the processor writes: {text}")),
                    "ears" => note(&format!("written down by: {text}")),
                    kind => note(&format!("{}: {text}", if kind == "switched" { "switched to" } else { kind })),
                }
                let names = || told["names"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
                let heard = match told["type"].as_str().unwrap_or("") {
                    "partial" => Heard::Partly(text),
                    "final" => Heard::Said(text),
                    "interrupted" => Heard::Interrupted,
                    "state" => {
                        Heard::State { text, bad: told["bad"].as_bool().unwrap_or(false), fatal: told["fatal"].as_bool().unwrap_or(false) }
                    }
                    "level" => Heard::Level(told["value"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32),
                    "woke" => Heard::Woke,
                    "ears" => Heard::Ears { text, bad: told["bad"].as_bool().unwrap_or(false) },
                    "hearing" => Heard::Busy(told["value"].as_bool().unwrap_or(false)),
                    "switched" => Heard::Switched { to: text, from: told["from"].as_str().unwrap_or("").into() },
                    "microphones" => Heard::Microphones(names()),
                    "speakers" => Heard::Speakers(names()),
                    _ => continue,
                };
                hear(heard);
            }
            if !closed.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(200));
                let code = own.lock().unwrap().as_mut().and_then(|p| p.child.try_wait().ok().flatten()).and_then(|s| s.code());
                note(&format!("the voice program closed, code {code:?}"));
                CARD_BROKE.fetch_or(on_card, Ordering::SeqCst);
                hear(Heard::State {
                    text: t(
                        "Ses programı kapandı; ayrıntısı voice-log.txt dosyasında",
                        "The voice program closed; see voice-log.txt for why",
                    )
                    .into(),
                    bad: true,
                    fatal: true,
                });
                hear(Heard::Closed);
            }
        });
        Ok(talker)
    }

    fn tell(&self, message: Value) {
        if let Some(input) = self.input.lock().unwrap().as_mut() {
            let _ = input.write_all(format!("{message}\n").as_bytes()).and_then(|()| input.flush());
        }
    }
    pub fn say(&self, text: &str) {
        self.tell(json!({"type": "say", "text": text}));
    }
    pub fn hush(&self) {
        self.tell(json!({"type": "hush"}));
    }
    /// The conversation is over: wait only for "Hey Kovan" again (or wake on the hotkey).
    pub fn sleep(&self, asleep: bool) {
        self.tell(json!({"type": "sleep", "value": asleep}));
    }
    pub fn mute(&self, muted: bool) {
        self.tell(json!({"type": "mute", "value": muted}));
    }
    pub fn configure(&self, voice: &Voice) {
        self.tell(json!({"type": "config", "config": config_of(voice)}));
    }
}

impl Drop for Talker {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        self.tell(json!({"type": "end"}));
        self.input.lock().unwrap().take();
        let process = self.process.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            if let Some(mut process) = process.lock().unwrap().take() {
                process.kill();
            }
        });
    }
}

fn config_of(voice: &Voice) -> Value {
    json!({"language": voice.language, "voice": voice.speaker, "rate": voice.rate, "interrupt": voice.interrupt, "pause": voice.pause, "microphone": voice.microphone, "output": voice.output, "english": crate::lang::english()})
}

// --- the meaning of what was said ----------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub enum Order {
    /// Stop; what is said after it (if anything) is a new job.
    Stop(String),
    /// End the voice conversation.
    End,
    Task(String),
}

pub fn plain(text: &str) -> String {
    let lower: String = text
        .chars()
        .flat_map(|c| match c {
            'I' => vec!['ı'],
            'İ' => vec!['i'],
            c => c.to_lowercase().collect(),
        })
        .collect();
    lower.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn order(text: &str) -> Order {
    let words = plain(text);
    if ["sesi kapat", "ses modunu kapat", "sesli konuşmayı bitir", "dinlemeyi bırak", "konuşmayı bitir", "stop listening", "end voice"]
        .contains(&words.as_str())
    {
        return Order::End;
    }
    // The one-syllable "dur" (stop) is easily misheard; words like it said on their own stop too.
    if ["tür", "tur", "dür", "dor", "bur", "durr", "door", "dır", "duur", "dürr", "tour"].contains(&words.as_str()) {
        return Order::Stop(String::new());
    }
    let mut rest = text.trim();
    // "Kovan, dur": calling it by name is not part of the sentence.
    // (Without the comma "Kovan klasörünü aç" is the name of a folder.)
    if let Some((first, more)) = rest.split_once([' ', ',']) {
        let more = more.trim_start_matches([' ', ',']);
        let stop = plain(more).split(' ').next().is_some_and(|w| ["dur", "durdur", "stop", "iptal", "yapma", "sus"].contains(&w));
        if plain(first) == "kovan" && !more.is_empty() && (stop || rest[first.len()..].starts_with(',')) {
            rest = more;
        }
    }
    let mut stops = false;
    // "Dur dur, onun yerine…" (stop, instead…): the leading stop words are dropped, the rest is a new job.
    loop {
        let first = rest.split(|c: char| c.is_whitespace() || ",.!".contains(c)).next().unwrap_or("");
        if first.is_empty() || !["dur", "durdur", "yapma", "iptal", "vazgeç", "stop", "cancel", "sus"].contains(&plain(first).as_str()) {
            break;
        }
        stops = true;
        rest = rest[first.len()..].trim_start_matches([' ', ',', '.', '!', '…']);
    }
    let left = plain(rest);
    if stops {
        return Order::Stop(if ["", "et", "artık", "hemen", "bekle", "tamam"].contains(&left.as_str()) {
            String::new()
        } else {
            rest.to_string()
        });
    }
    Order::Task(rest.to_string())
}

/// A clear answer to an approval; nothing else said counts as an answer.
pub fn yes_or_no(text: &str) -> Option<bool> {
    let words = plain(text);
    let words = words.strip_prefix("kovan ").unwrap_or(&words);
    if [
        "evet",
        "izin ver",
        "izin veriyorum",
        "evet izin ver",
        "evet izin veriyorum",
        "olur",
        "onaylıyorum",
        "yap",
        "evet yap",
        "evet evet",
        "yes",
        "allow",
        "go ahead",
    ]
    .contains(&words)
    {
        return Some(true);
    }
    if [
        "hayır",
        "izin verme",
        "vermiyorum",
        "izin vermiyorum",
        "reddet",
        "olmaz",
        "yapma",
        "dur",
        "iptal",
        "hayır hayır",
        "hayır yapma",
        "hayır izin verme",
        "no",
        "deny",
    ]
    .contains(&words)
    {
        return Some(false);
    }
    None
}

/// An answer read while it is being written: gives the finished sentences in order, skips tables, code and addresses.
#[derive(Default)]
pub struct Reader {
    text: String,
    given: usize,
}

impl Reader {
    /// The new sentences finished by this piece.
    pub fn more(&mut self, piece: &str) -> Vec<String> {
        self.text.push_str(piece);
        let (done, _) = sentences(&speakable(&self.text));
        let fresh: Vec<String> = done.iter().skip(self.given).cloned().collect();
        self.given = self.given.max(done.len());
        fresh
    }
    /// The answer is over: an unfinished sentence is read too.
    pub fn end(&mut self) -> Vec<String> {
        let (mut done, rest) = sentences(&speakable(&self.text));
        if !rest.is_empty() {
            done.push(rest);
        }
        let fresh = done.into_iter().skip(self.given).collect();
        *self = Reader::default();
        fresh
    }
}

fn speakable(text: &str) -> String {
    let mut out = String::new();
    let mut code = false;
    let last_open = !text.ends_with('\n');
    let lines: Vec<&str> = text.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        let line = line.trim();
        if line.starts_with("```") {
            code = !code;
            continue;
        }
        if code || line.starts_with('|') || line.chars().all(|c| "-=*_ ".contains(c)) {
            continue;
        }
        let open = last_open && index + 1 == lines.len();
        let line = line.trim_start_matches(['#', '>', '-', '*', '+', ' ']);
        let mut words = String::new();
        for word in line.split_whitespace() {
            if word.contains("://") {
                continue;
            }
            let word = word.replace(['*', '`', '_', '[', ']'], " ");
            words = format!("{words} {}", word.trim());
        }
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        if words.is_empty() {
            continue;
        }
        out.push_str(&words);
        // A finished line is a finished sentence even without a full stop.
        if !open && !words.ends_with(['.', '!', '?', '…']) {
            out.push('.');
        }
        out.push_str(if open { "" } else { "  " });
        if open && text.ends_with(' ') {
            out.push(' ');
        }
    }
    out
}

fn sentences(text: &str) -> (Vec<String>, String) {
    let mut done = vec![];
    let mut from = 0;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for pair in chars.windows(2) {
        let ((_, mark), (next, space)) = (pair[0], pair[1]);
        if ".!?…".contains(mark) && space.is_whitespace() {
            let one = text[from..next].trim();
            // "3. sıra", "1. adım" (3rd row, step 1): a full stop after a number does not end a sentence.
            if mark == '.'
                && one.trim_end_matches('.').rsplit(' ').next().is_some_and(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()))
                && one.len() < 40
                && !text[next..].starts_with("  ")
            {
                continue;
            }
            if !one.is_empty() {
                done.push(one.to_string());
            }
            from = next;
        }
    }
    (done, text[from..].trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_said_is_understood() {
        assert_eq!(order("Dur"), Order::Stop(String::new()));
        assert_eq!(order("dur dur, onun yerine müziği aç"), Order::Stop("onun yerine müziği aç".into()));
        assert_eq!(order("İptal et"), Order::Stop(String::new()));
        assert_eq!(order("Durum nedir"), Order::Task("Durum nedir".into()));
        assert_eq!(order("Tür."), Order::Stop(String::new()));
        assert_eq!(order("Kovan, dur!"), Order::Stop(String::new()));
        assert_eq!(order("Türkçe yaz"), Order::Task("Türkçe yaz".into()));
        assert_eq!(order("Kovan klasörünü aç"), Order::Task("Kovan klasörünü aç".into()));
        assert_eq!(order("Sesi kapat."), Order::End);
        assert_eq!(order("sesi biraz kıs"), Order::Task("sesi biraz kıs".into()));
    }

    #[test]
    fn only_a_clear_answer_answers() {
        assert_eq!(yes_or_no("Evet."), Some(true));
        assert_eq!(yes_or_no("İZİN VER"), Some(true));
        assert_eq!(yes_or_no("Hayır, yapma"), Some(false));
        for text in ["evet dedi bana dün", "olur mu öyle şey", "hayırlı olsun", ""] {
            assert_eq!(yes_or_no(text), None, "{text}");
        }
    }

    #[test]
    fn sentences_are_read_once_as_they_end() {
        let mut reader = Reader::default();
        let mut all = vec![];
        for piece in
            ["Tamam, aç", "ıyorum. İşte", " **üç** dosya:\n\n| a | b |\n|---|", "---|\n| 1 | 2 |\n\nHepsi 3. sırada", " duruyor. Son"]
        {
            all.extend(reader.more(piece));
        }
        all.extend(reader.end());
        assert_eq!(all, ["Tamam, açıyorum.", "İşte üç dosya:.", "Hepsi 3. sırada duruyor.", "Son"]);
        assert!(reader.end().is_empty());
        assert_eq!(speakable("```\nkod\n```\nBak https://a.b/c `x`").trim(), "Bak x");
    }
}
