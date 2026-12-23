//! Listening (remove the echo, cut out the speech, write it down) and speaking.

use crate::card::Card;
use crate::sound::{brighten, faster, trimmed, Heard, Play, Resample};
use crate::t;
use crate::words::{cuts_in, is_call, is_echo, language_of, made_up, wait_after, without_call, without_repeat};
use crate::{broken, note, state, tell, Config};
use serde_json::{json, Value};
use sherpa_onnx::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const RATE: usize = 16_000;
/// After this much silence transcribing starts; the sentence ends after `Config::pause`.
const HURRY: Duration = Duration::from_millis(220);

#[derive(Default)]
struct Mouth {
    /// Goes up when hushed: older sentences are not read.
    round: AtomicU64,
    waiting: AtomicU64,
    spoken: Mutex<String>,
    ended: Mutex<Option<Instant>>,
}

pub struct Brain {
    say: Sender<(u64, String)>,
    mouth: Arc<Mouth>,
    play: Play,
    muted: Arc<AtomicBool>,
    asleep: Arc<AtomicBool>,
}

struct Job {
    /// Which speech, and which version of it.
    speech: u64,
    version: u64,
    sound: Vec<f32>,
    /// Heard while Kovan was speaking.
    over: bool,
}

struct Text {
    speech: u64,
    version: u64,
    text: String,
    /// Is it clearly Turkish or English (echo and noise resemble other languages).
    sure: bool,
    /// How much of the sound was looked at.
    used: usize,
    took: Duration,
}

fn threads() -> i32 {
    // As many as the physical cores: more makes it slower.
    (num_cpus::get_physical() as i32).clamp(2, 8)
}

fn find(folder: &Path, part: &str) -> Option<std::path::PathBuf> {
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir() && p.file_name().is_some_and(|n| n.to_string_lossy().contains(part)))
}

fn whisper(folder: &Path) -> Option<OfflineRecognizer> {
    let place = find(folder, "whisper")?;
    let file = |end: &str| {
        std::fs::read_dir(&place)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.to_string_lossy().ends_with(end))
            .map(|p| p.to_string_lossy().into_owned())
    };
    let mut config = OfflineRecognizerConfig::default();
    config.model_config.whisper = OfflineWhisperModelConfig {
        encoder: file("-encoder.int8.onnx"),
        decoder: file("-decoder.int8.onnx"),
        task: Some("transcribe".into()),
        language: Some(String::new()),
        tail_paddings: -1,
        ..Default::default()
    };
    config.model_config.tokens = file("-tokens.txt");
    config.model_config.num_threads = threads();
    OfflineRecognizer::create(&config)
}

/// What writes speech down: the graphics card, or the processor.
enum Ears {
    Card(Card),
    Processor(OfflineRecognizer),
}

impl Ears {
    /// On the card if its model is given and it can be; Kovan is told which it became.
    fn open(folder: &Path, card: Option<&Path>) -> Option<Ears> {
        // It hears a second of silence at once: the very first time a card needs some seconds to prepare.
        let ready = |model| Card::open(model).and_then(|card| card.hear(&vec![0.0; RATE], "tr").map(|_| card));
        match card.map(ready) {
            Some(Ok(card)) => {
                tell(json!({"type": "ears", "text": card.name}));
                return Some(Ears::Card(card));
            }
            Some(Err(why)) => tell(json!({"type": "ears", "text": why, "bad": true})),
            None => {}
        }
        whisper(folder).map(Ears::Processor)
    }

    /// The language and the text. If the card fails, the processor takes over from here on.
    fn hear(&mut self, folder: &Path, sound: &[f32], language: &str) -> (String, String) {
        if let Ears::Card(card) = self {
            match card.hear(sound, language) {
                Ok(heard) => return heard,
                Err(why) => {
                    tell(json!({"type": "ears", "text": why, "bad": true}));
                    let Some(whisper) = whisper(folder) else { return Default::default() };
                    *self = Ears::Processor(whisper);
                }
            }
        }
        let Ears::Processor(whisper) = self else { return Default::default() };
        let stream = whisper.create_stream();
        if !language.is_empty() {
            stream.set_option("language", language);
        }
        stream.set_option("max_tokens_per_second", "9");
        stream.accept_waveform(RATE as i32, sound);
        whisper.decode(&stream);
        stream.get_result().map(|r| (r.lang.clone(), r.text.clone())).unwrap_or_default()
    }
}

fn supertonic(folder: &Path) -> Option<OfflineTts> {
    let place = find(folder, "supertonic")?;
    let file = |name: &str| Some(place.join(name).to_string_lossy().into_owned());
    let mut config = OfflineTtsConfig::default();
    config.model.supertonic = OfflineTtsSupertonicModelConfig {
        duration_predictor: file("duration_predictor.int8.onnx"),
        text_encoder: file("text_encoder.int8.onnx"),
        vector_estimator: file("vector_estimator.int8.onnx"),
        vocoder: file("vocoder.int8.onnx"),
        tts_json: file("tts.json"),
        unicode_indexer: file("unicode_indexer.bin"),
        voice_style: file("voice.bin"),
    };
    config.model.num_threads = threads().min(4);
    OfflineTts::create(&config)
}

fn listener(folder: &Path) -> Option<VoiceActivityDetector> {
    let model = folder.join("silero_vad.onnx");
    if !model.is_file() {
        return None;
    }
    let config = VadModelConfig {
        silero_vad: SileroVadModelConfig {
            model: Some(model.to_string_lossy().into_owned()),
            threshold: 0.5,
            min_silence_duration: 0.15,
            min_speech_duration: 0.12,
            window_size: 512,
            max_speech_duration: 60.0,
        },
        sample_rate: RATE as i32,
        num_threads: 1,
        ..Default::default()
    };
    VoiceActivityDetector::create(&config, 70.0)
}

/// "Hey Kovan": a small 5 MB model that knows only these two words. The ways it may be
/// pronounced in both languages; the numbers were chosen by measuring 60 recordings and 100 similar sentences.
fn waker(folder: &Path) -> Option<KeywordSpotter> {
    let place = folder.join("kws");
    let file = |name: &str| Some(place.join(name).to_string_lossy().into_owned()).filter(|p| Path::new(p).is_file());
    let mut config = KeywordSpotterConfig::default();
    config.model_config.transducer.encoder = Some(file("encoder.int8.onnx")?);
    config.model_config.transducer.decoder = Some(file("decoder.onnx")?);
    config.model_config.transducer.joiner = Some(file("joiner.int8.onnx")?);
    config.model_config.tokens = Some(file("tokens.txt")?);
    config.model_config.num_threads = 1;
    // Set loosely so that it misses nothing. Whisper then weeds out what it misheard (`Ear::called`).
    (config.keywords_score, config.keywords_threshold, config.max_active_paths) = (2.5, 0.05, 8);
    let ways = [
        "OW1 V AA0 N",
        "OW0 V AA1 N",
        "AO1 V AA1 N",
        "OW1 V AH0 N",
        "AH0 V AA1 N",
        "AO0 V AH1 N",
        "OW1 V AE1 N",
        "AA1 V AA1 N",
        "UH0 V AA1 N",
        "OW1 V AO0 N",
        "OW0 V AO1 N",
        "OW1 W AA0 N",
        "OW1 B AA0 N",
        "AO1 V AH0 N",
        "OW1 V AA0 M",
        "OW1 V",
        "UW1 V AA1 N",
        "OW2 V AA2 N",
    ];
    config.keywords_buf = Some(ways.iter().map(|w| format!("HH EY1 K {w} @KOVAN\n")).collect());
    KeywordSpotter::create(&config)
}

impl Brain {
    /// `asleep`: only "Hey Kovan" is waited for; the large models are loaded at the first waking.
    /// `card`: the model for the graphics card, if it is to be used.
    pub fn start(
        folder: &Path,
        card: Option<PathBuf>,
        asleep: bool,
        config: Arc<Mutex<Config>>,
        play: Play,
        record: Receiver<Heard>,
    ) -> Result<Brain, String> {
        let missing = |what: &str| crate::tr!("Ses modeli eksik ({what}): {}", "A voice model is missing ({what}): {}", folder.display());
        let vad = listener(folder).ok_or_else(|| missing("silero_vad.onnx"))?;
        for part in ["whisper", "supertonic"] {
            find(folder, part).ok_or_else(|| missing(part))?;
        }
        let spotter = waker(folder);
        if spotter.is_none() && asleep {
            return Err(missing("kws"));
        }
        let mouth = Arc::new(Mouth::default());
        let muted = Arc::new(AtomicBool::new(false));
        let asleep = Arc::new(AtomicBool::new(asleep));
        let left = Arc::new(AtomicU64::new(2));
        let (say, sentences) = channel();
        // Both models are loaded in their own thread when needed; what arrives meanwhile waits in line.
        let loaded = {
            let (asleep, folder, missing) = (asleep.clone(), folder.to_path_buf(), [missing("whisper"), missing("supertonic")]);
            move |which: usize| {
                while asleep.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(25));
                }
                (folder.clone(), missing[which].clone(), Instant::now())
            }
        };
        let done_loading = move |ok: bool, why: String, began: Instant| {
            if !ok {
                broken(&why);
            } else if left.fetch_sub(1, Ordering::SeqCst) == 1 {
                note(format!("models loaded in {:.1} s, {} threads", began.elapsed().as_secs_f32(), threads()));
                state("", false);
            }
        };
        if !asleep.load(Ordering::SeqCst) {
            state(t("Ses modeli yükleniyor", "Loading the voice model"), false);
        }
        {
            let (mouth, play, config, loaded, done_loading) =
                (mouth.clone(), play.clone(), config.clone(), loaded.clone(), done_loading.clone());
            std::thread::spawn(move || {
                let (folder, why, began) = loaded(1);
                let voice = supertonic(&folder);
                done_loading(voice.is_some(), why, began);
                if let Some(voice) = voice {
                    speak(voice, sentences, mouth, play, config);
                }
            });
        }
        let (send, jobs) = channel::<Job>();
        let (texts, done) = channel::<Text>();
        {
            let config = config.clone();
            std::thread::spawn(move || {
                let (folder, why, began) = loaded(0);
                let ears = Ears::open(&folder, card.as_deref());
                done_loading(ears.is_some(), why, began);
                if let Some(ears) = ears {
                    write_down(ears, &folder, jobs, texts, config);
                }
            });
        }
        {
            let (mouth, play, muted, asleep) = (mouth.clone(), play.clone(), muted.clone(), asleep.clone());
            std::thread::spawn(move || Ear::new(vad, spotter, record, send, done, mouth, play, muted, asleep, config).run());
        }
        Ok(Brain { say, mouth, play, muted, asleep })
    }

    /// Speaks but hears nothing: for trying out a voice.
    pub fn speaker(folder: &Path, config: Arc<Mutex<Config>>, play: Play) -> Brain {
        let mouth = Arc::new(Mouth::default());
        let (say, sentences) = channel();
        state(t("Ses modeli yükleniyor", "Loading the voice model"), false);
        let (theirs, out, folder) = (mouth.clone(), play.clone(), folder.to_path_buf());
        std::thread::spawn(move || match supertonic(&folder) {
            Some(voice) => {
                state("", false);
                speak(voice, sentences, theirs, out, config);
            }
            None => broken(&crate::tr!("Ses modeli açılamadı: {}", "The voice model could not be opened: {}", folder.display())),
        });
        Brain { say, mouth, play, muted: Arc::default(), asleep: Arc::default() }
    }

    /// While asleep only "Hey Kovan" is listened for, no speech is written down.
    pub fn sleep(&self, asleep: bool) {
        self.asleep.store(asleep, Ordering::SeqCst);
        if asleep {
            self.hush();
        }
    }
    pub fn say(&self, text: &str) {
        self.mouth.waiting.fetch_add(1, Ordering::SeqCst);
        let _ = self.say.send((self.mouth.round.load(Ordering::SeqCst), text.into()));
    }
    pub fn hush(&self) {
        hush(&self.mouth, &self.play);
    }
    pub fn mute(&self, muted: bool) {
        self.muted.store(muted, Ordering::SeqCst);
    }
}

fn hush(mouth: &Mouth, play: &Play) {
    mouth.round.fetch_add(1, Ordering::SeqCst);
    play.clear();
}

fn speak(voice: OfflineTts, sentences: Receiver<(u64, String)>, mouth: Arc<Mouth>, play: Play, config: Arc<Mutex<Config>>) {
    let rate = voice.sample_rate() as u32;
    while let Ok((round, text)) = sentences.recv() {
        if round == mouth.round.load(Ordering::SeqCst) && text.chars().any(char::is_alphanumeric) {
            let config = config.lock().unwrap().clone();
            let how = GenerationConfig {
                sid: config.voice,
                speed: 1.0, // (asked to speak faster, the model swallows the ends of sentences: see `faster`)
                num_steps: 5,
                extra: Some(HashMap::from([("lang".to_string(), Value::from(language_of(&text, &config.language)))])),
                ..Default::default()
            };
            let began = Instant::now();
            let (still, now) = (mouth.clone(), round);
            let made = voice.generate_with_config(&text, &how, Some(move |_: &[f32], _: f32| still.round.load(Ordering::SeqCst) == now));
            if let Some(sound) = made.filter(|_| round == mouth.round.load(Ordering::SeqCst)) {
                let mut convert = Resample::new(rate, play.rate());
                let mut samples = convert.feed(&faster(trimmed(sound.samples(), rate), rate, config.rate));
                samples.extend(convert.feed(&vec![0.0; rate as usize / 6])); // the pause between two sentences
                {
                    let mut spoken = mouth.spoken.lock().unwrap();
                    if play.left() == 0 {
                        spoken.clear();
                    }
                    spoken.push(' ');
                    spoken.push_str(&text);
                }
                note(format!(
                    "speaking: {} letters, ready in {:.2} s, lasts {:.1} s",
                    text.chars().count(),
                    began.elapsed().as_secs_f32(),
                    samples.len() as f32 / play.rate() as f32
                ));
                play.push(&samples);
            }
        }
        if mouth.waiting.fetch_sub(1, Ordering::SeqCst) == 1 {
            // Wait until all is read; a new sentence arriving meanwhile joins the line.
            while play.left() > 0 && mouth.waiting.load(Ordering::SeqCst) == 0 {
                std::thread::sleep(Duration::from_millis(20));
            }
            if mouth.waiting.load(Ordering::SeqCst) == 0 {
                *mouth.ended.lock().unwrap() = Some(Instant::now());
                tell(json!({"type": "quiet"}));
            }
        }
    }
}

fn write_down(mut ears: Ears, folder: &Path, jobs: Receiver<Job>, texts: Sender<Text>, config: Arc<Mutex<Config>>) {
    let mut next: Option<Job> = None;
    let mut usual = String::from(if crate::english_now() { "en" } else { "tr" });
    while let Some(mut job) = next.take().or_else(|| jobs.recv().ok()) {
        // If a newer version of the same speech is in line, do not bother with the old one.
        while job.speech == next.as_ref().map_or(job.speech, |n: &Job| n.speech) {
            match next.take() {
                Some(newer) => job = newer,
                None => match jobs.try_recv() {
                    Ok(newer) => next = Some(newer),
                    Err(_) => break,
                },
            }
        }
        let began = Instant::now();
        let long = job.sound.len() as f32 / RATE as f32;
        // Hear quiet speakers too: bring the peak to the same level.
        let top = job.sound.iter().fold(0f32, |m, x| m.max(x.abs())).max(0.01);
        let gain = (0.5 / top).min(12.0);
        let mut sound: Vec<f32> = job.sound.iter().map(|x| x * gain).collect();
        sound.extend(std::iter::repeat_n(0.0, RATE * 6 / 10));
        let wanted = config.lock().unwrap().language.clone();
        let (language, mut text) = ears.hear(folder, &sound, &wanted);
        let known = |l: &str| ["tr", "en"].iter().any(|k| l.trim_matches(['<', '|', '>']) == *k);
        let sure = !wanted.is_empty() || known(&language);
        if !sure && !language.is_empty() && !job.over {
            text = ears.hear(folder, &sound, &usual).1; // a short utterance can confuse the language: take the one spoken last
        } else if wanted.is_empty() && known(&language) && long > 1.2 {
            usual = language.trim_matches(['<', '|', '>']).to_string();
        }
        let text = without_repeat(&text);
        note(format!(
            "transcribed: {long:.1} s of sound in {:.2} s, language {language}, {} letters",
            began.elapsed().as_secs_f32(),
            text.chars().count()
        ));
        if texts.send(Text { speech: job.speech, version: job.version, text, sure, used: job.sound.len(), took: began.elapsed() }).is_err()
        {
            return;
        }
    }
}

/// The rate may change with the device: the converter is renewed to match.
fn at_rate(kept: &mut (u32, Resample), rate: u32) -> &mut Resample {
    if kept.0 != rate {
        *kept = (rate, Resample::new(rate, RATE as u32));
    }
    &mut kept.1
}

struct Ear {
    vad: VoiceActivityDetector,
    /// The last sample given to it.
    last: f32,
    spotter: Option<(KeywordSpotter, OnlineStream)>,
    asleep: Arc<AtomicBool>,
    /// The last three seconds while asleep, and the number of samples given to the spotter.
    recent: Vec<f32>,
    fed: usize,
    /// Just woken: the first speech begins with its name.
    called: bool,
    /// The small model thinks it heard its name; Kovan is not told until the transcript confirms it.
    unsure: Option<Instant>,
    record: Receiver<Heard>,
    jobs: Sender<Job>,
    texts: Receiver<Text>,
    mouth: Arc<Mouth>,
    play: Play,
    muted: Arc<AtomicBool>,
    config: Arc<Mutex<Config>>,
    /// The short moment before speech, so that the first syllable is not cut.
    before: Vec<f32>,
    speech: Option<Speech>,
    count: u64,
    /// The microphone changed: nothing heard counts until this much silence (samples) has passed.
    hold: usize,
    works: bool,
    /// Sound that has left the speaker so far (samples).
    played: usize,
    /// How long transcribing takes: on a slow computer partial texts must not delay the final one.
    took: Duration,
}

struct Speech {
    number: u64,
    version: u64,
    sound: Vec<f32>,
    voiced: usize,
    quiet_since: Option<Instant>,
    /// The last version asked for, and the text that came from it.
    asked: Option<u64>,
    asked_at: Instant,
    text: Option<(u64, String)>,
    /// Began while Kovan was speaking.
    over_voice: bool,
    cut: bool,
    sure: bool,
}

impl Ear {
    #[allow(clippy::too_many_arguments)]
    fn new(
        vad: VoiceActivityDetector,
        spotter: Option<KeywordSpotter>,
        record: Receiver<Heard>,
        jobs: Sender<Job>,
        texts: Receiver<Text>,
        mouth: Arc<Mouth>,
        play: Play,
        muted: Arc<AtomicBool>,
        asleep: Arc<AtomicBool>,
        config: Arc<Mutex<Config>>,
    ) -> Ear {
        let spotter = spotter.map(|s| {
            let stream = s.create_stream();
            (s, stream)
        });
        Ear {
            vad,
            last: 0.0,
            spotter,
            asleep,
            recent: vec![],
            fed: 0,
            called: false,
            unsure: None,
            record,
            jobs,
            texts,
            mouth,
            play,
            muted,
            config,
            before: vec![],
            speech: None,
            count: 0,
            hold: 0,
            works: false,
            played: 0,
            took: Duration::ZERO,
        }
    }

    fn run(mut self) {
        let mut clean = sonora::AudioProcessing::builder()
            .config(sonora::Config {
                high_pass_filter: Some(Default::default()),
                echo_canceller: Some(Default::default()),
                noise_suppression: Some(Default::default()),
                ..Default::default()
            })
            .capture_config(sonora::StreamConfig::new(RATE as u32, 1))
            .render_config(sonora::StreamConfig::new(RATE as u32, 1))
            .build();
        const FRAME: usize = RATE / 100;
        let (mut mic, mut out) = ((0, Resample::new(48_000, RATE as u32)), (0, Resample::new(48_000, RATE as u32)));
        let (mut heard, mut given, mut window) = (vec![], vec![], vec![]);
        let mut scratch = vec![0.0; FRAME];
        let (mut level, mut top, mut frames) = (0f32, 0f32, 0u64);
        let mut last_level = Instant::now();
        let mut last_note = Instant::now();
        let mut hearing = false;
        loop {
            match self.record.recv_timeout(Duration::from_millis(500)) {
                Ok(Heard::Out(rate, samples)) => given.extend(at_rate(&mut out, rate).feed(&samples)),
                Ok(Heard::Mic(rate, samples)) => heard.extend(at_rate(&mut mic, rate).feed(&samples)),
                Ok(Heard::Switched) => {
                    // Only the end of the sentence would be heard: wait for silence.
                    self.speech = None;
                    self.before.clear();
                    self.hold = RATE;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => return,
            }
            while given.len() >= FRAME {
                if given[..FRAME].iter().any(|x| x.abs() > 0.004) {
                    self.played += FRAME;
                }
                let _ = clean.process_render_f32(&[&given[..FRAME]], &mut [&mut scratch]);
                given.drain(..FRAME);
            }
            while heard.len() >= FRAME {
                let _ = clean.process_capture_f32(&[&heard[..FRAME]], &mut [&mut scratch]);
                let raw = (heard[..FRAME].iter().map(|x| x * x).sum::<f32>() / FRAME as f32).sqrt();
                heard.drain(..FRAME);
                level = level.max(raw);
                top = top.max(raw);
                frames += 1;
                window.extend_from_slice(&scratch);
            }
            let asleep = self.asleep.load(Ordering::SeqCst);
            if !asleep && last_level.elapsed() > Duration::from_millis(120) {
                let muted = self.muted.load(Ordering::SeqCst);
                tell(json!({"type": "level", "value": if muted { 0.0 } else { (level * 9.0).min(1.0) }}));
                level = 0.0;
                last_level = Instant::now();
            }
            if last_note.elapsed() > Duration::from_secs(8) {
                let muted = self.muted.load(Ordering::SeqCst);
                if frames == 0 {
                    note("no data from the microphone for 8 s");
                    state(t("Mikrofondan ses gelmiyor", "Nothing comes from the microphone"), true);
                } else if top < 0.0004 && !muted && !self.works {
                    note(format!("the microphone is almost silent: {top:.5}"));
                    state(
                        t(
                            "Seçili mikrofondan ses gelmiyor. Konuş, ötekileri de dinliyorum",
                            "Nothing comes from the chosen microphone. Speak, I am listening to the others too",
                        ),
                        true,
                    );
                } else if !muted {
                    state("", false);
                }
                (top, frames, last_note) = (0.0, 0, Instant::now());
            }
            while window.len() >= 512 {
                let part: Vec<f32> = window.drain(..512).collect();
                self.listen(&part);
            }
            while let Ok(text) = self.texts.try_recv() {
                self.written(text);
            }
            self.decide();
            // Speech goes on or is being written: Kovan must not fall asleep meanwhile.
            if self.unsure.is_some_and(|at| at.elapsed() > Duration::from_secs(4)) && self.speech.is_none() {
                self.doze_off(); // no speech followed
            }
            let now = self.speech.is_some();
            if now != hearing {
                hearing = now;
                tell(json!({"type": "hearing", "value": now}));
            }
        }
    }

    fn speaking(&self) -> bool {
        self.play.left() > 0
    }

    fn just_spoke(&self) -> bool {
        self.speaking() || self.mouth.ended.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_millis(900))
    }

    /// Asleep: only "Hey Kovan" is looked for. When heard, what follows is the start of the speech.
    fn doze(&mut self, part: &[f32]) {
        if self.speech.take().is_some() || !self.before.is_empty() {
            self.before.clear();
            self.vad.reset();
        }
        let Some((spotter, stream)) = &mut self.spotter else { return };
        stream.accept_waveform(RATE as i32, part);
        self.fed += part.len();
        self.recent.extend_from_slice(part);
        let over = self.recent.len().saturating_sub(3 * RATE);
        self.recent.drain(..over);
        let mut heard = false;
        while spotter.is_ready(stream) {
            spotter.decode(stream);
            if spotter.get_result(stream).is_some_and(|r| !r.keyword.is_empty()) {
                heard = true;
                break;
            }
        }
        if !heard && self.fed < 600 * RATE {
            return;
        }
        // The call itself is taken too: speech cut in the middle is transcribed wrongly. It is removed from the text afterwards.
        let rest = self.recent.split_off(self.recent.len().saturating_sub(RATE * 17 / 10));
        *stream = spotter.create_stream();
        self.fed = 0;
        self.recent.clear();
        if !heard || self.muted.load(Ordering::SeqCst) {
            return;
        }
        self.called = true;
        self.unsure = Some(Instant::now());
        self.asleep.store(false, Ordering::SeqCst);
        for part in rest.chunks_exact(512) {
            self.listen(part);
        }
    }

    /// Its name was really said.
    fn wake(&mut self) {
        self.unsure = None;
        note("woken by \"Hey Kovan\"");
        tell(json!({"type": "woke"}));
        let rate = self.play.rate() as f32;
        let tone = |hz: f32| {
            (0..(rate * 0.1) as usize)
                .map(move |i| (i as f32 * hz * std::f32::consts::TAU / rate).sin() * 0.09 * (1.0 - i as f32 / (rate * 0.1)))
        };
        self.play.push(&tone(660.0).chain(tone(880.0)).collect::<Vec<f32>>());
    }

    /// It was something else: go back to sleep quietly.
    fn doze_off(&mut self) {
        note("something like the name, but not it");
        (self.unsure, self.called) = (None, false);
        self.asleep.store(true, Ordering::SeqCst);
    }

    fn listen(&mut self, part: &[f32]) {
        if self.asleep.load(Ordering::SeqCst) {
            return self.doze(part);
        }
        if self.muted.load(Ordering::SeqCst) {
            if self.speech.take().is_some() || !self.before.is_empty() {
                self.before.clear();
                self.vad.reset();
            }
            return;
        }
        self.vad.accept_waveform(&brighten(part, &mut self.last)); // (what is written down stays as it is)
        while !self.vad.is_empty() {
            self.vad.pop(); // (we keep the pieces ourselves)
        }
        let voiced = self.vad.detected();
        if self.hold > 0 {
            // (Measured in sound, not in time: the time a device takes to open is not silence.)
            self.hold = if voiced { RATE } else { self.hold.saturating_sub(part.len()) };
            return;
        }
        if self.speech.is_none() && voiced {
            self.count += 1;
            self.speech = Some(Speech {
                number: self.count,
                version: 0,
                sound: std::mem::take(&mut self.before),
                voiced: 0,
                quiet_since: None,
                asked: None,
                asked_at: Instant::now(),
                text: None,
                over_voice: self.just_spoke(),
                cut: false,
                sure: false,
            });
        }
        match &mut self.speech {
            Some(speech) => {
                speech.sound.extend_from_slice(part);
                if voiced {
                    speech.voiced += part.len();
                    if speech.quiet_since.take().is_some() {
                        speech.version += 1; // paused and went on: the old text is now incomplete
                    }
                } else if speech.quiet_since.is_none() {
                    speech.quiet_since = Some(Instant::now());
                    speech.version += 1;
                }
            }
            None => {
                self.before.extend_from_slice(part);
                let over = self.before.len().saturating_sub(RATE * 45 / 100);
                self.before.drain(..over);
            }
        }
    }

    fn ask(&mut self) {
        let Some(speech) = &mut self.speech else { return };
        speech.asked = Some(speech.version);
        speech.asked_at = Instant::now();
        let _ = self.jobs.send(Job {
            speech: speech.number,
            version: speech.version,
            sound: speech.sound.clone(),
            over: speech.over_voice && !speech.cut,
        });
    }

    /// Should it be transcribed now, is the sentence over?
    fn decide(&mut self) {
        let pause = self.config.lock().unwrap().pause;
        let Some(speech) = &self.speech else { return };
        let long = speech.voiced as f32 / RATE as f32;
        match speech.quiet_since {
            Some(since) => {
                if speech.asked != Some(speech.version) && since.elapsed() >= HURRY {
                    if long < 0.16 {
                        self.speech = None; // a click, a cough
                        return;
                    }
                    self.ask();
                    return;
                }
                // It stays open until its text is there: who goes on speaking meanwhile had only paused.
                let Some((_, text)) = speech.text.as_ref().filter(|(version, _)| *version == speech.version) else { return };
                // (What may be Kovan's own voice is not kept open longer: the user's words would join it.)
                let wait = if speech.over_voice && !speech.cut { pause } else { wait_after(text, pause) };
                if since.elapsed() >= wait {
                    let speech = self.speech.take().unwrap();
                    self.finish(speech);
                }
            }
            None => {
                // Now and then while speaking: to show what is heard, and to notice an interruption.
                let answered = speech.asked.is_none() || speech.text.is_some();
                let every = if speech.over_voice && !speech.cut { 450 } else { 900 };
                let quick = self.took < Duration::from_millis(1100) || speech.over_voice && !speech.cut;
                if answered && quick && long > 0.45 && speech.asked_at.elapsed() > Duration::from_millis(every) {
                    if let Some(speech) = &mut self.speech {
                        speech.text = None;
                    }
                    self.ask();
                }
                if long > 45.0 {
                    if let Some(speech) = &mut self.speech {
                        speech.quiet_since = Some(Instant::now());
                        speech.version += 1;
                    }
                }
            }
        }
    }

    /// The echo canceller learns the room in the first seconds: only clear words such as "stop" interrupt meanwhile.
    fn may_cut(&self, text: &str) -> bool {
        let learned = self.played > 4 * RATE;
        cuts_in(text, learned && self.config.lock().unwrap().interrupt)
    }

    fn echo(&self, text: &str) -> bool {
        is_echo(text, &self.mouth.spoken.lock().unwrap())
    }

    fn written(&mut self, text: Text) {
        self.took = text.took;
        let speaking = self.speaking();
        let Some((over, cut)) = self.speech.as_ref().filter(|s| s.number == text.speech).map(|s| (s.over_voice, s.cut)) else { return };
        let echo = over && !cut && self.echo(&text.text);
        let empty = made_up(&text.text);
        if over && !cut && speaking && !echo && !empty && text.sure && self.may_cut(&text.text) {
            hush(&self.mouth, &self.play);
            tell(json!({"type": "interrupted"}));
            if let Some(speech) = &mut self.speech {
                speech.cut = true;
            }
        }
        let cut = self.speech.as_ref().is_some_and(|s| s.cut);
        if self.unsure.is_some() && is_call(&text.text) {
            self.wake(); // (show it without waiting for the speech to end)
        }
        if self.unsure.is_none() && !echo && !empty && !(over && (speaking && !cut || !text.sure)) {
            tell(json!({"type": "partial", "text": text.text}));
        }
        if let Some(speech) = &mut self.speech {
            if over && !cut && speaking && (echo || empty || !text.sure) {
                // Up to here it was our own voice: keep it out of the speech that follows.
                let old = text.used.saturating_sub(RATE * 8 / 10).min(speech.sound.len());
                speech.sound.drain(..old);
                speech.voiced = speech.voiced.saturating_sub(old);
            }
            speech.sure = text.sure;
            speech.text = Some((text.version, text.text));
        }
    }

    fn finish(&mut self, speech: Speech) {
        let mut text = speech.text.map(|(_, t)| t.trim().to_string()).unwrap_or_default();
        if self.unsure.is_none() {
            tell(json!({"type": "partial", "text": ""}));
        }
        if self.unsure.is_some() {
            if !is_call(&text) {
                return self.doze_off();
            }
            self.wake();
        }
        if std::mem::take(&mut self.called) {
            text = without_call(&text);
            if text.is_empty() {
                return; // only called: the real speech comes now
            }
        }
        if made_up(&text) {
            note("not taken as speech (noise)");
            return;
        }
        if speech.over_voice && !speech.cut {
            // While Kovan speaks: its own echo, or a sound that is not enough to interrupt.
            if self.echo(&text) {
                note("not taken as speech (echo)");
                return;
            }
            if !speech.sure || self.speaking() && !self.may_cut(&text) {
                note("not taken as speech (short sound while speaking)");
                return;
            }
            hush(&self.mouth, &self.play);
        }
        if !self.works {
            self.works = true;
            tell(json!({"type": "works"}));
        }
        let rate = self.play.rate() as f32;
        let beep: Vec<f32> = (0..(rate * 0.09) as usize)
            .map(|i| (i as f32 * 660.0 * std::f32::consts::TAU / rate).sin() * 0.07 * (1.0 - i as f32 / (rate * 0.09)))
            .collect();
        self.play.push(&beep);
        tell(json!({"type": "final", "text": text}));
    }
}
