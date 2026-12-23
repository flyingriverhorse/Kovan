#![windows_subsystem = "windows"]
//! Kovan's window. State and events are here; the look is in `look`, `view`, `side` and `panels`.

mod form;
mod look;
mod lookouts;
mod panels;
mod plan;
mod side;
mod vault;
mod view;

use eframe::egui;
use kovan::desktop::Thumb;
use kovan::desktop::{self, Call, Glow, Seen, Tray, Watch};
use kovan::engines::{self, Failure, Turn, Warm, ENGINES};
use kovan::history::{self, Chat, Entry};
use kovan::lang::{self, t};
use kovan::mcp::Server;
use kovan::models::{self, Model};
use kovan::proc::Stop;
use kovan::recipes::{self, Due, Recipe};
use kovan::second::{Look, Second};
use kovan::session::{clip, Answer, Event, FormAsk, PlanAsk, Rules, Sink, Step};
use kovan::store::{self, Settings};
use kovan::triggers::{self, Fired, Trigger, Watched};
use kovan::update::{self, Fresh};
use kovan::voice::{self, Heard, Order, Reader, Talker};
use kovan::voice_models::{self, Stage};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// If nothing is said for this long after waking, only "Hey Kovan" is waited for again.
const QUIET: Duration = Duration::from_secs(20);
/// How long an approval is waited for in a recipe that started by itself.
const PATIENCE: Duration = Duration::from_secs(600);

// (A few hundred of them at most: their size does not matter.)
#[allow(clippy::large_enum_variant)]
enum Item {
    You(String),
    Says(String),
    Step {
        id: usize,
        tool: String,
        line: String,
        detail: String,
        risk: String,
        state: Option<bool>,
        result: String,
        picture: Option<egui::TextureHandle>,
        step: Option<Step>,
        /// What the second model said of it, if it agreed.
        agreed: Option<String>,
        began: Instant,
        /// What it wrote last, and when.
        now: Option<Box<(String, Instant)>>,
    },
    Note {
        text: String,
        bad: bool,
    },
}

struct Asking {
    line: String,
    detail: String,
    why: String,
    may_always: bool,
    by_hand: bool,
    second: Option<Arc<Mutex<Look>>>,
    reply: Sender<Answer>,
    since: Instant,
}

struct Question {
    text: String,
    answer: String,
    reply: Sender<String>,
}

/// A robot check left to the user.
struct Human {
    host: String,
    reply: Sender<bool>,
    since: Instant,
    /// The window was made small for this: put it back when done.
    shrunk: bool,
}

/// The notice at the top; with a button if wanted.
struct Notice {
    text: String,
    bad: bool,
    act: Option<Act>,
}

#[derive(Clone)]
enum Act {
    RunRecipe(String),
    SkipRecipe(String),
    /// Undo this batch of work on files.
    Undo(String),
}

/// What was being done when the voice models turned out to be missing: it goes on once they are there.
#[derive(Clone, Copy, PartialEq)]
enum After {
    Talk,
    Wake,
    Nothing,
}

/// The card that downloads the voice models.
struct Fetching {
    after: After,
    megabytes: u64,
    /// The voice works already, only the model for the graphics card is missing.
    only_card: bool,
    /// `None` until the user agrees.
    work: Option<Stop>,
    stage: Arc<Mutex<Option<Stage>>>,
    ended: Arc<Mutex<Option<Result<(), String>>>>,
    failed: Option<String>,
}

/// The running recipe.
struct Cooking {
    name: String,
    /// Started by itself because its time came: nobody may be watching.
    alone: bool,
}

/// While "Show it how" is on.
struct Watching {
    _watch: Watch,
    seen: Vec<Seen>,
    shrunk: bool,
}

/// From other threads: triggers and watched steps.
enum Happening {
    Trigger(triggers::News),
    Seen(Seen),
    Rang(kovan::lookout::Rang),
}

#[derive(Clone, Copy, PartialEq)]
enum Start {
    ByHand,
    Time,
    File,
    Page,
    Program,
}

/// The recipe being edited and its old name.
struct Editing {
    recipe: Recipe,
    old: Option<String>,
    start: Start,
    folder: String,
    pattern: String,
    url: String,
    words: String,
    minutes: u32,
    program: String,
    hour: u32,
    minute: u32,
    days: [bool; 7],
    problem: Option<String>,
}

#[derive(Default)]
enum Updating {
    #[default]
    Nothing,
    Ready(Fresh),
    Working,
}

enum News {
    Update(Result<Option<Fresh>, String>, bool),
    Installed(Result<std::path::PathBuf, String>),
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    General,
    Models,
    Voice,
    Vault,
    Agents,
}

struct App {
    settings: Settings,
    rules: Rules,
    items: Vec<Item>,
    talk: Vec<Turn>,
    chat: String,
    chats: Vec<history::Head>,
    input: String,
    engine: String,
    model: String,
    running: Option<Stop>,
    /// The job the hotkey will stop.
    current: Arc<Mutex<Option<Stop>>>,
    /// The outside door, the flag that stops guests and the "Kovan is busy" flag.
    door: Option<Server>,
    pause: Stop,
    busy: Arc<AtomicBool>,
    guest_seen: Option<Instant>,
    asking: Option<Asking>,
    question: Option<Question>,
    filling: Option<vault::Filling>,
    form: Option<form::Form>,
    plan: Option<plan::Plan>,
    /// The lookout being set up, jobs of those that rang, and the computer about to go off.
    setting: Option<lookouts::Setting>,
    rings: Vec<kovan::lookout::Rang>,
    leaving: Option<lookouts::Leaving>,
    /// The second model that is looking at the step now.
    looking: Option<String>,
    /// The call the model is writing now, and how long it is so far.
    writing: Option<(String, usize)>,
    /// When something was last heard from the model or a step.
    heard: Instant,
    human: Option<Human>,
    /// The vault in Settings: entries shown, a new one being written, the last error.
    kept: Option<(Vec<kovan::secrets::Login>, Vec<kovan::secrets::Card>)>,
    adding: [String; 6],
    vault_problem: Option<String>,
    events: Receiver<Event>,
    send: Sender<Event>,
    calls: Receiver<Call>,
    news: (Sender<News>, Receiver<News>),
    tray: Tray,
    quitting: bool,
    show_settings: bool,
    tab: Tab,
    api_key: String,
    api_key_set: bool,
    with_windows: bool,
    found: Vec<bool>,
    notices: Vec<Notice>,
    copied: Option<&'static str>,
    /// The chat's stop flag and the CLI kept open between messages: they live together.
    chat_stop: Stop,
    warm: Warm,
    /// The CLI is opened once in advance when writing starts.
    preparing: bool,
    docked: bool,
    /// The window appeared only for this job: hide it again when done.
    popped: Option<Instant>,
    voice: Option<Talker>,
    /// What is said is being listened to (otherwise the voice program waits only for "Hey Kovan").
    awake: bool,
    last_word: Instant,
    busy_ear: bool,
    /// What was said last and began a job, and when.
    said: Option<(String, Instant)>,
    /// The user began to speak again right after that: they had only paused.
    goes_on: bool,
    /// The model answered "...": what was said broke off, and the rest is awaited.
    held: bool,
    loaded: bool,
    ears: (Sender<Heard>, Receiver<Heard>),
    reader: Reader,
    hearing: String,
    muted: bool,
    level: f32,
    /// The graphics card that writes speech down, or why it cannot.
    ears_now: (String, bool),
    /// What the voice program said: what is awaited or what went wrong.
    voice_state: (String, bool),
    greeted: bool,
    /// Kovan's icon, for the welcome page and the sidebar.
    pub mark: egui::TextureHandle,
    /// The voice being tried out in Settings, and what its program says.
    sample: Option<Talker>,
    fetching: Option<Fetching>,
    /// The models each engine offers; `None` while it is being asked.
    lists: BTreeMap<String, Arc<Mutex<Option<Offered>>>>,
    sample_state: Arc<Mutex<(String, bool)>>,
    microphones: Vec<String>,
    speakers: Vec<String>,
    /// Said while working, to be done when the job ends.
    queued: Option<String>,
    recipes: Vec<Recipe>,
    cooking: Option<Cooking>,
    editing: Option<Editing>,
    watching: Option<Watching>,
    happenings: (Sender<Happening>, Receiver<Happening>),
    /// Recipes that start on an event: the list shared with the watching thread, those waiting to start, recent runs.
    watched: Watched,
    fired: Vec<Fired>,
    runs: Vec<(String, Instant)>,
    missed: Vec<String>,
    /// The chat whose deletion is being asked about.
    forgetting: Option<String>,
    updating: Updating,
    /// The answer to "Check now".
    looked: Option<String>,
    frames: u32,
    from_tray: bool,
    ticked: Instant,
}

fn main() -> eframe::Result {
    store::write_crashes();
    let given: Vec<String> = std::env::args().skip(1).collect();
    let from_tray = given.iter().any(|a| a == "--tray");
    if given.iter().any(|a| a == "--updated") {
        desktop::wait_for_the_old();
    } else if desktop::already_open() {
        return Ok(()); // the open one came to the front
    }
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Kovan")
        .with_inner_size([980.0, 760.0])
        .with_min_inner_size([380.0, 260.0])
        .with_icon(egui::IconData { rgba: icon(128), width: 128, height: 128 });
    if from_tray {
        viewport = viewport.with_position([-20_000.0, 100.0]); // so that it does not flash in the first frame
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    // If the window is not drawn within twenty seconds, write down where it got stuck.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(20));
        if !DRAWN.load(Ordering::SeqCst) {
            store::crash("the window was not drawn within 20 seconds");
        }
    });
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        eframe::run_native("Kovan", options, Box::new(move |cc| Ok(Box::new(App::new(&cc.egui_ctx, from_tray)))))
    }));
    let why = match done {
        Ok(Ok(())) => return Ok(()),
        Ok(Err(e)) => e.to_string(),
        Err(_) => "an unexpected error".into(),
    };
    store::crash(&format!("the window could not be opened: {why}"));
    lang::choose(&store::load().interface);
    desktop::say_plainly(&kovan::tr!(
        "Kovan açılamadı: {why}\n\nAyrıntısı kovan.exe'nin yanındaki crash-log.txt dosyasında.",
        "Kovan could not open: {why}\n\nThe details are in crash-log.txt beside kovan.exe."
    ));
    Ok(())
}

/// The models an engine offers, or why it would not say.
type Offered = Result<Vec<Model>, String>;

static DRAWN: AtomicBool = AtomicBool::new(false);

/// Kovan's icon at one of the sizes it was drawn for, as RGBA (`assets/blender/icon.py`).
fn icon(size: usize) -> Vec<u8> {
    let png: &[u8] = match size {
        32 => include_bytes!("../../../assets/icon-32.png"),
        _ => include_bytes!("../../../assets/icon-128.png"),
    };
    image::load_from_memory(png).map(|p| p.into_rgba8().into_raw()).unwrap_or_else(|_| vec![0; size * size * 4])
}

/// Wakes the interface, also while the window is hidden.
fn poke(ctx: &egui::Context) {
    ctx.request_repaint();
    desktop::nudge();
}

impl App {
    fn new(ctx: &egui::Context, from_tray: bool) -> App {
        std::thread::spawn(|| {
            engines::sweep();
            update::sweep();
        });
        let settings = store::load();
        lang::choose(&settings.interface);
        look::fonts(ctx);
        let rules = Rules::default();
        *rules.mode.lock().unwrap() = settings.mode;
        let (send, events) = channel();
        let current: Arc<Mutex<Option<Stop>>> = Arc::default();
        let pause = Stop::default();
        let (watched, repaint, halt) = (current.clone(), ctx.clone(), pause.clone());
        let mut notices = vec![];
        if let Err(why) = desktop::stop_key(move || {
            if let Some(stop) = watched.lock().unwrap().as_ref() {
                stop.set();
            } else {
                halt.set(); // if Kovan has no job of its own, the hotkey stops the guests
            }
            poke(&repaint);
        }) {
            let text = kovan::tr!(
                "Acil durdurma kısayolu kurulamadı: {why} Durdurmak için penceredeki Durdur düğmesini kullan.",
                "The emergency stop shortcut could not be set: {why} Use the Stop button in the window."
            );
            notices.push(Notice { text, bad: true, act: None });
        }
        let (call, calls) = channel();
        let repaint = ctx.clone();
        let tray = Tray::start((icon(32), 32), move |one| {
            if one == Call::Show {
                desktop::show_self();
            }
            let _ = call.send(one);
            poke(&repaint);
        });
        // Clock: for the times of recipes and for jobs that go on while hidden.
        let repaint = ctx.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(5));
            poke(&repaint);
        });
        let mut app = App {
            settings,
            rules,
            items: vec![],
            talk: vec![],
            chat: String::new(),
            chats: history::list(),
            input: String::new(),
            engine: String::new(),
            model: String::new(),
            running: None,
            current,
            door: None,
            pause,
            busy: Arc::default(),
            guest_seen: None,
            asking: None,
            question: None,
            filling: None,
            form: None,
            plan: None,
            setting: None,
            rings: vec![],
            leaving: None,
            looking: None,
            writing: None,
            heard: Instant::now(),
            human: None,
            kept: None,
            adding: Default::default(),
            vault_problem: None,
            events,
            send,
            calls,
            news: channel(),
            tray,
            quitting: false,
            show_settings: false,
            tab: Tab::General,
            api_key: String::new(),
            api_key_set: desktop::load_key("api").is_some_and(|k| !k.is_empty()),
            with_windows: desktop::starts_with_windows(),
            found: vec![],
            notices,
            copied: None,
            mark: ctx.load_texture(
                "mark",
                egui::ColorImage::from_rgba_unmultiplied([128, 128], &icon(128)),
                egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
            ),
            sample: None,
            fetching: None,
            ears_now: Default::default(),
            lists: BTreeMap::new(),
            sample_state: Arc::default(),
            chat_stop: Stop::default(),
            warm: Warm::default(),
            preparing: false,
            docked: false,
            popped: None,
            voice: None,
            awake: false,
            last_word: Instant::now(),
            busy_ear: false,
            said: None,
            goes_on: false,
            held: false,
            loaded: false,
            ears: channel(),
            reader: Reader::default(),
            hearing: String::new(),
            muted: false,
            level: 0.0,
            voice_state: Default::default(),
            greeted: false,
            microphones: vec![],
            speakers: vec![],
            queued: None,
            recipes: recipes::load(),
            cooking: None,
            editing: None,
            watching: None,
            happenings: channel(),
            watched: Watched::default(),
            fired: vec![],
            runs: vec![],
            missed: vec![],
            forgetting: None,
            updating: Updating::Nothing,
            looked: None,
            frames: 0,
            from_tray,
            ticked: Instant::now() - Duration::from_secs(60),
        };
        app.apply_look(ctx);
        app.share_recipes();
        let (tell, repaint) = (app.happenings.0.clone(), ctx.clone());
        triggers::start(app.watched.clone(), move |news| {
            let _ = tell.send(Happening::Trigger(news));
            poke(&repaint);
        });
        let (tell, repaint) = (app.happenings.0.clone(), ctx.clone());
        kovan::lookout::start(move |rang| {
            let _ = tell.send(Happening::Rang(rang));
            poke(&repaint);
        });
        app.look_for_engines();
        app.open_or_close_door(ctx);
        app.look_for_update(ctx, false);
        if app.settings.wake {
            app.open_ears(ctx, true);
        }
        app
    }

    /// When the theme, language or hotkey changes.
    fn apply_look(&mut self, ctx: &egui::Context) {
        let light = match self.settings.theme.as_str() {
            "light" => true,
            "dark" => false,
            _ => ctx.system_theme() == Some(egui::Theme::Light),
        };
        look::dress(ctx, light);
        desktop::BEHIND.store(self.settings.background, Ordering::Relaxed);
        self.tray.set(&self.settings.talk_key, "Kovan", [t("Kovan'ı aç", "Open Kovan"), t("Konuş", "Talk"), t("Çık", "Quit")]);
    }

    /// The models `engine` offers; it is asked at the first call.
    fn models_of(&mut self, engine: &str, ctx: &egui::Context) -> Option<Offered> {
        if let Some(list) = self.lists.get(engine) {
            return list.lock().unwrap().clone();
        }
        let list = Arc::new(Mutex::new(None));
        self.lists.insert(engine.into(), list.clone());
        let (settings, engine, ctx) = (self.settings.clone(), engine.to_string(), ctx.clone());
        std::thread::spawn(move || {
            let found = models::list(&settings, &engine);
            *list.lock().unwrap() = Some(found);
            ctx.request_repaint();
        });
        None
    }

    fn look_for_engines(&mut self) {
        self.found = ENGINES.iter().map(|(id, _)| engines::available(&self.settings, id)).collect();
    }

    fn tell(&mut self, text: impl Into<String>, bad: bool) {
        self.notices.push(Notice { text: text.into(), bad, act: None });
    }

    fn sink(&self, ctx: &egui::Context) -> Sink {
        let (send, repaint) = (Mutex::new(self.send.clone()), ctx.clone());
        Arc::new(move |event| {
            let _ = send.lock().unwrap().send(event);
            poke(&repaint);
        })
    }

    /// Opens or closes the outside door as set.
    fn open_or_close_door(&mut self, ctx: &egui::Context) {
        let file = store::door_file();
        if !self.settings.guests {
            if self.door.take().is_some() {
                let _ = std::fs::remove_file(&file);
            }
            return;
        }
        if self.door.is_some() {
            return;
        }
        let made = Server::for_guests(self.rules.clone(), self.pause.clone(), self.busy.clone(), self.sink(ctx)).and_then(|door| {
            std::fs::create_dir_all(file.parent().unwrap()).and_then(|()| door.write(&file)).map(|()| door).map_err(|e| e.to_string())
        });
        match made {
            Ok(door) => self.door = Some(door),
            Err(why) => self
                .tell(kovan::tr!("Başka ajanlar için kapı açılamadı: {why}", "The door for other agents could not be opened: {why}"), true),
        }
    }

    fn keep(&mut self) {
        if let Err(why) = store::save(&self.settings) {
            self.tell(kovan::tr!("Ayarlar kaydedilemedi: {why}", "The settings could not be saved: {why}"), true);
        }
    }

    // --- updating --------------------------------------------------------------------------------

    /// `asked`: the user pressed "Check now"; it is also said when nothing is found.
    fn look_for_update(&mut self, ctx: &egui::Context, asked: bool) {
        if matches!(self.updating, Updating::Working) {
            return;
        }
        let (send, repaint, repo) = (self.news.0.clone(), ctx.clone(), self.settings.update_repo.clone());
        std::thread::spawn(move || {
            let _ = send.send(News::Update(update::look(&repo), asked));
            poke(&repaint);
        });
    }

    fn install_update(&mut self, ctx: &egui::Context) {
        let Updating::Ready(fresh) = std::mem::replace(&mut self.updating, Updating::Working) else { return };
        // The voice program must not hold its own file.
        drop((self.voice.take(), self.sample.take()));
        self.awake = false;
        let (send, repaint) = (self.news.0.clone(), ctx.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(700));
            let _ = send.send(News::Installed(update::install(&fresh)));
            poke(&repaint);
        });
    }

    fn take_news(&mut self, ctx: &egui::Context) {
        while let Ok(news) = self.news.1.try_recv() {
            match news {
                News::Update(Ok(Some(fresh)), _) => {
                    self.looked = None;
                    self.updating = Updating::Ready(fresh);
                }
                News::Update(Ok(None), asked) => {
                    self.updating = Updating::Nothing;
                    self.looked = asked.then(|| t("Yeni sürüm yok.", "There is no newer version.").into());
                }
                News::Update(Err(why), asked) => self.looked = asked.then(|| kovan::tr!("Bakılamadı: {why}", "Could not look: {why}")),
                News::Installed(Ok(program)) => match std::process::Command::new(program).arg("--updated").spawn() {
                    Ok(_) => self.quit(ctx),
                    Err(e) => self.tell(
                        kovan::tr!(
                            "Yeni sürüm kuruldu ama açılamadı: {e}. Kovan'ı kapatıp yeniden aç.",
                            "The new version is installed but did not open: {e}. Close Kovan and open it again."
                        ),
                        true,
                    ),
                },
                News::Installed(Err(why)) => {
                    self.updating = Updating::Nothing;
                    self.tell(
                        kovan::tr!(
                            "Güncellenemedi, eski sürüm yerinde duruyor: {why}",
                            "The update failed, the old version is still in place: {why}"
                        ),
                        true,
                    );
                }
            }
        }
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    // --- chats -----------------------------------------------------------------------------------

    fn new_chat(&mut self) {
        self.items.clear();
        self.talk.clear();
        self.chat.clear();
        (self.queued, self.said, self.held) = (None, None, false);
        self.model.clear();
        self.preparing = false;
        self.rules.always.lock().unwrap().clear();
        let warm = self.warm.clone();
        std::thread::spawn(move || drop(warm.lock().unwrap().take()));
    }

    fn save_chat(&mut self) {
        if !self.settings.history || self.talk.is_empty() {
            return;
        }
        if self.chat.is_empty() {
            self.chat = history::new_id();
        }
        let entries = self.items.iter().map(|item| match item {
            Item::You(text) => Entry::You { text: text.clone() },
            Item::Says(text) => Entry::Says { text: text.clone() },
            Item::Step { tool, line, risk, state, result, .. } => Entry::Step {
                line: history::without_typed(tool, line),
                ok: *state == Some(true),
                risk: risk.clone(),
                result: clip(result, 400),
            },
            Item::Note { text, bad } => Entry::Note { text: text.clone(), bad: *bad },
        });
        let title =
            self.items.iter().find_map(|i| if let Item::You(text) = i { Some(history::title_of(text)) } else { None }).unwrap_or_default();
        let at = chrono::Local::now().timestamp();
        let chat = Chat { id: self.chat.clone(), title: title.clone(), at, entries: entries.collect(), talk: self.talk.clone() };
        if let Err(why) = history::save(&chat) {
            store::log("history", serde_json::json!({"failed": why}));
            return;
        }
        self.chats.retain(|h| h.id != self.chat);
        self.chats.insert(0, history::Head { id: self.chat.clone(), title, at });
    }

    fn open_chat(&mut self, id: &str) {
        let Some(chat) = history::open(id) else {
            self.chats = history::list();
            return;
        };
        self.new_chat();
        self.chat = chat.id;
        self.talk = chat.talk;
        self.items = chat
            .entries
            .into_iter()
            .map(|entry| match entry {
                Entry::You { text } => Item::You(text),
                Entry::Says { text } => Item::Says(text),
                Entry::Step { line, ok, risk, result } => Item::Step {
                    id: 0,
                    tool: String::new(),
                    line,
                    detail: String::new(),
                    risk,
                    state: Some(ok),
                    result,
                    picture: None,
                    step: None,
                    agreed: None,
                    began: Instant::now(),
                    now: None,
                },
                Entry::Note { text, bad } => Item::Note { text, bad },
            })
            .collect();
    }

    fn forget_chat(&mut self, id: &str) {
        history::forget(id);
        self.chats.retain(|h| h.id != id);
        if self.chat == id {
            self.new_chat();
        }
    }

    // --- recipes ---------------------------------------------------------------------------------

    /// `because`: what happened, if an event started it.
    fn run_recipe(&mut self, name: &str, alone: bool, because: Option<&Fired>, ctx: &egui::Context) {
        let Some(at) = self.recipes.iter().position(|r| r.name == name) else { return };
        if self.running.is_some() {
            return;
        }
        // Written as soon as it starts: if it is cut short it must not start again for the same time.
        self.recipes[at].last = Some(recipes::Run { at: chrono::Local::now().timestamp(), ok: false });
        self.keep_recipes();
        let recipe = self.recipes[at].clone();
        if alone {
            self.new_chat();
            if desktop::is_hidden() {
                self.pop_up();
            }
        }
        self.missed.retain(|m| m != name);
        self.cooking = Some(Cooking { name: name.into(), alone });
        *self.rules.trusted.lock().unwrap() = if recipe.trust { recipe.trusted.iter().cloned().collect() } else { Default::default() };
        let mut sent = recipes::prompt(&recipe);
        let mut shown = recipe.name.clone();
        if let Some(fired) = because {
            sent += &format!(
                "\n\n[It started by itself because {}.{}{}]",
                fired.because,
                if fired.files.is_empty() { "" } else { " Work on exactly these files:\n" },
                fired.files.join("\n")
            );
            let names: Vec<&str> = fired.files.iter().take(5).map(|f| f.rsplit(['\\', '/']).next().unwrap_or(f)).collect();
            if !names.is_empty() {
                shown += &format!("\n{}", names.join(", "));
            }
        }
        self.start(shown, sent, ctx);
    }

    /// Recipes that start on an event, for the watching thread.
    fn share_recipes(&self) {
        *self.watched.lock().unwrap() = self.recipes.iter().filter_map(|r| Some((r.name.clone(), r.on.clone()?))).collect();
    }

    fn keep_recipes(&mut self) {
        self.share_recipes();
        if let Err(why) = recipes::save(&self.recipes) {
            self.tell(kovan::tr!("Tarifler kaydedilemedi: {why}", "The recipes could not be saved: {why}"), true);
        }
    }

    /// The steps that worked in this chat, and those approved by hand.
    fn steps_done(&self, from: usize) -> (Vec<String>, Vec<String>) {
        let steps: Vec<&Step> =
            self.items[from..].iter().filter_map(|i| if let Item::Step { step: Some(step), .. } = i { Some(step) } else { None }).collect();
        (steps.iter().map(|s| s.line.clone()).collect(), steps.iter().filter_map(|s| s.approved.clone()).collect())
    }

    fn last_task(&self) -> usize {
        self.items.iter().rposition(|i| matches!(i, Item::You(_))).unwrap_or(0)
    }

    /// Opens the finished job in the recipe editor.
    fn recipe_from_chat(&mut self) {
        let from = self.last_task();
        let Some(Item::You(task)) = self.items.get(from) else { return };
        let task = task.clone();
        let (steps, trusted) = self.steps_done(from);
        self.edit(Recipe { name: history::title_of(&task).chars().take(40).collect(), task, steps, trusted, ..Default::default() }, None);
    }

    fn edit(&mut self, recipe: Recipe, old: Option<String>) {
        let when = recipe.when.clone();
        let mut days = [true; 7];
        if let Some(when) = when.as_ref().filter(|w| !w.days.is_empty()) {
            days = std::array::from_fn(|n| when.days.contains(&(n as u8 + 1)));
        }
        let (hour, minute) = when.as_ref().map_or((9, 0), |w| (w.hour, w.minute));
        let mut edit = Editing {
            old,
            start: if when.is_some() { Start::Time } else { Start::ByHand },
            folder: String::new(),
            pattern: String::new(),
            url: String::new(),
            words: String::new(),
            minutes: 60,
            program: String::new(),
            hour,
            minute,
            days,
            problem: None,
            recipe,
        };
        match edit.recipe.on.clone() {
            Some(Trigger::File { folder, pattern }) => (edit.start, edit.folder, edit.pattern) = (Start::File, folder, pattern),
            Some(Trigger::Page { url, words, minutes }) => {
                (edit.start, edit.url, edit.words, edit.minutes) = (Start::Page, url, words, minutes)
            }
            Some(Trigger::Program { name }) => (edit.start, edit.program) = (Start::Program, name),
            None => {}
        }
        self.editing = Some(edit);
    }

    /// May a job be started by itself.
    fn free(&self) -> bool {
        self.running.is_none()
            && self.input.trim().is_empty()
            && self.editing.is_none()
            && self.setting.is_none()
            && self.watching.is_none()
            && (!self.awake || self.last_word.elapsed() > QUIET)
    }

    fn take_happenings(&mut self) {
        while let Ok(one) = self.happenings.1.try_recv() {
            match one {
                Happening::Seen(seen) => {
                    if let Some(watching) = &mut self.watching {
                        if watching.seen.len() < 400 {
                            desktop::add_seen(&mut watching.seen, seen);
                        }
                    }
                }
                Happening::Rang(rang) => self.rang(rang),
                Happening::Trigger(triggers::News::Trouble(text)) => self.tell(text, true),
                Happening::Trigger(triggers::News::Fired(fired)) => {
                    store::log(
                        "trigger",
                        serde_json::json!({"recipe": fired.name, "because": clip(&fired.because, 300), "files": fired.files}),
                    );
                    // If the same recipe is already waiting, its files are gathered in one job.
                    if let Some(waiting) = self.fired.iter_mut().find(|f| f.name == fired.name) {
                        waiting.files.extend(fired.files);
                        waiting.because = fired.because;
                        continue;
                    }
                    self.runs.retain(|(_, at)| at.elapsed() < Duration::from_secs(600));
                    if self.runs.iter().filter(|(name, _)| *name == fired.name).count() >= 6 {
                        // It may be starting itself with what it does: do not waste the quota.
                        if let Some(recipe) = self.recipes.iter_mut().find(|r| r.name == fired.name) {
                            recipe.on = None;
                        }
                        self.keep_recipes();
                        self.tell(kovan::tr!("“{}” on dakikada altı kez başladı; kendiliğinden başlamasını kapattım. Tarifi düzenleyip yeniden açabilirsin.", "“{}” started six times in ten minutes, so I turned its automatic start off. Edit the recipe to turn it on again.", fired.name), true);
                        continue;
                    }
                    self.runs.push((fired.name.clone(), Instant::now()));
                    self.fired.push(fired);
                }
            }
        }
    }

    /// "Watch me": what is seen while the user does the job becomes a recipe.
    fn watch_me(&mut self, ctx: &egui::Context) {
        if self.watching.is_some() || self.running.is_some() {
            return;
        }
        let (tell, repaint) = (self.happenings.0.clone(), ctx.clone());
        let watch = Watch::start(move |seen| {
            let _ = tell.send(Happening::Seen(seen));
            poke(&repaint);
        });
        let shrunk = !self.docked;
        self.watching = Some(Watching { _watch: watch, seen: vec![], shrunk });
        if shrunk {
            self.docked = true;
            desktop::dock(true);
        }
        self.read_out(&[t("İzliyorum. İşi yap, bitince bitirdim de.", "I am watching. Do the job and say done when you finish.").into()]);
    }

    fn stop_watching(&mut self, keep: bool) {
        let Some(watching) = self.watching.take() else { return };
        if watching.shrunk {
            self.undock();
        }
        if !keep {
            return;
        }
        if watching.seen.is_empty() {
            self.tell(
                t(
                    "Hiçbir adım görmedim. Yönetici olarak açılmış programlar izlenemez.",
                    "I saw no steps. Programs opened as administrator cannot be watched.",
                ),
                true,
            );
            return;
        }
        desktop::show_self();
        self.edit(Recipe { steps: watching.seen.iter().map(Seen::line).collect(), taught: true, ..Default::default() }, None);
    }

    /// The light on the edge of the screen, as Kovan's state requires.
    fn glow(&self) {
        let waits = self.plan.is_some()
            || self.leaving.is_some()
            || self.asking.is_some()
            || self.question.is_some()
            || self.filling.is_some()
            || self.form.is_some()
            || self.human.is_some();
        let guest = self.door.is_some() && matches!(self.items.last(), Some(Item::Step { state: None, .. }));
        desktop::glow(match () {
            _ if !self.settings.glow => Glow::Off,
            _ if self.watching.is_some() => Glow::Watch,
            _ if waits => Glow::Call,
            _ if self.running.is_some() || guest => Glow::Work,
            _ if self.awake => Glow::Soft,
            _ => Glow::Off,
        });
    }

    /// Recipes whose time has come, late ones, and a conversation gone quiet.
    fn tick(&mut self, ctx: &egui::Context) {
        if self.ticked.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.ticked = Instant::now();
        self.tick_lookouts(ctx);
        let now = chrono::Local::now();
        let due: Vec<(String, Due)> = self.recipes.iter().map(|r| (r.name.clone(), r.due(now))).filter(|(_, d)| *d != Due::No).collect();
        for (name, due) in due {
            // Do not take the chat away while the user is writing: it is tried again within ten minutes.
            let free = self.free();
            match due {
                Due::Now if free => {
                    self.run_recipe(&name, true, None, ctx);
                    break;
                }
                Due::Missed if !self.missed.contains(&name) => {
                    self.missed.push(name.clone());
                    self.notices.push(Notice {
                        text: kovan::tr!(
                            "“{name}” tarifinin saati, Kovan kapalı ya da meşgulken geçti.",
                            "The time of the recipe “{name}” passed while Kovan was closed or busy."
                        ),
                        bad: false,
                        act: Some(Act::RunRecipe(name)),
                    });
                }
                _ => {}
            }
        }
        if self.free() && !self.fired.is_empty() {
            let fired = self.fired.remove(0);
            self.run_recipe(&fired.name.clone(), true, Some(&fired), ctx);
        }
        if self.cooking.as_ref().is_some_and(|c| c.alone) && self.asking.as_ref().is_some_and(|a| a.since.elapsed() > PATIENCE) {
            let _ = self.asking.take().unwrap().reply.send(Answer::No);
            self.items.push(Item::Note {
                text: t("On dakika cevap gelmediği için bu adım reddedildi.", "This step was refused: no answer came for ten minutes.")
                    .into(),
                bad: false,
            });
        }
        if self.cooking.as_ref().is_some_and(|c| c.alone) && self.filling.as_ref().is_some_and(|f| f.since.elapsed() > PATIENCE) {
            let _ = self.filling.take().unwrap().ask.reply.send(None);
            self.items.push(Item::Note {
                text: t("On dakika cevap gelmediği için bu adım reddedildi.", "This step was refused: no answer came for ten minutes.")
                    .into(),
                bad: false,
            });
        }
        if self.cooking.as_ref().is_some_and(|c| c.alone) && self.form.as_ref().is_some_and(|f| f.since.elapsed() > PATIENCE) {
            self.answer_form(false);
            self.items.push(Item::Note {
                text: t("On dakika cevap gelmediği için bu adım reddedildi.", "This step was refused: no answer came for ten minutes.")
                    .into(),
                bad: false,
            });
        }
        if self.cooking.as_ref().is_some_and(|c| c.alone) && self.plan.as_ref().is_some_and(|p| p.since.elapsed() > PATIENCE) {
            self.answer_plan(false);
            self.items.push(Item::Note {
                text: t("On dakika cevap gelmediği için bu adım reddedildi.", "This step was refused: no answer came for ten minutes.")
                    .into(),
                bad: false,
            });
        }
        if self.cooking.as_ref().is_some_and(|c| c.alone) && self.human.as_ref().is_some_and(|h| h.since.elapsed() > PATIENCE) {
            let _ = self.human.as_ref().unwrap().reply.send(false);
            self.items.push(Item::Note {
                text: t(
                    "Robot doğrulaması on dakika bekledi, geçilmediği için bu adım bırakıldı.",
                    "The robot check waited ten minutes; nobody passed it, so this step was given up.",
                )
                .into(),
                bad: true,
            });
        }
        let idle = self.running.is_none() && self.watching.is_none() && self.asking.is_none() && self.last_word.elapsed() > QUIET;
        if self.awake && self.settings.wake && idle && !self.busy_ear && self.loaded {
            self.rest();
        }
        if self.popped.is_some_and(|at| at.elapsed() > Duration::from_secs(12)) && self.running.is_none() && !self.awake {
            self.popped = None;
            self.undock();
            desktop::hide_self();
        }
    }

    /// A job started while hidden: appear small in the corner.
    fn pop_up(&mut self) {
        desktop::show_hidden();
        self.docked = true;
        desktop::dock(true);
        self.popped = Some(Instant::now());
    }

    fn undock(&mut self) {
        if std::mem::take(&mut self.docked) {
            desktop::dock(false);
        }
    }

    fn end_human(&mut self) {
        self.last_word = Instant::now();
        // (If it appeared from hiding, it hides itself again when the job ends.)
        if self.human.take().is_some_and(|h| h.shrunk) && self.popped.is_none() && !self.settings.visible {
            self.undock();
        }
    }

    // --- the job ---------------------------------------------------------------------------------

    fn begin(&mut self, ctx: &egui::Context) {
        let text = self.input.trim().to_string();
        if text.is_empty() || self.running.is_some() {
            return;
        }
        self.input.clear();
        match text.to_lowercase().as_str() {
            "/voice" | "/ses" => return self.toggle_voice(ctx),
            "/voice settings" | "/ses ayarları" => {
                self.show_settings = true;
                self.tab = Tab::Voice;
                return;
            }
            "/new" | "/yeni" => return self.new_chat(),
            "/izle" | "/watch" => return self.watch_me(ctx),
            _ => {}
        }
        if ["beni izle", "izle beni", "göster öğren", "watch me"].contains(&voice::plain(&text).as_str()) {
            return self.watch_me(ctx);
        }
        if let Some(name) = recipes::meant(&self.recipes, &text).map(|r| r.name.clone()) {
            return self.run_recipe(&name, false, None, ctx);
        }
        self.cooking = None;
        self.rules.trusted.lock().unwrap().clear();
        self.start(text.clone(), text, ctx);
    }

    /// `shown` appears in the chat, `sent` goes to the model.
    fn start(&mut self, shown: String, sent: String, ctx: &egui::Context) {
        self.held = false;
        self.items.push(Item::You(shown));
        self.talk.push(Turn { user: true, text: sent });
        self.save_chat();
        self.chat_stop.clear();
        let stop = self.chat_stop.clone();
        desktop::GLIDE.store(self.settings.visible, Ordering::Relaxed);
        desktop::ASIDE.store(self.settings.aside, Ordering::Relaxed);
        kovan::web::USERS.store(self.settings.own_browser, Ordering::Relaxed);
        self.heard = Instant::now();
        self.settings.speaking = self.awake;
        self.reader = Reader::default();
        let warm = self.warm.clone();
        *self.current.lock().unwrap() = Some(stop.clone());
        self.running = Some(stop.clone());
        self.busy.store(true, Ordering::SeqCst);
        self.set_second();
        let (mut settings, talk, rules) = (self.settings.clone(), self.talk.clone(), self.rules.clone());
        // A job that started by itself does not get in the way of someone using the computer.
        settings.background |= self.cooking.as_ref().is_some_and(|c| c.alone) && !settings.visible;
        desktop::BEHIND.store(settings.background, Ordering::Relaxed);
        let (send, repaint) = (self.send.clone(), ctx.clone());
        let sink = self.sink(ctx);
        std::thread::spawn(move || {
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engines::run_task(&settings, &talk, rules, stop, sink, &warm)));
            let error = match result {
                Ok(Ok(_)) => None,
                Ok(Err(Failure::Stopped)) => Some(String::new()),
                Ok(Err(Failure::Failed(why))) => Some(why),
                Err(_) => Some(t("Kovan'da beklenmedik bir hata oldu.", "Something unexpected went wrong in Kovan.").into()),
            };
            let _ = send.send(Event::Finished { error });
            desktop::come_back();
            poke(&repaint);
        });
    }

    /// The second model as the settings have it; the one at work is kept if nothing changed.
    fn set_second(&self) {
        let mut second = self.rules.second.lock().unwrap();
        if !second.as_ref().is_some_and(|s| s.same(&self.settings)) {
            *second = Second::new(&self.settings);
        }
    }

    /// The user began to write: open the CLI meanwhile so that sending does not wait.
    fn prepare(&mut self, speaking: bool, ctx: &egui::Context) {
        if self.preparing || self.running.is_some() || !self.talk.is_empty() {
            return;
        }
        self.preparing = true;
        let mut settings = self.settings.clone();
        settings.speaking = speaking;
        self.chat_stop.clear();
        let (rules, stop, sink, warm) = (self.rules.clone(), self.chat_stop.clone(), self.sink(ctx), self.warm.clone());
        std::thread::spawn(move || engines::prepare(&settings, rules, stop, sink, &warm));
    }

    fn take_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.events.try_recv() {
            if self.running.is_none() {
                self.guest_seen = Some(Instant::now());
            }
            if self.items.len() > 600 {
                self.items.drain(..200);
            }
            self.note_heard(&event);
            match event {
                Event::Writing { .. } | Event::Progress(_) => {}
                Event::Engine { name } => {
                    self.engine = name;
                    self.model.clear();
                }
                Event::Model(model) => self.model = model,
                Event::Recipes => {
                    self.recipes = recipes::load();
                    self.share_recipes();
                }
                Event::Aside => self.docked = true,
                Event::Notify(text) => {
                    self.tray.say(self.cooking.as_ref().map_or("Kovan", |c| &c.name), &text);
                    self.read_out(std::slice::from_ref(&text));
                }
                Event::Text(text) => self.more_text(text),
                Event::Tool { id, tool, line, detail, risk } => {
                    let ready = self.reader.end();
                    self.read_out(&ready);
                    if self.settings.visible && self.running.is_some() && !self.docked && risk == "uses" {
                        self.docked = true;
                        desktop::dock(true);
                    }
                    self.items.push(Item::Step {
                        id,
                        tool,
                        line,
                        detail,
                        risk: risk.into(),
                        state: None,
                        result: String::new(),
                        picture: None,
                        step: None,
                        agreed: None,
                        began: Instant::now(),
                        now: None,
                    });
                }
                Event::ToolDone { id, ok, result, picture, step } => self.tool_done(ctx, id, ok, result, picture, step),
                Event::Ask { line, detail, why, may_always, by_hand, second, reply } => {
                    let how = if by_hand {
                        t("Bunu ekrandan onaylaman gerekiyor.", "You need to approve this one on the screen.")
                    } else {
                        t("İzin veriyor musun?", "Do you allow it?")
                    };
                    self.read_out(&[format!("{why} {how}")]);
                    self.last_word = Instant::now();
                    self.asking = Some(Asking { line, detail, why, may_always, by_hand, second, reply, since: Instant::now() });
                }
                Event::Looking(name) => self.looking = name,
                Event::Looked => self.tell_objection(),
                Event::Agreed { name, why } => self.note_agreed(&name, &why),
                Event::Form(ask) => self.show_form(ask),
                Event::Plan(ask) => self.show_plan(ask),
                Event::Batch { id, count, deleted } => self.note_batch(id, count, deleted),
                Event::Question { text, reply } => {
                    self.read_out(std::slice::from_ref(&text));
                    self.last_word = Instant::now();
                    self.question = Some(Question { text, answer: String::new(), reply });
                }
                Event::Secret(ask) => {
                    self.read_out(&[t(
                        "Bu sayfaya giriş gerekiyor. Ekrandan onaylar mısın?",
                        "This page needs your details. Can you approve on the screen?",
                    )
                    .into()]);
                    self.last_word = Instant::now();
                    self.filling = Some(vault::Filling::new(ask));
                }
                Event::Human { host, reply } => self.show_human(host, reply),
                Event::HumanDone => self.end_human(),
                Event::Notice(text) => self.items.push(Item::Note { text, bad: false }),
                Event::Finished { error } => self.ended(error, ctx),
            }
        }
    }

    /// The second model has spoken on the open card: an objection is said aloud, and can no longer be passed over by voice.
    fn tell_objection(&mut self) {
        let Some(ask) = &mut self.asking else { return };
        let Some(look) = ask.second.as_ref().map(|s| s.lock().unwrap().clone()) else { return };
        if let Some(said) = look.said.filter(|s| s.agrees == Some(false)) {
            ask.by_hand = true;
            let text = kovan::tr!("{} buna katılmıyor. {}", "{} does not agree. {}", look.name, said.why);
            self.read_out(&[text]);
        }
    }

    /// A card with a list needs room: grow for it. True if Kovan was small in the corner.
    fn grow(&mut self) -> bool {
        if desktop::is_hidden() {
            self.pop_up();
        }
        let grown = self.docked && !desktop::on_edge();
        if grown {
            self.undock();
        }
        self.last_word = Instant::now();
        grown
    }

    fn show_plan(&mut self, ask: PlanAsk) {
        let grown = self.grow();
        let plan = plan::Plan::new(ask, grown);
        self.read_out(&[format!("{} {}", plan.summary(), t("Listeye ekrandan bakar mısın?", "Please look at the list on the screen."))]);
        self.plan = Some(plan);
    }

    /// The way back stays at hand at the top until it is closed.
    fn note_batch(&mut self, id: String, count: usize, deleted: usize) {
        let text = if deleted > 0 {
            kovan::tr!(
                "{count} dosyada iş yapıldı ({deleted} tanesi Geri Dönüşüm Kutusu'nda).",
                "{count} files done ({deleted} of them in the Recycle Bin)."
            )
        } else {
            kovan::tr!("{count} dosyada iş yapıldı.", "{count} files done.")
        };
        self.notices.retain(|n| !matches!(n.act, Some(Act::Undo(_))));
        self.notices.push(Notice { text, bad: false, act: Some(Act::Undo(id)) });
    }

    fn undo_batch(&mut self, id: &str) {
        match kovan::files::undo(Some(id)) {
            Ok(told) => {
                let mut text = kovan::tr!("Geri alındı: {} dosya eski yerinde.", "Undone: {} files are back in place.", told.back);
                if told.in_bin > 0 {
                    text += &kovan::tr!(
                        " Silinen {} dosyayı Geri Dönüşüm Kutusu'ndan geri yükleyebilirsin.",
                        " The deleted ones ({}) can be restored from the Recycle Bin.",
                        told.in_bin
                    );
                }
                if !told.stayed.is_empty() {
                    text += &kovan::tr!(
                        " {} dosya sonradan değiştiği için olduğu gibi kaldı.",
                        " {} stayed as they are, because they changed since.",
                        told.stayed.len()
                    );
                }
                self.tell(text, !told.stayed.is_empty());
            }
            Err(why) => self.tell(kovan::tr!("Geri alınamadı: {why}", "It could not be undone: {why}"), true),
        }
    }

    fn show_form(&mut self, ask: FormAsk) {
        // The list needs room: grow for it, and go back to the corner afterwards.
        let grown = self.grow();
        let form = form::Form::new(ask, grown);
        self.read_out(&[format!(
            "{} {}",
            form.summary(),
            t("Formu dolduruyorum, ekrandan onaylar mısın?", "Please look at the form on the screen before I fill it in.")
        )]);
        self.form = Some(form);
    }

    fn show_human(&mut self, host: String, reply: Sender<bool>) {
        let text = kovan::tr!(
            "{host} bir robot doğrulaması istiyor. Tarayıcıda sen geç, gerisini ben sürdürürüm.",
            "{host} asks for a robot check. Pass it in the browser and I will go on."
        );
        self.read_out(std::slice::from_ref(&text));
        self.tray.say(t("Kovan seni bekliyor", "Kovan is waiting for you"), &text);
        self.last_word = Instant::now();
        // Stay small in the corner: the check must not be left behind Kovan.
        let shrunk = !self.docked;
        if desktop::is_hidden() {
            self.pop_up();
        } else if shrunk {
            self.docked = true;
            desktop::dock(true);
        }
        self.human = Some(Human { host, reply, since: Instant::now(), shrunk });
    }

    fn more_text(&mut self, text: String) {
        if self.awake {
            let ready = self.reader.more(&text);
            self.read_out(&ready);
        }
        match self.items.last_mut() {
            Some(Item::Says(so_far)) => so_far.push_str(&text),
            _ => self.items.push(Item::Says(text.trim_start().to_string())),
        }
    }

    /// Between two steps: is the model writing something, and since when is it silent.
    fn note_heard(&mut self, event: &Event) {
        self.heard = Instant::now();
        if let (Event::Progress(line), Some(Item::Step { now, state: None, .. })) = (event, self.items.last_mut()) {
            *now = Some(Box::new((line.clone(), Instant::now())));
        }
        self.writing = if let Event::Writing { tool, length } = event { Some((tool.clone(), *length)) } else { None };
    }

    fn note_agreed(&mut self, name: &str, why: &str) {
        if let Some(Item::Step { agreed, state: None, .. }) = self.items.last_mut() {
            *agreed = Some(kovan::tr!("{name} de uygun buldu: {why}", "{name} agrees: {why}"));
        }
    }

    fn ended(&mut self, error: Option<String>, ctx: &egui::Context) {
        let ready = self.reader.end();
        self.read_out(&ready);
        if error.as_ref().is_some_and(|why| !why.is_empty()) {
            self.read_out(&[t(
                "Olmadı, bir hata çıktı. Ayrıntısı ekranda.",
                "That did not work, there was an error. The details are on the screen.",
            )
            .into()]);
        }
        self.finish(error);
        if let Some(next) = self.queued.take() {
            self.input = if self.held { self.whole(next) } else { next };
            self.begin(ctx);
        }
    }

    fn tool_done(&mut self, ctx: &egui::Context, id: usize, ok: bool, said: String, thumb: Option<Thumb>, done: Option<Step>) {
        // (Tools run in turn: when one has ended no question can be waiting either.)
        self.asking = None;
        self.question = None;
        self.filling = None;
        self.form = None;
        self.plan = None;
        self.looking = None;
        let texture = thumb.map(|t| {
            let image = egui::ColorImage::from_rgba_unmultiplied([t.width, t.height], &t.rgba);
            ctx.load_texture(format!("shot-{id}"), image, egui::TextureOptions::LINEAR)
        });
        let found = self.items.iter_mut().rev().find(|i| matches!(i, Item::Step { id: one, state: None, .. } if *one == id));
        if let Some(Item::Step { state, result, picture, step, .. }) = found {
            *state = Some(ok);
            *result = clip(&said, 4000);
            *picture = texture;
            *step = done;
        }
    }

    fn finish(&mut self, error: Option<String>) {
        let quiet = self.heard.elapsed().as_secs();
        store::log("end", serde_json::json!({"error": error, "quiet_seconds": quiet, "writing": self.writing}));
        self.writing = None;
        self.running = None;
        self.busy.store(false, Ordering::SeqCst);
        *self.current.lock().unwrap() = None;
        desktop::BEHIND.store(self.settings.background, Ordering::Relaxed);
        self.asking = None;
        self.question = None;
        self.filling = None;
        self.form = None;
        self.plan = None;
        self.looking = None;
        self.end_human();
        self.last_word = Instant::now();
        if self.popped.is_some() {
            self.popped = Some(Instant::now());
        }
        for item in &mut self.items {
            if let Item::Step { state: state @ None, .. } = item {
                *state = Some(false);
            }
        }
        // So that the model knows in the next message what it said and did.
        let last = self.last_task();
        let from = (last + 1).min(self.items.len());
        let mut told = String::new();
        let mut steps = vec![];
        let mut answer = String::new();
        for item in &self.items[from..] {
            match item {
                Item::Says(text) => {
                    told += &format!("{text}\n");
                    answer = text.clone();
                }
                Item::Step { line, state, .. } => {
                    steps.push(format!("- {} ({})", clip(line, 200), if *state == Some(true) { "done" } else { "not done" }))
                }
                _ => {}
            }
        }
        if !steps.is_empty() {
            let from = steps.len().saturating_sub(40);
            told += &format!("\n[steps I took]\n{}", steps[from..].join("\n"));
        }
        if let Some(cooking) = self.cooking.take() {
            let (steps, trusted) = self.steps_done(last);
            if let Some(recipe) = self.recipes.iter_mut().find(|r| r.name == cooking.name) {
                if let Some(run) = &mut recipe.last {
                    run.ok = error.is_none();
                }
                if error.is_none() {
                    if recipe.steps.is_empty() {
                        recipe.steps = steps;
                    }
                    for one in trusted {
                        if !recipe.trusted.contains(&one) {
                            recipe.trusted.push(one);
                        }
                    }
                }
                self.keep_recipes();
            }
        }
        self.rules.trusted.lock().unwrap().clear();
        self.held = error.is_none() && self.settings.speaking && steps.is_empty() && ["...", "…"].contains(&answer.trim());
        if desktop::is_hidden() && !self.held {
            let text = match &error {
                None => history::title_of(&answer.replace(['*', '`', '#'], "")),
                Some(why) if why.is_empty() => t("Durduruldu.", "Stopped.").into(),
                Some(why) => clip(why, 120),
            };
            self.tray.say(
                if error.is_none() { t("Kovan bitirdi", "Kovan is done") } else { t("Kovan bitiremedi", "Kovan could not finish") },
                &text,
            );
        }
        match error {
            None => {}
            Some(why) if why.is_empty() => {
                told += "\n[the user stopped me here]";
                self.items.push(Item::Note { text: t("Durduruldu.", "Stopped.").into(), bad: false });
            }
            Some(why) => {
                told += "\n[it ended with an error]";
                self.items.push(Item::Note { text: why, bad: true });
            }
        }
        if let (true, Some(last)) = (self.held, self.items.last_mut()) {
            *last = Item::Note { text: t("Devamını bekliyorum…", "Waiting for the rest…").into(), bad: false };
        }
        self.talk.push(Turn { user: false, text: told.trim().to_string() });
        self.save_chat();
    }

    // --- voice -----------------------------------------------------------------------------------

    fn read_out(&self, sentences: &[String]) {
        if let (Some(voice), true) = (&self.voice, self.awake) {
            sentences.iter().filter(|s| s.chars().any(char::is_alphanumeric)).for_each(|s| voice.say(s));
        }
    }

    /// Opens the voice program; if `asleep`, only "Hey Kovan" is waited for.
    fn open_ears(&mut self, ctx: &egui::Context, asleep: bool) {
        if self.lacks_voice(if asleep { After::Wake } else { After::Talk }) {
            return;
        }
        self.voice_state = Default::default();
        (self.level, self.greeted, self.loaded, self.muted, self.busy_ear) = (0.0, false, false, false, false);
        let (send, repaint) = (Mutex::new(self.ears.0.clone()), ctx.clone());
        let hear = Arc::new(move |heard| {
            let _ = send.lock().unwrap().send(heard);
            poke(&repaint);
        });
        self.sample = None;
        while self.ears.1.try_recv().is_ok() {} // (left over from the previous conversation)
        match Talker::start(&self.settings.voice, asleep, hear) {
            Ok(talker) => {
                self.voice = Some(talker);
                self.awake = !asleep;
                if self.awake {
                    self.voice_state = (t("Ses açılıyor", "Starting the voice").into(), false);
                }
            }
            Err(why) => self.tell(why, true),
        }
    }

    /// The voice models are not there: offers to download them.
    fn lacks_voice(&mut self, after: After) -> bool {
        if let Some(fetching) = &mut self.fetching {
            fetching.after = after;
        } else if voice_models::complete(&self.settings.voice.ears) || (after == After::Wake && voice_models::ready().is_some()) {
            return false; // (nobody may be there to be asked about the card: "Hey Kovan" must work without its model)
        } else {
            self.fetching = Some(Fetching {
                after,
                megabytes: voice_models::megabytes(&self.settings.voice.ears),
                only_card: voice_models::ready().is_some(),
                work: None,
                stage: Arc::default(),
                ended: Arc::default(),
                failed: None,
            });
        }
        self.show_settings = false; // (the card is behind it)
        true
    }

    fn fetch_voice(&mut self, ctx: &egui::Context) {
        let Some(fetching) = &mut self.fetching else { return };
        let stop = Stop::default();
        fetching.work = Some(stop.clone());
        fetching.failed = None;
        let (stage, ended, ctx) = (fetching.stage.clone(), fetching.ended.clone(), ctx.clone());
        let ears = self.settings.voice.ears.clone();
        std::thread::spawn(move || {
            let done = voice_models::fetch(&ears, &stop, &|now| {
                *stage.lock().unwrap() = Some(now);
                ctx.request_repaint_after(Duration::from_millis(200));
            });
            voice::note(&match &done {
                Ok(folder) => format!("the voice models were downloaded to {}", folder.display()),
                Err(why) => format!("the voice models could not be downloaded: {why}"),
            });
            *ended.lock().unwrap() = Some(done.map(|_| ()));
            poke(&ctx);
        });
    }

    /// The download has ended: go on with what was wanted, or say why not.
    fn take_fetched(&mut self, ctx: &egui::Context) {
        let Some(fetching) = &mut self.fetching else { return };
        let Some(done) = fetching.ended.lock().unwrap().take() else { return };
        *fetching.stage.lock().unwrap() = None;
        fetching.work = None;
        if let Err(why) = done {
            fetching.megabytes = voice_models::megabytes(&self.settings.voice.ears);
            fetching.only_card = voice_models::ready().is_some();
            fetching.failed = Some(why);
            return;
        }
        let after = fetching.after;
        self.fetching = None;
        self.go_on(after, ctx);
    }

    /// The user does without the model for the graphics card: the processor writes, and it is not asked again.
    fn without_card(&mut self, ctx: &egui::Context) {
        let Some(fetching) = self.fetching.take() else { return };
        self.settings.voice.ears = "cpu".into();
        self.keep();
        self.go_on(fetching.after, ctx);
    }

    /// Another choice of what writes speech down: a voice that is open starts again with it.
    fn change_ears(&mut self, ctx: &egui::Context) {
        self.ears_now = Default::default();
        if self.voice.is_some() {
            let asleep = !self.awake;
            drop(self.voice.take());
            self.awake = false;
            self.open_ears(ctx, asleep);
        } else if voice_models::uses_card(&self.settings.voice.ears) {
            self.lacks_voice(After::Nothing);
        }
    }

    fn go_on(&mut self, after: After, ctx: &egui::Context) {
        match after {
            After::Talk if !self.awake => self.toggle_voice(ctx),
            After::Wake if self.voice.is_none() => self.open_ears(ctx, true),
            _ => self.tell(t("Ses hazır.", "The voice is ready."), false),
        }
    }

    /// Lets the chosen voice be heard, without a conversation if there is none.
    fn try_voice(&mut self, ctx: &egui::Context) {
        if !self.awake && self.sample.is_none() {
            if self.lacks_voice(After::Nothing) {
                return;
            }
            let (state, repaint) = (Arc::new(Mutex::new((String::new(), false))), ctx.clone());
            self.sample_state = state.clone();
            let hear = Arc::new(move |heard| {
                if let Heard::State { text, bad, .. } = heard {
                    *state.lock().unwrap() = (text, bad);
                    poke(&repaint);
                }
            });
            match Talker::sample(&self.settings.voice, hear) {
                Ok(talker) => self.sample = Some(talker),
                Err(why) => *self.sample_state.lock().unwrap() = (why, true),
            }
        }
        if let Some(talker) = if self.awake { &self.voice } else { &self.sample } {
            talker.configure(&self.settings.voice);
            talker.hush();
            talker.say(t("Merhaba, sesim böyle.", "Hello, this is what my voice is like."));
        }
    }

    fn toggle_voice(&mut self, ctx: &egui::Context) {
        self.last_word = Instant::now();
        if self.awake {
            return self.end_voice();
        }
        match &self.voice {
            Some(voice) => {
                voice.sleep(false);
                self.awake = true;
                if self.loaded {
                    self.read_out(&[t("Dinliyorum.", "Listening.").into()]);
                } else {
                    self.voice_state = (t("Ses modeli yükleniyor", "Loading the voice model").into(), false);
                }
            }
            None => self.open_ears(ctx, false),
        }
        if self.awake {
            // The CLI should be up long before the first words arrive.
            self.prepare(true, ctx);
        }
    }

    /// The conversation is over: with "Hey Kovan" on the ear stays, otherwise the voice program closes.
    fn end_voice(&mut self) {
        if self.settings.wake {
            self.rest();
        } else {
            self.awake = false;
            self.hearing.clear();
            drop(self.voice.take());
        }
    }

    fn rest(&mut self) {
        self.awake = false;
        self.hearing.clear();
        self.level = 0.0;
        if let Some(voice) = &self.voice {
            voice.sleep(true);
        }
        if self.popped.is_some() {
            self.popped = Some(Instant::now());
        }
    }

    fn take_heard(&mut self, ctx: &egui::Context) {
        while let Ok(heard) = self.ears.1.try_recv() {
            if self.voice.is_none() {
                continue;
            }
            match heard {
                Heard::Ears { text, bad } => self.ears_now = (text, bad),
                Heard::Woke => {
                    self.awake = true;
                    self.greeted = true; // (it shows with a sound that it woke; do not talk over it)
                    self.last_word = Instant::now();
                    self.loaded = true; // (it confirmed its name by transcribing it: the model is up)
                    self.voice_state = Default::default();
                    if desktop::is_hidden() {
                        self.pop_up();
                    }
                    self.prepare(true, ctx);
                }
                Heard::Partly(text) => {
                    if !text.is_empty() {
                        self.last_word = Instant::now();
                    }
                    self.hearing = text;
                }
                Heard::Said(text) => {
                    self.hearing.clear();
                    self.last_word = Instant::now();
                    if self.awake {
                        self.obey(text, ctx);
                    }
                }
                Heard::Interrupted => {}
                Heard::Level(level) => self.level = level,
                Heard::Microphones(all) => self.microphones = all,
                Heard::Speakers(all) => self.speakers = all,
                Heard::Switched { to, from } => {
                    self.tell(kovan::tr!("“{from}” mikrofonundan ses gelmiyordu, sesin “{to}” mikrofonundan geliyor: ona geçtim. Ayarlar'dan değiştirebilirsin.", "Nothing came from the microphone “{from}”, but your voice comes from “{to}”: I switched to it. You can change it in Settings."), false);
                    self.settings.voice.microphone = to;
                    self.keep();
                    self.read_out(&[
                        t("Mikrofonunu buldum. Tekrar söyler misin?", "I found your microphone. Can you say that again?").into()
                    ]);
                }
                Heard::Busy(busy) => {
                    self.busy_ear = busy;
                    if busy {
                        // (Also later, as long as the job has done and said nothing yet.)
                        self.goes_on = self.said.as_ref().is_some_and(|(said, at)| {
                            at.elapsed() < Duration::from_secs(3) || matches!(self.items.last(), Some(Item::You(shown)) if shown == said)
                        });
                    }
                    self.last_word = Instant::now();
                }
                Heard::State { text, bad, fatal } => {
                    if text.is_empty() && self.awake {
                        if !std::mem::replace(&mut self.loaded, true) {
                            self.last_word = Instant::now(); // time spent loading is not silence
                        }
                        if !std::mem::replace(&mut self.greeted, true) {
                            self.last_word = Instant::now();
                            self.read_out(&[t("Seni dinliyorum.", "I am listening to you.").into()]);
                        }
                    }
                    if fatal {
                        self.tell(kovan::tr!("Ses: {text}", "Voice: {text}"), true);
                    }
                    self.voice_state = (text, bad);
                }
                Heard::Closed => {
                    self.voice = None;
                    self.awake = false;
                    self.hearing.clear();
                }
            }
        }
    }

    /// Carries out a sentence that was said.
    fn obey(&mut self, text: String, ctx: &egui::Context) {
        if let Some(watching) = &mut self.watching {
            // What is said while showing is the recipe's description.
            if ["bitirdim", "bitti", "tamam", "tamam bitti", "done", "finished", "im done"].contains(&voice::plain(&text).as_str()) {
                self.stop_watching(true);
            } else {
                watching.seen.push(Seen::Said { text });
            }
            return;
        }
        let answer = voice::yes_or_no(&text);
        if let (Some(ask), Some(yes)) = (&self.asking, answer) {
            if yes && ask.by_hand {
                self.read_out(&[t(
                    "Bu adımı sesle onaylayamam, ekrandaki düğmeye basman gerekiyor.",
                    "I cannot take this approval by voice, you need to press the button on the screen.",
                )
                .into()]);
                return;
            }
            let _ = self.asking.take().unwrap().reply.send(if yes { Answer::Once } else { Answer::No });
            return;
        }
        if self.plan.is_some() && answer == Some(false) {
            self.answer_plan(false);
            return;
        }
        if self.form.is_some() && answer == Some(false) {
            self.answer_form(false);
            return;
        }
        match voice::order(&text) {
            Order::End => self.end_voice(),
            Order::Stop(rest) => {
                (self.leaving, self.said) = (None, None);
                if let Some(voice) = &self.voice {
                    voice.hush();
                }
                self.queued = None;
                match &self.running {
                    Some(stop) => {
                        stop.set();
                        self.queued = Some(rest).filter(|r| !r.is_empty());
                    }
                    None if !rest.is_empty() => {
                        self.input = rest;
                        self.begin(ctx);
                    }
                    None if self.door.is_some() => self.pause.set(),
                    None => {}
                }
            }
            Order::Task(_) if self.asking.is_some() => self.read_out(&[t(
                "Önce bu adım için kararını söyle: izin var mı, yok mu?",
                "First tell me about this step: is it allowed or not?",
            )
            .into()]),
            Order::Task(text) if self.question.is_some() => {
                let question = self.question.take().unwrap();
                self.items.push(Item::Note {
                    text: kovan::tr!("Sorusu: {}\nCevabın: {text}", "It asked: {}\nYour answer: {text}", question.text),
                    bad: false,
                });
                let _ = question.reply.send(text);
            }
            Order::Task(text) if self.goes_on && self.running.is_some() && self.said.is_some() => self.join(&text),
            Order::Task(text) if self.running.is_some() => {
                self.queued = Some(match self.queued.take() {
                    Some(before) => format!("{before} {text}"),
                    None => text,
                });
                self.read_out(&[t("Tamam, bunu bitirince ona geçerim.", "Okay, I will do that when this is done.").into()]);
            }
            Order::Task(text) => {
                self.input = self.whole(text);
                self.begin(ctx);
            }
        }
    }

    /// What was said, with its first half before it if the model found that to break off.
    fn whole(&mut self, text: String) -> String {
        let text = match self.said.take() {
            // (After `join` the first half is already in it.)
            Some((said, _)) if self.held && !text.starts_with(&said) => format!("{said} {text}"),
            _ => text,
        };
        self.said = Some((text.clone(), Instant::now()));
        text
    }

    /// The rest of what was being said: the job begun with the first half starts again with the whole.
    fn join(&mut self, rest: &str) {
        let (Some(stop), Some((said, at))) = (&self.running, &mut self.said) else { return };
        *said = format!("{said} {rest}");
        *at = Instant::now();
        self.queued = Some(said.clone());
        stop.set();
        if let Some(voice) = &self.voice {
            voice.hush();
        }
    }

    fn take_calls(&mut self, ctx: &egui::Context) {
        while let Ok(call) = self.calls.try_recv() {
            match call {
                Call::Show => {
                    self.popped = None;
                    self.undock();
                }
                Call::Talk => {
                    if desktop::is_hidden() && !self.awake {
                        self.pop_up();
                    }
                    self.toggle_voice(ctx);
                }
                Call::Quit => self.quit(ctx),
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frames = self.frames.saturating_add(1);
        DRAWN.store(true, Ordering::SeqCst);
        desktop::beat();
        if self.frames == 2 {
            desktop::hide_self_from_capture();
            if self.from_tray {
                desktop::hide_self();
            }
        }
        if self.frames < 4 {
            ctx.request_repaint();
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting && self.settings.stay {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.popped = None;
            self.undock();
            desktop::hide_self();
            if !self.settings.told_stay {
                self.settings.told_stay = true;
                self.keep();
                self.tray.say(
                    "Kovan",
                    t(
                        "Saatin yanında açık kalıyorum. Kapatmak için simgeye sağ tıkla, Çık de.",
                        "I stay open next to the clock. To close me, right-click the icon and choose Quit.",
                    ),
                );
            }
        }
        self.take_calls(ctx);
        self.take_news(ctx);
        self.take_events(ctx);
        self.take_heard(ctx);
        self.take_fetched(ctx);
        self.take_happenings();
        self.tick(ctx);
        self.glow();
        // Files dropped on it are added to the text.
        let dropped: Vec<String> =
            ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.as_ref()).map(|p| format!("\"{}\"", p.display())).collect());
        if !dropped.is_empty() {
            self.input = format!("{}\n{}", self.input.trim_end(), dropped.join("\n")).trim_start().to_string();
        }
        // A CLI unused for ten minutes should not hold memory for nothing.
        if self.running.is_none() {
            if let Ok(mut warm) = self.warm.try_lock() {
                if warm.as_ref().is_some_and(|live| live.used.elapsed() > Duration::from_secs(600)) {
                    let old = warm.take();
                    self.preparing = false;
                    std::thread::spawn(move || drop(old));
                }
            }
        }
        if !self.input.trim().is_empty() {
            self.prepare(self.awake, ctx);
        }
        self.show(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.undock(); // (gives the edge of the screen back)
        desktop::glow(Glow::Off);
        self.tray.remove();
        if let Some(stop) = &self.running {
            stop.set(); // (the CLIs close together with Kovan anyway)
        }
        if self.door.take().is_some() {
            let _ = std::fs::remove_file(store::door_file());
        }
        if self.voice.take().is_some() | self.sample.take().is_some() {
            std::thread::sleep(Duration::from_millis(300)); // let the voice program hear "end"
        }
    }
}
