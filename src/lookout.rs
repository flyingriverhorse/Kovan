//! Lookouts: a place on the screen, a download or a program is watched by this computer alone, and
//! when what the user waits for happens they are told, a job starts, or the computer goes off.
//! Looking runs no model. They live as long as Kovan is open.

use crate::desktop::{self, Place};
use crate::lang::t;
use crate::store;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum When {
    /// Nothing has moved there for so many seconds: a render or a progress bar has ended.
    Still(u32),
    Changes,
    /// These words appear, or (`gone`) go away.
    Words {
        words: String,
        gone: bool,
    },
    Number {
        above: bool,
        than: f64,
    },
    /// The downloads that are running in this folder end.
    Download(String),
    /// A program is closed.
    Closed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    Tell,
    /// A job for the model.
    Job(String),
    Shutdown,
    Sleep,
}

#[derive(Clone, Debug)]
pub struct Order {
    pub name: String,
    /// `None` for a download or a program.
    pub place: Option<Place>,
    pub when: When,
    pub then: Then,
}

/// A lookout as it stands.
#[derive(Clone)]
pub struct Post {
    pub id: usize,
    pub order: Order,
    pub since: Instant,
    /// What it sees now, in a few words.
    pub state: String,
}

/// What the user waited for has happened; or (`trouble`) it can no longer be watched.
#[derive(Clone, Debug)]
pub struct Rang {
    pub order: Order,
    pub saw: String,
    pub trouble: bool,
}

impl When {
    pub fn text(&self) -> String {
        match self {
            When::Still(seconds) => crate::tr!("{seconds} sn hiç değişmezse", "nothing changes for {seconds} s"),
            When::Changes => t("değişince", "it changes").into(),
            When::Words { words, gone: false } => crate::tr!("“{words}” yazınca", "“{words}” appears"),
            When::Words { words, gone: true } => crate::tr!("“{words}” kaybolunca", "“{words}” goes away"),
            When::Number { above: true, than } => crate::tr!("sayı {than} değerini geçince", "the number goes above {than}"),
            When::Number { above: false, than } => crate::tr!("sayı {than} altına inince", "the number falls below {than}"),
            When::Download(_) => t("indirme bitince", "the download ends").into(),
            When::Closed(name) => crate::tr!("{name} kapanınca", "{name} is closed"),
        }
    }
    pub fn needs_place(&self) -> bool {
        !matches!(self, When::Download(_) | When::Closed(_))
    }
    fn reads(&self) -> bool {
        matches!(self, When::Words { .. } | When::Number { .. })
    }
}

impl Then {
    pub fn text(&self) -> String {
        match self {
            Then::Tell => t("haber ver", "tell me").into(),
            Then::Job(job) => crate::tr!("şunu yap: {job}", "do this: {job}"),
            Then::Shutdown => t("bilgisayarı kapat", "shut the computer down").into(),
            Then::Sleep => t("bilgisayarı uyut", "put the computer to sleep").into(),
        }
    }
}

static POSTS: Mutex<(usize, Vec<Post>)> = Mutex::new((0, vec![]));
static OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Is there a window that will hear it ring.
pub fn open() -> bool {
    OPEN.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn list() -> Vec<Post> {
    POSTS.lock().unwrap().1.clone()
}

pub fn remove(id: usize) {
    POSTS.lock().unwrap().1.retain(|p| p.id != id);
}

const MOST: usize = 12;

pub fn add(order: Order) -> Result<usize, String> {
    match &order.when {
        when if when.needs_place() && order.place.is_none() => return Err(t("önce bir yer seç", "choose a place first").into()),
        When::Words { words, .. } if crate::document::letters(words).is_empty() => {
            return Err(t("beklenen yazıyı yaz", "write the words to wait for").into())
        }
        When::Download(folder) if loading(folder).is_none_or(|n| n == 0) => {
            return Err(t(
                "o klasörde süren bir indirme görünmüyor (Steam gibi programlar için ekrandaki yerini seç)",
                "no download is running in that folder (for programs like Steam choose the place on the screen)",
            )
            .into())
        }
        When::Closed(name) if name.trim().chars().count() < 3 || !desktop::is_running(name) => {
            return Err(crate::tr!("“{name}” şu an açık değil", "“{name}” is not open now"))
        }
        _ => {}
    }
    if matches!(&order.then, Then::Job(job) if job.trim().is_empty()) {
        return Err(t("yapılacak işi yaz", "write the job to do").into());
    }
    let mut posts = POSTS.lock().unwrap();
    if posts.1.len() >= MOST {
        return Err(crate::tr!("en çok {MOST} nöbetçi olabilir", "there can be {MOST} lookouts at most"));
    }
    posts.0 += 1;
    let id = posts.0;
    store::log("lookout", serde_json::json!({"added": order.name, "when": format!("{:?}", order.when)}));
    posts.1.push(Post { id, order, since: Instant::now(), state: t("bakıyor", "looking").into() });
    Ok(id)
}

/// How many downloads of a browser are half done in a folder.
fn loading(folder: &str) -> Option<usize> {
    let half = |name: &str| [".crdownload", ".part", ".partial", ".download", ".opdownload"].iter().any(|e| name.ends_with(e));
    let all = std::fs::read_dir(Path::new(folder)).ok()?;
    Some(all.flatten().filter(|one| half(&one.file_name().to_string_lossy().to_lowercase())).count())
}

/// What one look saw.
#[derive(Default)]
struct Seen {
    /// The place in 128 x 128 grey points.
    points: Vec<u8>,
    text: String,
    /// For a download or a program: does it still go on.
    goes_on: bool,
}

/// What earlier looks saw.
struct Judge {
    first: Vec<u8>,
    last: Vec<u8>,
    moved: Instant,
    /// How many looks in a row said yes: one alone may be a flicker or a misread digit.
    yes: u8,
    /// The words were there once: only then can they go away.
    met: bool,
}

/// Has anything moved. A few points are enough: a progress bar grows by very little.
fn differs(a: &[u8], b: &[u8]) -> bool {
    a.len() != b.len() || a.iter().zip(b).filter(|(x, y)| x.abs_diff(**y) > 9).count() >= 2
}

/// The first number in a text: "Kalan: 1.234,5 MB" -> 1234.5, "%87" -> 87, "-3" -> -3.
pub fn number_in(text: &str) -> Option<f64> {
    let from = text.find(|c: char| c.is_ascii_digit())?;
    let rest = &text[from..];
    let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',').unwrap_or(rest.len());
    let word = rest[..end].trim_end_matches(['.', ',']);
    let marks: Vec<char> = word.chars().filter(|c| !c.is_ascii_digit()).collect();
    let after = word.rfind(['.', ',']).map_or(0, |at| word.len() - at - 1);
    // The last mark is the decimal one, unless it is repeated or three digits follow the only one ("1.234").
    let decimal = marks.last().filter(|m| marks.iter().filter(|x| x == m).count() == 1 && (marks.len() > 1 || after != 3));
    let plain: String =
        word.chars().filter_map(|c| if c.is_ascii_digit() { Some(c) } else { (Some(&c) == decimal).then_some('.') }).collect();
    let minus = text[..from].trim_end().ends_with(['-', '−']);
    plain.parse::<f64>().ok().map(|n| if minus { -n } else { n })
}

impl Judge {
    fn new(now: Instant) -> Judge {
        Judge { first: vec![], last: vec![], moved: now, yes: 0, met: false }
    }

    /// `Some`: it has happened; what was seen. Otherwise `state` says how it stands.
    fn look(&mut self, when: &When, seen: &Seen, now: Instant, state: &mut String) -> Option<String> {
        if self.first.is_empty() {
            self.first = seen.points.clone();
        }
        if differs(&self.last, &seen.points) {
            self.moved = now;
        }
        self.last = seen.points.clone();
        let line = seen.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let (yes, saw) = match when {
            When::Still(seconds) => {
                let quiet = now.duration_since(self.moved).as_secs();
                *state = if quiet < 4 {
                    t("hareket var", "it moves").into()
                } else {
                    crate::tr!("{quiet} sn'dir durgun", "still for {quiet} s")
                };
                return (quiet >= *seconds as u64)
                    .then(|| crate::tr!("{seconds} saniyedir değişmedi", "nothing has changed for {seconds} seconds"));
            }
            When::Changes => (differs(&self.first, &seen.points), t("değişti", "it changed").to_string()),
            When::Words { words, gone } => {
                let there = crate::document::letters(&seen.text).contains(&crate::document::letters(words));
                self.met |= there;
                let shown = crate::session::clip(&line, 60);
                *state = if line.is_empty() { t("yazı görmüyor", "sees no text").into() } else { shown };
                (if *gone { self.met && !there } else { there }, crate::session::clip(&line, 300))
            }
            When::Number { above, than } => match number_in(&seen.text) {
                Some(n) => {
                    *state = crate::tr!("okunan: {n}", "reads {n}");
                    (if *above { n > *than } else { n < *than }, n.to_string())
                }
                None => {
                    *state = t("sayı görmüyor", "sees no number").into();
                    (false, String::new())
                }
            },
            When::Download(_) => (!seen.goes_on, t("indirme bitti", "the download has ended").into()),
            When::Closed(name) => (!seen.goes_on, crate::tr!("{name} kapandı", "{name} was closed")),
        };
        self.yes = if yes { self.yes + 1 } else { 0 };
        (self.yes >= 2).then_some(saw)
    }
}

fn points_of(picture: &image::RgbImage) -> Vec<u8> {
    let grey = image::DynamicImage::ImageRgb8(picture.clone()).into_luma8();
    image::imageops::resize(&grey, 128, 128, image::imageops::FilterType::Triangle).into_raw()
}

/// The text of a place; small ones are read enlarged.
pub fn read(picture: &image::RgbImage) -> Result<String, String> {
    let (w, h) = picture.dimensions();
    let times = (1600 / w.max(h).max(1)).clamp(1, 3);
    let large = if times > 1 {
        image::imageops::resize(picture, w * times, h * times, image::imageops::FilterType::CatmullRom)
    } else {
        picture.clone()
    };
    desktop::pages::recognise(&large).map(|lines| lines.join("\n"))
}

/// One look at a post. `Err`: it cannot be seen just now, or (true) never again.
fn look(order: &Order, before: &Judge, text: &str) -> Result<Seen, (String, bool)> {
    let goes_on = match &order.when {
        When::Download(folder) => loading(folder).is_none_or(|n| n > 0),
        When::Closed(name) => desktop::is_running(name),
        _ => {
            let place = order.place.as_ref().ok_or_else(|| (String::new(), true))?;
            let picture = desktop::look_at(place)?;
            let points = points_of(&picture);
            let same = !before.last.is_empty() && !differs(&before.last, &points);
            // (Reading text costs the most: only where something changed.)
            let text = match order.when.reads() {
                true if same && !text.is_empty() => text.to_string(),
                true => read(&picture).map_err(|why| (why, false))?,
                false => String::new(),
            };
            return Ok(Seen { points, text, goes_on: true });
        }
    };
    Ok(Seen { goes_on, ..Default::default() })
}

/// Begins to look, in a thread of its own; `tell` hears what rings.
pub fn start(tell: impl Fn(Rang) + Send + 'static) {
    OPEN.store(true, std::sync::atomic::Ordering::Relaxed);
    std::thread::spawn(move || {
        let mut judges: std::collections::HashMap<usize, (Judge, String)> = Default::default();
        let mut awake = false;
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let posts = list();
            if awake == posts.is_empty() {
                awake = !awake;
                desktop::stay_awake(awake); // (a dark or locked screen cannot be watched)
            }
            judges.retain(|id, _| posts.iter().any(|p| p.id == *id));
            for post in posts {
                let (judge, text) = judges.entry(post.id).or_insert_with(|| (Judge::new(Instant::now()), String::new()));
                let mut state = post.state.clone();
                let seen = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| look(&post.order, judge, text)))
                    .unwrap_or_else(|_| Err(("it failed inside Kovan".into(), false)));
                let rang = match seen {
                    Ok(seen) => {
                        let rang = judge.look(&post.order.when, &seen, Instant::now(), &mut state);
                        *text = seen.text;
                        rang.map(|saw| (saw, false))
                    }
                    Err((why, true)) => Some((why, true)),
                    Err((why, false)) => {
                        judge.moved = Instant::now(); // (what is not seen is not still)
                        judge.yes = 0;
                        state = crate::tr!("göremiyor: {why}", "cannot see: {why}");
                        None
                    }
                };
                if let Some((saw, trouble)) = rang {
                    remove(post.id);
                    store::log("lookout", serde_json::json!({"rang": post.order.name, "trouble": trouble}));
                    tell(Rang { order: post.order, saw, trouble });
                } else if state != post.state {
                    if let Some(one) = POSTS.lock().unwrap().1.iter_mut().find(|p| p.id == post.id) {
                        one.state = state;
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(level: u8, text: &str) -> Seen {
        Seen { points: vec![level; 100], text: text.into(), goes_on: true }
    }

    #[test]
    fn a_number_is_read_as_it_is_written() {
        let all = [
            ("Kalan: 1.234,5 MB", 1234.5),
            ("%87", 87.0),
            ("1.234", 1234.0),
            ("12.5 C", 12.5),
            ("- 3", -3.0),
            ("1,234,567.", 1234567.0),
            ("99,9", 99.9),
        ];
        for (text, number) in all {
            assert_eq!(number_in(text), Some(number), "{text}");
        }
        assert_eq!(number_in("none"), None);
    }

    #[test]
    fn it_rings_when_nothing_moves_any_more() {
        let begun = Instant::now();
        let at = |s: u64| begun + Duration::from_secs(s);
        let (mut judge, mut state) = (Judge::new(begun), String::new());
        for s in 0..20 {
            assert!(judge.look(&When::Still(30), &seen(s as u8 * 12, ""), at(s), &mut state).is_none());
        }
        assert!(judge.look(&When::Still(30), &seen(19 * 12, ""), at(40), &mut state).is_none());
        assert!(judge.look(&When::Still(30), &seen(19 * 12, ""), at(50), &mut state).is_some());
    }

    #[test]
    fn one_misread_number_does_not_ring() {
        let (now, mut state) = (Instant::now(), String::new());
        let when = When::Number { above: true, than: 100.0 };
        let mut judge = Judge::new(now);
        let mut look = |text: &str| judge.look(&when, &seen(1, text), now, &mut state);
        assert!(look("98").is_none() && look("980").is_none() && look("99").is_none() && look("101").is_none());
        assert_eq!(look("102").as_deref(), Some("102"));
    }

    #[test]
    fn words_must_have_been_there_to_go_away() {
        let (now, mut state) = (Instant::now(), String::new());
        let when = When::Words { words: "İşleniyor".into(), gone: true };
        let mut judge = Judge::new(now);
        let mut look = |text: &str| judge.look(&when, &seen(1, text), now, &mut state).is_some();
        assert!(!look("Hazır") && !look("Hazır") && !look("işleniyor…") && !look("Bitti") && look("Bitti"));
    }

    #[test]
    fn a_download_must_be_running_to_be_waited_for() {
        let folder = std::env::temp_dir().join(format!("kovan-loading-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let order = || Order { name: "x".into(), place: None, when: When::Download(folder.display().to_string()), then: Then::Tell };
        assert!(add(order()).is_err());
        std::fs::write(folder.join("big.zip.crdownload"), "x").unwrap();
        let id = add(order()).unwrap();
        assert!(list().iter().any(|p| p.id == id));
        remove(id);
        let _ = std::fs::remove_dir_all(folder);
        assert!(add(Order { name: "x".into(), place: None, when: When::Changes, then: Then::Tell }).is_err());
    }
}
