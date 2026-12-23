//! Microphone and speaker. What goes to the speaker is also handed back: the echo is removed with it.

use crate::t;
use crate::{note, tell, Config};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde_json::json;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub enum Heard {
    /// From the microphone, mono, with its rate.
    Mic(u32, Vec<f32>),
    /// What is going to the speaker at that moment, mono, with its rate.
    Out(u32, Vec<f32>),
    /// Switched to another microphone in the middle of the conversation.
    Switched,
}

#[derive(Clone)]
pub struct Play {
    queue: Arc<Mutex<VecDeque<f32>>>,
    rate: Arc<AtomicU32>,
}

impl Play {
    fn new(rate: u32) -> Play {
        Play { queue: Arc::default(), rate: Arc::new(AtomicU32::new(rate)) }
    }
    pub fn rate(&self) -> u32 {
        self.rate.load(Ordering::SeqCst)
    }
    pub fn push(&self, samples: &[f32]) {
        self.queue.lock().unwrap().extend(samples);
    }
    pub fn clear(&self) {
        let mut queue = self.queue.lock().unwrap();
        // Not cut off abruptly: a short fade.
        let fade = (self.rate() / 60) as usize;
        queue.truncate(fade);
        let count = queue.len().max(1) as f32;
        for (at, one) in queue.iter_mut().enumerate() {
            *one *= 1.0 - at as f32 / count;
        }
    }
    pub fn left(&self) -> usize {
        self.queue.lock().unwrap().len()
    }
    fn take(&self, count: usize) -> Vec<f32> {
        let mut queue = self.queue.lock().unwrap();
        let ready = queue.len().min(count);
        let mut out: Vec<f32> = queue.drain(..ready).collect();
        out.resize(count, 0.0);
        out
    }
}

/// Opens the devices and keeps them open: opens them again if one disconnects, another is chosen,
/// or another microphone hears something while the chosen one is silent.
pub fn start(config: Arc<Mutex<Config>>) -> Result<(Play, Receiver<Heard>), String> {
    let (send, from) = channel();
    if let Some(file) = std::env::var_os("KOVAN_VOICE_IN") {
        return pretend(file, send).map(|play| (play, from));
    }
    let play = Play::new(48_000);
    let (ready, opened) = channel();
    let out = play.clone();
    std::thread::spawn(move || {
        let mut first = Some(ready);
        loop {
            let chosen = |c: &Config| (c.microphone.clone(), c.output.clone());
            let wanted = chosen(&config.lock().unwrap());
            let ears = Arc::new(Ears::default());
            match open(&wanted.0, &wanted.1, &send, &out, &ears) {
                Ok((_streams, name)) => {
                    match first.take() {
                        Some(first) => drop(first.send(Ok(()))),
                        None => crate::state("", false),
                    }
                    let mut scout: Option<Scout> = None;
                    let mut spoke = Instant::now();
                    let began = Instant::now();
                    loop {
                        std::thread::sleep(Duration::from_millis(100));
                        if let Some(why) = ears.broken.lock().unwrap().take() {
                            note(format!("audio device lost: {why}"));
                            break;
                        }
                        if chosen(&config.lock().unwrap()) != wanted {
                            break; // another microphone or speaker was chosen
                        }
                        let now = f32::from_bits(ears.loudest.swap(0, Ordering::SeqCst));
                        if now > ALIVE {
                            ears.alive.store(true, Ordering::SeqCst);
                            scout = None;
                        }
                        if scout.is_none() && !ears.alive.load(Ordering::SeqCst) && began.elapsed() > Duration::from_secs(4) {
                            note(format!("“{name}” is silent: listening to the other microphones too"));
                            scout = Some(Scout::start(&name));
                        }
                        // While Kovan speaks, nothing any microphone hears counts: it is its own sound from the speaker.
                        if out.left() > 0 {
                            spoke = Instant::now();
                        }
                        let own = spoke.elapsed() < Duration::from_millis(900);
                        if let Some(better) = scout.as_mut().and_then(|s| s.look(own)) {
                            let _ = send.send(Heard::Switched);
                            note(format!("the voice comes from “{better}”, switching to it"));
                            tell(json!({"type": "switched", "text": better, "from": name}));
                            config.lock().unwrap().microphone = better;
                            break;
                        }
                    }
                }
                Err(why) => {
                    if let Some(first) = first.take() {
                        let _ = first.send(Err(why));
                        return;
                    }
                    crate::state(&why, true);
                    std::thread::sleep(Duration::from_millis(1500));
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    });
    opened.recv().map_err(|e| e.to_string())??;
    Ok((play, from))
}

/// Below this a microphone is open but gives nothing (even a silent room is above it).
const ALIVE: f32 = 0.0006;
/// The level that counts as speech in another microphone.
const VOICE: f32 = 0.008;

#[derive(Default)]
struct Ears {
    broken: Mutex<Option<String>>,
    loudest: AtomicU32,
    alive: AtomicBool,
}

fn power(mono: &[f32]) -> f32 {
    (mono.iter().map(|x| x * x).sum::<f32>() / mono.len().max(1) as f32).sqrt()
}

fn louder(kept: &AtomicU32, now: f32) {
    let _ = kept.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |old| (now > f32::from_bits(old)).then_some(now.to_bits()));
}

/// Listens to the other microphones while the chosen one is silent; only looks at how much sound comes.
struct Scout {
    others: Vec<Other>,
}

struct Other {
    name: String,
    loudest: Arc<AtomicU32>,
    /// Its own noise floor: a humming, unused input must not count as speech.
    floor: f32,
    count: u32,
    clear: f32,
    _stream: cpal::Stream,
}

impl Scout {
    fn start(chosen: &str) -> Scout {
        let mut others = vec![];
        for device in cpal::default_host().input_devices().into_iter().flatten() {
            let name = name_of(&device);
            if name == chosen || !is_real(&name) {
                continue;
            }
            let loudest = Arc::new(AtomicU32::new(0));
            let kept = loudest.clone();
            let stream = listen(&device, move |_, mono| louder(&kept, power(&mono)), |_| {});
            match stream {
                Ok((stream, _)) => others.push(Other { name, loudest, floor: f32::MAX, count: 0, clear: 0.0, _stream: stream }),
                Err(why) => note(why),
            }
        }
        Scout { others }
    }
    /// Looked at every 100 ms; the name of the cleanest microphone that gave a speech-like sound (well above
    /// its own noise) for half a second. `own`: Kovan itself is speaking.
    fn look(&mut self, own: bool) -> Option<String> {
        for one in &mut self.others {
            let now = f32::from_bits(one.loudest.swap(0, Ordering::SeqCst));
            if own {
                (one.count, one.clear) = (0, 0.0);
                continue;
            }
            if now <= 0.0 {
                continue;
            }
            one.floor = now.min(one.floor * 1.03);
            let above = now / one.floor.max(0.0003);
            if now > VOICE && above > 5.0 {
                one.count += 2;
                one.clear += above.min(60.0);
            } else {
                one.count = one.count.saturating_sub(1);
            }
        }
        if !self.others.iter().any(|o| o.count >= 12) {
            return None;
        }
        // Several hear the same speech: a headset comes before the one on the desk, then the cleanest.
        let head = |name: &str| ["headset", "kulaklık", "airpods", "buds"].iter().any(|w| name.to_lowercase().contains(w));
        let best = self
            .others
            .iter()
            .filter(|o| o.count >= 6)
            .max_by(|a, b| (head(&a.name), a.clear).partial_cmp(&(head(&b.name), b.clear)).unwrap_or(std::cmp::Ordering::Equal))?;
        note(
            self.others
                .iter()
                .map(|o| format!("{}: heard {}, noise {:.4}", o.name, o.count, if o.floor == f32::MAX { 0.0 } else { o.floor }))
                .collect::<Vec<_>>()
                .join(" | "),
        );
        Some(best.name.clone())
    }
}

/// Devices that carry the speaker's output or another program's sound are not microphones:
/// music must not be taken for speech and switched to. "Hands-Free" is a headset's Bluetooth microphone: opening it
/// puts the headset in call mode, and Kovan is not heard. (The user can still choose them in Settings.)
fn is_real(name: &str) -> bool {
    let name = name.to_lowercase();
    ![
        "hands-free",
        "stereo mix",
        "stereo karışımı",
        "monitor of",
        "loopback",
        "what u hear",
        "wave out",
        "virtual",
        "sanal",
        "sonar",
        "cable",
        "voicemeeter",
        "voicemod",
        "obs",
        "stream",
        "line in",
        "hat girişi",
        "spdif",
        "s/pdif",
    ]
    .iter()
    .any(|part| name.contains(part))
}

fn name_of(device: &cpal::Device) -> String {
    let name = device.description().map(|d| d.name().to_string()).unwrap_or_default();
    let calls = device.id().is_ok_and(|id| for_calls(id.id()));
    with_kind(name, calls)
}

/// Windows does not always say "Hands-Free" in the name of a headset's Bluetooth microphone.
fn with_kind(name: String, calls: bool) -> String {
    if calls && !name.to_lowercase().contains("hands-free") {
        name + " Hands-Free"
    } else {
        name
    }
}

/// Is this the microphone of a Bluetooth headset, which works only in call mode? `id`: `{0.0.1.00000000}.{…}`.
#[cfg(windows)]
fn for_calls(id: &str) -> bool {
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(root: isize, key: *const u16, value: *const u16, kinds: u32, kind: *mut u32, data: *mut u16, size: *mut u32)
            -> i32;
    }
    const LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
    const TEXT: u32 = 2;
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let device = id.rsplit('.').next().unwrap_or("");
    let key = wide(&format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Capture\{device}\Properties"));
    let connection = wide("{a45c254e-df1c-4efd-8020-67d146a850e0},24");
    let mut found = [0u16; 64];
    let mut size = std::mem::size_of_val(&found) as u32;
    // SAFETY: the names end with zero, and `size` is that of the buffer in bytes.
    let code = unsafe {
        RegGetValueW(LOCAL_MACHINE, key.as_ptr(), connection.as_ptr(), TEXT, std::ptr::null_mut(), found.as_mut_ptr(), &mut size)
    };
    code == 0 && String::from_utf16_lossy(&found).starts_with("BTHHFENUM")
}

#[cfg(not(windows))]
fn for_calls(_: &str) -> bool {
    false
}

fn listen(
    mic: &cpal::Device,
    mut take: impl FnMut(u32, Vec<f32>) + Send + 'static,
    mut failed: impl FnMut(String) + Send + 'static,
) -> Result<(cpal::Stream, String), String> {
    let name = name_of(mic);
    let config = mic
        .default_input_config()
        .map_err(|e| crate::tr!("Mikrofon açılamadı ({name}): {e}", "The microphone could not be opened ({name}): {e}"))?;
    let (rate, channels) = (config.sample_rate(), config.channels() as usize);
    let about = format!("{name}, {rate} Hz, {channels} channels, {:?}", config.sample_format());
    let mut wrong = move |e: cpal::Error| {
        // (A skipped buffer is not a disconnection.)
        if !matches!(e.kind(), cpal::ErrorKind::Xrun) {
            failed(e.to_string());
        }
    };
    macro_rules! input {
        ($type:ty) => {
            mic.build_input_stream(
                config.clone().into(),
                move |data: &[$type], _: &_| {
                    take(
                        rate,
                        data.chunks_exact(channels)
                            .map(|c| c.iter().map(|s| <f32 as cpal::FromSample<$type>>::from_sample_(*s)).sum::<f32>() / channels as f32)
                            .collect(),
                    )
                },
                move |e| wrong(e),
                None,
            )
        };
    }
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => input!(f32),
        cpal::SampleFormat::I16 => input!(i16),
        cpal::SampleFormat::I32 => input!(i32),
        cpal::SampleFormat::U16 => input!(u16),
        other => {
            return Err(crate::tr!(
                "Mikrofonun biçimi desteklenmiyor ({name}): {other:?}",
                "The microphone's format is not supported ({name}): {other:?}"
            ))
        }
    }
    .map_err(|e| match e.kind() {
        cpal::ErrorKind::PermissionDenied => t(
            "Windows mikrofona izin vermiyor: Ayarlar > Gizlilik > Mikrofon > masaüstü uygulamaları",
            "Windows does not allow the microphone: Settings > Privacy > Microphone > desktop apps",
        )
        .to_string(),
        _ => crate::tr!("Mikrofon açılamadı ({name}): {e}", "The microphone could not be opened ({name}): {e}"),
    })?;
    stream.play().map_err(|e| crate::tr!("Mikrofon başlatılamadı ({name}): {e}", "The microphone could not be started ({name}): {e}"))?;
    Ok((stream, about))
}

fn open(
    wanted: &str,
    output: &str,
    send: &Sender<Heard>,
    play: &Play,
    ears: &Arc<Ears>,
) -> Result<((cpal::Stream, Option<cpal::Stream>), String), String> {
    let host = cpal::default_host();
    let all: Vec<cpal::Device> = host.input_devices().map(|d| d.collect()).unwrap_or_default();
    let names: Vec<String> = all.iter().map(name_of).collect();
    tell(json!({"type": "microphones", "names": names, "text": names.join(" | ")}));
    let mic = all
        .into_iter()
        .find(|d| !wanted.is_empty() && name_of(d) == wanted)
        .or_else(|| host.default_input_device())
        .ok_or(t("Mikrofon bulunamadı", "No microphone was found"))?;
    let (to, near, bad) = (send.clone(), ears.clone(), ears.clone());
    let (input, about) = listen(
        &mic,
        move |rate, mono| {
            louder(&near.loudest, power(&mono));
            let _ = to.send(Heard::Mic(rate, mono));
        },
        move |why| *bad.broken.lock().unwrap() = Some(why),
    )?;
    note(format!("microphone: {about}"));

    let output = speaker(output, send, play, ears);
    if output.is_none() {
        note("no speaker: listening only");
    }
    Ok(((input, output), name_of(&mic)))
}

/// Opens the speaker; what goes to it is also sent to `send`.
/// `wanted`: its name; the default one if empty or not there.
fn speaker(wanted: &str, send: &Sender<Heard>, play: &Play, ears: &Arc<Ears>) -> Option<cpal::Stream> {
    let host = cpal::default_host();
    let all: Vec<cpal::Device> = host.output_devices().map(|d| d.collect()).unwrap_or_default();
    let names: Vec<String> = all.iter().map(name_of).collect();
    tell(json!({"type": "speakers", "names": names, "text": names.join(" | ")}));
    let device = all.into_iter().find(|d| !wanted.is_empty() && name_of(d) == wanted).or_else(|| host.default_output_device())?;
    let config = device.default_output_config().ok()?;
    let (rate, channels) = (config.sample_rate(), config.channels() as usize);
    note(format!("speaker: {}, {rate} Hz, {channels} channels", name_of(&device)));
    if play.rate.swap(rate, Ordering::SeqCst) != rate {
        play.queue.lock().unwrap().clear();
    }
    let (queue, to, bad) = (play.clone(), send.clone(), ears.clone());
    let failed = move |e: cpal::Error| {
        if !matches!(e.kind(), cpal::ErrorKind::Xrun) {
            *bad.broken.lock().unwrap() = Some(e.to_string());
        }
    };
    macro_rules! output {
        ($type:ty) => {
            device.build_output_stream(
                config.clone().into(),
                move |data: &mut [$type], _: &_| {
                    let mono = queue.take(data.len() / channels);
                    for (frame, one) in data.chunks_exact_mut(channels).zip(&mono) {
                        // Only the front two of a multichannel device, so that it does not echo from all of them.
                        for (at, sample) in frame.iter_mut().enumerate() {
                            *sample = <$type as cpal::FromSample<f32>>::from_sample_(if at < 2 { *one } else { 0.0 });
                        }
                    }
                    let _ = to.send(Heard::Out(rate, mono));
                },
                failed,
                None,
            )
        };
    }
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => output!(f32),
        cpal::SampleFormat::I16 => output!(i16),
        cpal::SampleFormat::I32 => output!(i32),
        _ => return None,
    };
    let stream = stream.map_err(|e| note(format!("the speaker could not be opened: {e}"))).ok()?;
    stream.play().ok()?;
    Some(stream)
}

/// Only the speaker: the microphone is not opened at all.
pub fn start_speaker(config: Arc<Mutex<Config>>) -> Result<Play, String> {
    let (send, _) = channel();
    if let Some(file) = std::env::var_os("KOVAN_VOICE_IN") {
        let (send, from) = channel();
        std::thread::spawn(move || from.iter().for_each(drop));
        return pretend(file, send);
    }
    let play = Play::new(48_000);
    let (ready, opened) = channel();
    let out = play.clone();
    std::thread::spawn(move || loop {
        let ears = Arc::new(Ears::default());
        let wanted = config.lock().unwrap().output.clone();
        let stream = speaker(&wanted, &send, &out, &ears);
        let _ = ready.send(stream.is_some());
        while stream.is_some() && ears.broken.lock().unwrap().is_none() && config.lock().unwrap().output == wanted {
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_millis(500));
    });
    if opened.recv().unwrap_or(false) {
        Ok(play)
    } else {
        Err(t("Hoparlör açılamadı", "The speaker could not be opened").into())
    }
}

/// For tests: a WAV instead of the microphone, another WAV instead of the speaker; with its echo if wanted.
fn pretend(file: std::ffi::OsString, send: Sender<Heard>) -> Result<Play, String> {
    let mut reader = hound::WavReader::open(&file).map_err(|e| e.to_string())?;
    let rate = reader.spec().sample_rate;
    let voice: Vec<f32> = reader.samples::<i16>().map(|s| s.unwrap_or(0) as f32 / 32768.0).collect();
    let play = Play::new(rate);
    let echo: f32 = std::env::var("KOVAN_VOICE_ECHO").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let (queue, record) = (play.clone(), std::env::var_os("KOVAN_VOICE_OUT"));
    std::thread::spawn(move || {
        let step = (rate / 100) as usize;
        let mut writer = record.and_then(|p| {
            hound::WavWriter::create(
                p,
                hound::WavSpec { channels: 1, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int },
            )
            .ok()
        });
        let mut back: VecDeque<f32> = std::iter::repeat_n(0.0, rate as usize * 6 / 100).collect(); // 60 ms delay
        let began = Instant::now();
        for tick in 0u64.. {
            while began.elapsed() < Duration::from_millis(tick * 10) {
                std::thread::sleep(Duration::from_millis(1));
            }
            let out = queue.take(step);
            back.extend(&out);
            let _ = send.send(Heard::Out(rate, out.clone()));
            let at = tick as usize * step;
            let mic: Vec<f32> =
                (0..step).map(|i| voice.get(at + i).copied().unwrap_or(0.0) + back.pop_front().unwrap_or(0.0) * echo).collect();
            if let Some(writer) = &mut writer {
                out.iter().for_each(|s| drop(writer.write_sample((s.clamp(-1.0, 1.0) * 32000.0) as i16)));
                if tick % 50 == 0 {
                    let _ = writer.flush();
                }
            }
            if send.send(Heard::Mic(rate, mic)).is_err() {
                return;
            }
        }
    });
    Ok(play)
}

/// Converts a stream to another rate (low-pass filtered, seamless across pieces).
pub struct Resample {
    step: f64,
    at: f64,
    taps: usize,
    cut: f64,
    kept: Vec<f32>,
}

impl Resample {
    pub fn new(from: u32, to: u32) -> Resample {
        let cut = (to as f64 / from as f64).min(1.0) * 0.94;
        let taps = (12.0 / cut).ceil() as usize;
        Resample { step: from as f64 / to as f64, at: taps as f64, taps, cut, kept: vec![0.0; taps] }
    }
    pub fn feed(&mut self, input: &[f32]) -> Vec<f32> {
        self.kept.extend_from_slice(input);
        let mut out = Vec::with_capacity((input.len() as f64 / self.step) as usize + 2);
        while (self.at as usize) + self.taps + 1 < self.kept.len() {
            let middle = self.at as usize;
            let mut sum = 0.0;
            for i in middle + 1 - self.taps..=middle + self.taps {
                let x = i as f64 - self.at;
                let sinc = if x.abs() < 1e-9 {
                    1.0
                } else {
                    let p = std::f64::consts::PI * x * self.cut;
                    p.sin() / p
                };
                let window = 0.5 + 0.5 * (std::f64::consts::PI * x / (self.taps as f64 + 1.0)).cos();
                sum += self.kept[i] as f64 * sinc * window * self.cut;
            }
            out.push(sum as f32);
            self.at += self.step;
        }
        let done = (self.at as usize).saturating_sub(self.taps);
        self.kept.drain(..done.min(self.kept.len()));
        self.at -= done as f64;
        out
    }
}

/// Without the quiet around it: the voice model leaves almost half a second before and after each sentence.
pub fn trimmed(sound: &[f32], rate: u32) -> &[f32] {
    let margin = rate as usize / 20;
    let loud = |x: &f32| x.abs() > 0.01;
    match (sound.iter().position(loud), sound.iter().rposition(loud)) {
        (Some(first), Some(last)) => &sound[first.saturating_sub(margin)..(last + margin).min(sound.len())],
        _ => &[],
    }
}

/// Speech made `by` times faster with its pitch unchanged: pieces of 15 ms are taken from further and further on, each
/// from where it best continues the one before, and blended into it.
pub fn faster(sound: &[f32], rate: u32, by: f32) -> Vec<f32> {
    let (piece, look) = (rate as usize * 15 / 1000, rate as usize * 8 / 1000);
    if (by - 1.0).abs() < 0.01 || sound.len() < 2 * piece + look {
        return sound.to_vec();
    }
    let mut out = sound[..piece].to_vec();
    let mut at = 0;
    for step in 1.. {
        let want = (step as f32 * piece as f32 * by) as usize;
        if want + look + 2 * piece > sound.len() {
            break;
        }
        let old = &sound[at + piece..at + 2 * piece];
        // (Every third sample is enough to compare.)
        let fit = |from: usize| {
            let new = sound[from..from + piece].iter().step_by(3);
            let (same, power) = old.iter().step_by(3).zip(new).fold((0f32, 1e-6f32), |(s, p), (a, b)| (s + a * b, p + b * b));
            same / power.sqrt()
        };
        let places = (want.saturating_sub(look)..want + look).step_by(2).map(|from| (from, fit(from)));
        at = places.max_by(|a, b| a.1.total_cmp(&b.1)).map_or(want, |(from, _)| from);
        let new = &sound[at..at + piece];
        out.extend(old.iter().zip(new).enumerate().map(|(n, (a, b))| a + (b - a) * n as f32 / piece as f32));
    }
    out.extend(&sound[at + piece..]);
    out
}

/// Sound for the speech detector: with a muffled microphone (that of many webcams) it takes the middle of a sentence
/// for silence, unless the high sounds are raised. Only muffled sound is changed: in raised hiss and key clicks it
/// would hear speech. `last` is the sample before this part.
pub fn brighten(part: &[f32], last: &mut f32) -> Vec<f32> {
    let before: Vec<f32> = std::iter::once(*last).chain(part.iter().copied()).take(part.len()).collect();
    *last = part.last().copied().unwrap_or(*last);
    let all: f32 = part.iter().map(|x| x * x).sum();
    let change: f32 = part.iter().zip(&before).map(|(x, b)| (x - b) * (x - b)).sum();
    if change < 0.06 * all {
        part.iter().zip(&before).map(|(x, b)| 3.0 * (x - 0.9 * b)).collect()
    } else {
        part.to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_gets_faster_and_not_higher() {
        let tone: Vec<f32> = (0..44_100).map(|n| 0.3 * (n as f32 * 200.0 * std::f32::consts::TAU / 44_100.0).sin()).collect();
        for by in [0.8, 1.4, 1.8] {
            let out = faster(&tone, 44_100, by);
            let seconds = out.len() as f32 / 44_100.0;
            assert!((seconds - 1.0 / by).abs() < 0.07, "{by}: {seconds}");
            let waves = out.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32;
            assert!((waves / seconds - 200.0).abs() < 6.0, "{by}: {}", waves / seconds);
            assert!(out.windows(2).all(|w| (w[1] - w[0]).abs() < 0.03), "{by}: a click");
        }
        assert_eq!(faster(&tone, 44_100, 1.0), tone);
        assert_eq!(faster(&tone[..100], 44_100, 1.5), tone[..100]);
    }

    #[test]
    fn the_quiet_around_a_sentence_goes() {
        let sound = [vec![0.001; 20_000], vec![0.2; 10_000], vec![0.001; 20_000]].concat();
        assert_eq!(trimmed(&sound, 44_100).len(), 10_000 + 2 * 2205 - 1);
        assert!(trimmed(&[0.0; 500], 44_100).is_empty() && trimmed(&[], 44_100).is_empty());
    }

    #[test]
    fn only_muffled_sound_is_brightened() {
        let tone = |high: f32| (0..1024).map(|n| 0.1 * (n as f32 * high * std::f32::consts::TAU / 16000.0).sin()).collect::<Vec<_>>();
        let (low, high) = (tone(300.0), tone(3000.0));
        let mut last = 0.0;
        assert_eq!(brighten(&high, &mut last), high);
        assert_eq!(last, high[1023]);
        // In two parts it is the same as in one: no click between them.
        let (mut one, mut two) = (0.0, 0.0);
        let whole = brighten(&low, &mut one);
        assert_ne!(whole, low);
        assert_eq!(whole, [brighten(&low[..512], &mut two), brighten(&low[512..], &mut two)].concat());
        assert!(brighten(&[], &mut two).is_empty());
    }
    #[test]
    fn only_real_microphones_are_switched_to() {
        assert!(
            is_real("Microphone (Arctis Nova 7)") && is_real("Mikrofon (Realtek(R) Audio)") && is_real("Mikrofon (HD Pro Webcam C920)")
        );
        assert!(!is_real(&with_kind("Headset (Arctis Nova 7)".into(), true)));
        assert!(is_real(&with_kind("Headset (Arctis Nova 7)".into(), false)));
        assert_eq!(with_kind("Headset (Arctis Nova 7 Hands-Free)".into(), true), "Headset (Arctis Nova 7 Hands-Free)");
        assert!(!is_real("Headset (Arctis Nova 7 Hands-Free)") && !is_real("Mikrofonlu Kulaklık (WH-1000XM4 Hands-Free AG Audio)"));
        assert!(!is_real("SteelSeries Sonar - Stream (SteelSeries Sonar Virtual Audio Device)") && !is_real("Stereo Karışımı (Realtek)"));
    }

    #[test]
    fn a_tone_survives_resampling_in_pieces() {
        let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5).collect();
        let mut one = Resample::new(48_000, 16_000);
        let out: Vec<f32> = tone.chunks(333).flat_map(|c| one.feed(c)).collect();
        assert!((out.len() as i32 - 16_000).abs() < 60, "{}", out.len());
        let middle = &out[2000..14_000];
        let power = (middle.iter().map(|x| x * x).sum::<f32>() / middle.len() as f32).sqrt();
        assert!((power - 0.3535).abs() < 0.01, "{power}");
        // A 12 kHz tone cannot exist at 16 kHz: it must vanish.
        let high: Vec<f32> = (0..48_000).map(|i| (i as f32 * 12_000.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5).collect();
        let out = Resample::new(48_000, 16_000).feed(&high);
        assert!(out[1000..].iter().fold(0f32, |m, x| m.max(x.abs())) < 0.02);
    }
}
