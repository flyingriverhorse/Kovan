//! The voice models: too large for Kovan's own package (1.1 GB, and 0.6 GB more for a graphics card), so they are
//! downloaded once, when the voice is first used and the user agrees. They come from the releases of sherpa-onnx, the
//! engine that runs them, and the one for the card from whisper.cpp's page; a file that is not exactly the known one
//! is not installed.

use crate::lang::t;
use crate::proc::Stop;
use crate::store;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

struct Part {
    url: &'static str,
    sha256: &'static str,
    bytes: u64,
    /// The folder in the archive; empty if the download is the file itself.
    folder: &'static str,
    /// What must be there afterwards, with full sizes.
    files: &'static [(&'static str, u64)],
}

static PARTS: [Part; 3] = [
    Part {
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx",
        sha256: "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6",
        bytes: 643_854,
        folder: "",
        files: &[("silero_vad.onnx", 643_854)],
    },
    Part {
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/sherpa-onnx-supertonic-3-tts-int8-2026-05-11.tar.bz2",
        sha256: "82fa96f91c4ef8abaae3a14a3f4153facf88bed821d1f7331cec2700f432c427",
        bytes: 128_774_318,
        folder: "sherpa-onnx-supertonic-3-tts-int8-2026-05-11",
        files: &[
            ("duration_predictor.int8.onnx", 3_700_147),
            ("text_encoder.int8.onnx", 36_416_150),
            ("vector_estimator.int8.onnx", 78_400_833),
            ("vocoder.int8.onnx", 25_991_073),
            ("voice.bin", 517_168),
            ("unicode_indexer.bin", 262_144),
            ("tts.json", 8_253),
        ],
    },
    Part {
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-whisper-turbo.tar.bz2",
        sha256: "b11acbbcd660b44a8e0df33724feb5aaa709cf65668f2823d59f656312544f22",
        bytes: 563_790_207,
        folder: "sherpa-onnx-whisper-turbo",
        files: &[("turbo-encoder.int8.onnx", 674_716_297), ("turbo-decoder.int8.onnx", 361_080_764), ("turbo-tokens.txt", 816_730)],
    },
];

/// The same Whisper for the graphics card (whisper.cpp reads no ONNX files).
static CARD: Part = Part {
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin",
    sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
    bytes: 574_041_195,
    folder: "",
    files: &[("ggml-large-v3-turbo-q5_0.bin", 574_041_195)],
};

/// Is there an NVIDIA card: its driver puts this file there.
pub fn has_nvidia() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| {
        let windows = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_default();
        cfg!(windows) && windows.join("System32").join("nvapi64.dll").is_file()
    })
}

/// Should the graphics card write speech down (`ears` of the voice settings).
pub fn uses_card(ears: &str) -> bool {
    let able = std::env::current_exe().is_ok_and(|e| e.with_file_name("kovan-card.dll").is_file());
    able && wants_card(ears, has_nvidia())
}

fn wants_card(ears: &str, nvidia: bool) -> bool {
    match ears {
        "card" => true,
        "cpu" => false,
        _ => nvidia,
    }
}

fn parts(card: bool) -> Vec<&'static Part> {
    PARTS.iter().chain(card.then_some(&CARD)).collect()
}

/// The model for the graphics card, if it is to be used and is there.
pub fn card_model(ears: &str) -> Option<PathBuf> {
    ready().filter(|folder| uses_card(ears) && CARD.whole(folder)).map(|folder| folder.join(CARD.name()))
}

/// Nothing is missing, for the card neither if it is to be used.
pub fn complete(ears: &str) -> bool {
    ready().is_some_and(|folder| parts(uses_card(ears)).iter().all(|part| part.whole(&folder)))
}

impl Part {
    /// All its files are there at full size: a copy that was cut short is shorter, and the engine
    /// would only say that it cannot open it.
    fn whole(&self, models: &Path) -> bool {
        self.files.iter().all(|(name, size)| fs::metadata(models.join(self.folder).join(name)).is_ok_and(|m| m.len() == *size))
    }
    fn name(&self) -> &'static str {
        self.url.rsplit('/').next().unwrap()
    }
}

/// Where the models may be: beside `kovan.exe`, or in the user's own folder if that one cannot be written.
fn places() -> [PathBuf; 2] {
    let beside = std::env::current_exe().unwrap_or_default().with_file_name("voice-models");
    [beside, store::log_folder().with_file_name("voice-models")]
}

/// The folder of the models if they are all there.
pub fn ready() -> Option<PathBuf> {
    places().into_iter().find(|p| PARTS.iter().all(|part| part.whole(p)))
}

/// Where they will be put, and how many bytes are still to be downloaded.
fn target(card: bool) -> (PathBuf, u64) {
    let writable = |folder: &PathBuf| {
        let try_out = folder.join("try");
        let good = fs::create_dir_all(folder).is_ok() && fs::write(&try_out, b"").is_ok();
        let _ = fs::remove_file(try_out);
        good
    };
    let [beside, own] = places();
    let folder = ready().unwrap_or_else(|| if writable(&beside) { beside } else { own });
    let left = parts(card)
        .iter()
        .filter(|p| !p.whole(&folder))
        .map(|p| p.bytes - fs::metadata(partial(&folder, p)).map_or(0, |m| m.len()).min(p.bytes))
        .sum();
    (folder, left)
}

/// Megabytes still to be downloaded.
pub fn megabytes(ears: &str) -> u64 {
    target(uses_card(ears)).1.div_ceil(1_000_000)
}

fn partial(folder: &Path, part: &Part) -> PathBuf {
    folder.join(format!("{}.part", part.name()))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// Bytes of the whole: done and all.
    Loading(u64, u64),
    /// How much of the archive is unpacked, 0-1.
    Unpacking(f32),
}

/// Downloads what is missing. If it is stopped or the connection breaks, the next call goes on from there.
pub fn fetch(ears: &str, stop: &Stop, tell: &dyn Fn(Stage)) -> Result<PathBuf, String> {
    let card = uses_card(ears);
    let (folder, _) = target(card);
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    fetch_into(&folder, &parts(card), stop, tell)?;
    // (The small wake-word model comes in Kovan's package; it must be in the same folder.)
    let (from, to) = (places()[0].join("kws"), folder.join("kws"));
    if !to.is_dir() && from.is_dir() {
        fs::create_dir_all(&to).map_err(|e| e.to_string())?;
        for one in fs::read_dir(from).into_iter().flatten().flatten() {
            fs::copy(one.path(), to.join(one.file_name())).map_err(|e| e.to_string())?;
        }
    }
    Ok(folder)
}

fn fetch_into(folder: &Path, parts: &[&Part], stop: &Stop, tell: &dyn Fn(Stage)) -> Result<(), String> {
    let wanted: Vec<&Part> = parts.iter().copied().filter(|p| !p.whole(folder)).collect();
    let all: u64 = wanted.iter().map(|p| p.bytes).sum();
    let mut before = 0;
    for part in &wanted {
        download(folder, part, stop, &|done| tell(Stage::Loading(before + done, all)))?;
        before += part.bytes;
    }
    for part in &wanted {
        let file = partial(folder, part);
        if part.folder.is_empty() {
            fs::rename(&file, folder.join(part.name())).map_err(|e| e.to_string())?;
            continue;
        }
        let new = folder.join("new");
        let _ = fs::remove_dir_all(&new);
        let done = unpack(&file, &new, part, stop, tell).and_then(|()| {
            let place = folder.join(part.folder);
            if place.exists() {
                fs::remove_dir_all(&place).map_err(|e| e.to_string())?;
            }
            fs::rename(new.join(part.folder), place).map_err(|e| e.to_string())
        });
        let _ = fs::remove_dir_all(&new);
        done?;
        let _ = fs::remove_file(&file);
    }
    Ok(())
}

fn stopped() -> String {
    t("durduruldu", "stopped").into()
}

fn download(folder: &Path, part: &Part, stop: &Stop, tell: &dyn Fn(u64)) -> Result<(), String> {
    let place = partial(folder, part);
    let mut tries = 0;
    loop {
        let had = fs::metadata(&place).map_or(0, |m| m.len());
        if had < part.bytes {
            match more(&place, had, part, stop, tell) {
                _ if stop.is_set() => return Err(stopped()),
                Ok(()) => {}
                Err(why) => {
                    // It counts as another try only if nothing came at all.
                    tries = if fs::metadata(&place).map_or(0, |m| m.len()) > had { 0 } else { tries + 1 };
                    if tries >= 4 {
                        return Err(why);
                    }
                    if !stop.sleep(Duration::from_secs(2 * tries as u64 + 1)) {
                        return Err(stopped());
                    }
                }
            }
            continue;
        }
        tell(part.bytes);
        if sum(&place, stop)? == part.sha256 {
            return Ok(());
        }
        let _ = fs::remove_file(&place);
        tries += 2;
        if tries >= 4 {
            return Err(crate::tr!("{} beklenen dosya değil, kurulmadı", "{} is not the expected file and was not installed", part.name()));
        }
    }
}

/// One connection, going on from `had`.
fn more(place: &Path, had: u64, part: &Part, stop: &Stop, tell: &dyn Fn(u64)) -> Result<(), String> {
    let agent = ureq::AgentBuilder::new()
        .tls_connector(std::sync::Arc::new(native_tls::TlsConnector::new().map_err(|e| e.to_string())?))
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(30))
        .try_proxy_from_env(part.url.starts_with("https:"))
        .build();
    let mut request = agent.get(part.url).set("User-Agent", "Kovan");
    if had > 0 {
        request = request.set("Range", &format!("bytes={had}-"));
    }
    let answer = request.call().map_err(|e| e.to_string())?;
    let mut file = fs::OpenOptions::new().create(true).append(true).open(place).map_err(|e| e.to_string())?;
    let mut done = had;
    if answer.status() != 206 {
        file.set_len(0).map_err(|e| e.to_string())?;
        done = 0;
    }
    let mut from = answer.into_reader().take(part.bytes - done);
    let mut piece = vec![0u8; 256 * 1024];
    while !stop.is_set() {
        let count = from.read(&mut piece).map_err(|e| e.to_string())?;
        if count == 0 {
            break;
        }
        file.write_all(&piece[..count]).map_err(|e| e.to_string())?;
        done += count as u64;
        tell(done);
    }
    if done < part.bytes && !stop.is_set() {
        return Err(t("bağlantı koptu", "the connection broke").into());
    }
    Ok(())
}

fn sum(file: &Path, stop: &Stop) -> Result<String, String> {
    let mut from = File::open(file).map_err(|e| e.to_string())?;
    let (mut hash, mut piece) = (Sha256::new(), vec![0u8; 1 << 20]);
    loop {
        if stop.is_set() {
            return Err(stopped());
        }
        match from.read(&mut piece).map_err(|e| e.to_string())? {
            0 => return Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect()),
            count => hash.update(&piece[..count]),
        }
    }
}

fn unpack(file: &Path, new: &Path, part: &Part, stop: &Stop, tell: &dyn Fn(Stage)) -> Result<(), String> {
    fs::create_dir_all(new.join(part.folder)).map_err(|e| e.to_string())?;
    let packed = File::open(file).map_err(|e| e.to_string())?;
    let mut place = packed.try_clone().map_err(|e| e.to_string())?; // (shares its position with `packed`)
    let mut archive = tar::Archive::new(bzip2::read::MultiBzDecoder::new(BufReader::with_capacity(1 << 20, packed)));
    let mut piece = vec![0u8; 1 << 20];
    for one in archive.entries().map_err(|e| e.to_string())? {
        let mut one = one.map_err(|e| e.to_string())?;
        // Only the files that are needed, under the names known here.
        let path = one.path().map_err(|e| e.to_string())?.into_owned();
        let Some((name, _)) = part.files.iter().find(|(name, _)| path == Path::new(part.folder).join(name)) else { continue };
        let mut out = File::create(new.join(part.folder).join(name)).map_err(|e| e.to_string())?;
        loop {
            if stop.is_set() {
                return Err(stopped());
            }
            let count = one.read(&mut piece).map_err(|e| e.to_string())?;
            if count == 0 {
                break;
            }
            out.write_all(&piece[..count]).map_err(|e| e.to_string())?;
            tell(Stage::Unpacking(place.stream_position().unwrap_or(0) as f32 / part.bytes as f32));
        }
    }
    if part.whole(new) {
        Ok(())
    } else {
        Err(t("arşivde eksik dosya var", "the archive lacks a file").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::sync::{Arc, Mutex};

    #[test]
    fn the_card_is_used_when_it_is_nvidia_or_chosen() {
        let wants = |ears| (wants_card(ears, true), wants_card(ears, false));
        assert_eq!((wants(""), wants("card"), wants("cpu")), ((true, false), (true, true), (false, false)));
        assert_eq!((parts(false).len(), parts(true).len()), (3, 4));
        assert_eq!(CARD.name(), CARD.files[0].0); // it is put there under the name of the download
        assert!(!uses_card("card")); // there is no kovan-card.dll beside the tests
    }

    /// A server that breaks the first connection half way and honours ranges.
    #[test]
    fn a_broken_download_goes_on_and_a_wrong_file_is_refused() {
        let data: Vec<u8> = (0..900_000u32).map(|n| (n * 7 % 251) as u8).collect();
        let door = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url: &'static str = Box::leak(format!("http://127.0.0.1:{}/a.bin", door.local_addr().unwrap().port()).into_boxed_str());
        let (sent, asked) = (data.clone(), Arc::new(Mutex::new(vec![])));
        let seen = asked.clone();
        std::thread::spawn(move || {
            for (n, guest) in door.incoming().flatten().enumerate() {
                let mut from = 0;
                for line in BufReader::new(&guest).lines().map_while(Result::ok).take_while(|l| !l.is_empty()) {
                    if let Some(range) = line.to_lowercase().strip_prefix("range: bytes=") {
                        from = range.trim_end_matches('-').parse().unwrap();
                    }
                }
                seen.lock().unwrap().push(from);
                let body = if n == 0 { &sent[..400_000] } else { &sent[from..] };
                let mut guest = &guest;
                let _ = write!(
                    guest,
                    "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    if from > 0 { "206 Partial Content" } else { "200 OK" },
                    sent.len() - from
                );
                let _ = guest.write_all(body);
            }
        });
        let folder = std::env::temp_dir().join(format!("kovan-models-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let good: &'static str = Box::leak(Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect::<String>().into_boxed_str());
        let part = |sha256| Part { url, sha256, bytes: 900_000, folder: "", files: &[("a.bin", 900_000)] };
        fetch_into(&folder, &[&part(good)], &Stop::default(), &|_| {}).unwrap();
        assert_eq!(fs::read(folder.join("a.bin")).unwrap(), data);
        assert_eq!(*asked.lock().unwrap(), [0, 400_000]);
        fs::remove_file(folder.join("a.bin")).unwrap();
        assert!(fetch_into(&folder, &[&part("00")], &Stop::default(), &|_| {}).is_err());
        assert!(fs::read_dir(&folder).unwrap().next().is_none());
        fs::remove_dir_all(&folder).unwrap();
    }
}
