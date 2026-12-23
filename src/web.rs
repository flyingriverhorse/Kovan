//! Web pages are used through the page's structure, not its picture (Chrome DevTools Protocol).
//! It is a separate Chrome/Edge window opened with Kovan's own profile: Chrome does not allow the user's
//! main profile to be driven this way. Signing in is done there once and stays.

use crate::proc::Stop;
use crate::secrets::{self, Need};
use crate::store;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

const SCRIPT: &str = include_str!("web.js");
/// The most characters sent to the model in one reading.
const MOST: usize = 14_000;

static WEB: Mutex<Option<Web>> = Mutex::new(None);

struct Web {
    line: WebSocket<TcpStream>,
    next: u64,
    /// The tab being worked on.
    tab: String,
    page: String,
    /// Frames from other sites inside the page: their sessions.
    frames: Vec<String>,
    /// Session -> the world where Kovan's script runs.
    worlds: HashMap<String, i64>,
    /// The elements read: which session, which number, and the name.
    seen: Vec<(String, usize, String)>,
    /// Dialogs the page opened and that were closed.
    said: Vec<String>,
    /// Should a confirmation that appears on this click be accepted.
    accept: bool,
}

/// What is learned from the page about the element to be touched, before the permission decision.
#[derive(Default, Debug)]
pub struct About {
    pub name: String,
    /// The button Enter will press; "(message)" if it is a message box.
    pub sends: String,
}

/// Work in the browser the user uses every day (`Settings::own_browser`).
pub static USERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How a web address is opened in a new window of the user's browser: the program and what it is given.
pub fn in_own_window(target: &str) -> Option<(String, String)> {
    if !USERS.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    Some((browser()?.display().to_string(), new_window(target)?))
}

/// `None` if it is not a web address. A quote mark must not end the address and begin an option.
fn new_window(target: &str) -> Option<String> {
    let low = target.trim().to_lowercase();
    if !(low.starts_with("http://") || low.starts_with("https://")) {
        return None;
    }
    let clean: String = target.trim().chars().filter(|c| !c.is_control()).collect();
    Some(format!("--new-window \"{}\"", clean.replace('"', "%22").replace(' ', "%20").replace('\\', "%5C")))
}

/// The installed browser: the one in the settings, else Chrome, Edge, Brave.
pub fn browser() -> Option<PathBuf> {
    let chosen = store::load().browser;
    if !chosen.trim().is_empty() {
        return Some(PathBuf::from(chosen.trim())).filter(|p| p.is_file());
    }
    if !cfg!(windows) {
        return crate::proc::find_program("google-chrome");
    }
    let roots: Vec<PathBuf> =
        ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
    [
        "Google\\Chrome\\Application\\chrome.exe",
        "Microsoft\\Edge\\Application\\msedge.exe",
        "BraveSoftware\\Brave-Browser\\Application\\brave.exe",
    ]
    .iter()
    .flat_map(|end| roots.iter().map(move |root| root.join(end)))
    .find(|p| p.is_file())
}

fn profile() -> PathBuf {
    store::log_folder().with_file_name("browser")
}

fn knock(profile: &std::path::Path) -> Option<WebSocket<TcpStream>> {
    let told = std::fs::read_to_string(profile.join("DevToolsActivePort")).ok()?;
    let mut lines = told.lines();
    let port: u16 = lines.next()?.trim().parse().ok()?;
    let path = lines.next()?.trim();
    let door = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(2)).ok()?;
    door.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let config = tungstenite::protocol::WebSocketConfig::default().max_message_size(Some(64 << 20)).max_frame_size(Some(64 << 20));
    let (line, _) = tungstenite::client::client_with_config(format!("ws://127.0.0.1:{port}{path}"), door, Some(config)).ok()?;
    line.get_ref().set_read_timeout(Some(Duration::from_millis(50))).ok()?;
    Some(line)
}

fn open_browser(stop: &Stop) -> Result<WebSocket<TcpStream>, String> {
    if let Some(line) = knock(&profile()) {
        return Ok(line);
    }
    let program = browser().ok_or("no Chrome, Edge or Brave was found: give the browser's path in Kovan's settings")?;
    let folder = profile();
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(folder.join("DevToolsActivePort"));
    let mut run = Command::new(program);
    run.arg(format!("--user-data-dir={}", folder.display()))
        .args([
            "--remote-debugging-port=0",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-features=Translate",
            "--hide-crash-restore-bubble",
            "--disable-backgrounding-occluded-windows",
            "--disable-renderer-backgrounding",
            "about:blank",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if !cfg!(windows) {
        run.arg("--no-sandbox"); // (for the closed environment where the tests run)
    }
    // The browser stays open when Kovan closes: the pages belong to the user.
    run.spawn().map_err(|e| format!("the browser could not be started: {e}"))?;
    let until = Instant::now() + Duration::from_secs(25);
    while Instant::now() < until {
        if !stop.sleep(Duration::from_millis(150)) {
            return Err("stopped".into());
        }
        if let Some(line) = knock(&folder) {
            return Ok(line);
        }
    }
    Err("the browser did not open in time".into())
}

/// Works with the connected browser; if the connection broke it is made again once.
fn with<T>(stop: &Stop, open: bool, work: impl Fn(&mut Web) -> Result<T, String>) -> Result<T, String> {
    // When working behind, if the browser comes to the front the user's window comes back.
    let before = crate::desktop::behind().then(crate::desktop::remember_foreground);
    let done = with_web(stop, open, work);
    if let Some(before) = before.filter(|b| *b != crate::desktop::remember_foreground()) {
        crate::desktop::back_to(before);
    }
    done
}

fn with_web<T>(stop: &Stop, open: bool, work: impl Fn(&mut Web) -> Result<T, String>) -> Result<T, String> {
    let mut slot = WEB.lock().unwrap_or_else(|broken| broken.into_inner());
    if let Some(web) = slot.as_mut() {
        if web.call("", "Browser.getVersion", json!({})).is_err() {
            *slot = None;
        }
    }
    if slot.is_none() {
        if !open {
            return Err("no web page is open in Kovan's browser: open one with web_open".into());
        }
        *slot = Some(Web::new(open_browser(stop)?)?);
    }
    let web = slot.as_mut().unwrap();
    web.accept = false;
    web.ready()?;
    work(web)
}

impl Web {
    fn new(line: WebSocket<TcpStream>) -> Result<Web, String> {
        let mut web = Web {
            line,
            next: 0,
            tab: String::new(),
            page: String::new(),
            frames: vec![],
            worlds: HashMap::new(),
            seen: vec![],
            said: vec![],
            accept: false,
        };
        web.call("", "Target.setDiscoverTargets", json!({"discover": true}))?;
        Ok(web)
    }

    fn call(&mut self, session: &str, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        let mut message = json!({"id": id, "method": method, "params": params});
        if !session.is_empty() {
            message["sessionId"] = json!(session);
        }
        self.line.send(Message::text(message.to_string())).map_err(|e| format!("the browser is gone: {e}"))?;
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until {
            let Some(event) = self.hear()? else { continue };
            if event["id"] == id {
                return match event["error"]["message"].as_str() {
                    Some(why) => Err(why.into()),
                    None => Ok(event["result"].clone()),
                };
            }
            self.notice(&event);
        }
        Err("the page did not answer in 20 seconds".into())
    }

    fn hear(&mut self) -> Result<Option<Value>, String> {
        match self.line.read() {
            Ok(Message::Text(text)) => Ok(serde_json::from_str(&text).ok()),
            Ok(Message::Close(_)) => Err("the browser was closed".into()),
            Ok(_) => Ok(None),
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Ok(None),
            Err(e) => Err(format!("the browser is gone: {e}")),
        }
    }

    fn notice(&mut self, event: &Value) {
        let about = &event["params"];
        let session = event["sessionId"].as_str().unwrap_or("").to_string();
        match event["method"].as_str().unwrap_or("") {
            "Page.javascriptDialogOpening" => {
                // The page stands still while a dialog is open. An information box is passed, a question is closed with "cancel".
                let (kind, text) = (about["type"].as_str().unwrap_or(""), about["message"].as_str().unwrap_or(""));
                let accept = self.accept || kind == "alert" || kind == "beforeunload";
                self.said.push(format!(
                    "the page showed a box ({kind}): \"{}\"; Kovan {}",
                    crate::session::clip(text, 300),
                    if accept { "accepted it" } else { "answered Cancel. Where the user wants it accepted, click again with accept_box" }
                ));
                self.next += 1;
                let answer =
                    json!({"id": self.next, "sessionId": session, "method": "Page.handleJavaScriptDialog", "params": {"accept": accept}});
                let _ = self.line.send(Message::text(answer.to_string()));
            }
            "Target.attachedToTarget" if about["targetInfo"]["type"] == "iframe" => {
                self.frames.push(about["sessionId"].as_str().unwrap_or("").into());
            }
            "Target.detachedFromTarget" => {
                let gone = about["sessionId"].as_str().unwrap_or("");
                self.frames.retain(|f| f != gone);
                self.worlds.remove(gone);
                if self.page == gone {
                    self.page.clear();
                }
            }
            "Runtime.executionContextsCleared" => drop(self.worlds.remove(&session)),
            "Runtime.executionContextDestroyed" => {
                if self.worlds.get(&session).is_some_and(|w| about["executionContextId"] == *w) {
                    self.worlds.remove(&session);
                }
            }
            // Goes to the page a link opened in a new tab.
            "Target.targetCreated"
                if about["targetInfo"]["type"] == "page"
                    && !self.tab.is_empty()
                    && about["targetInfo"]["openerId"] == self.tab.as_str() =>
            {
                self.tab = about["targetInfo"]["targetId"].as_str().unwrap_or("").into();
                self.page.clear();
            }
            _ => {}
        }
    }

    fn tabs(&mut self) -> Result<Vec<(String, String, String)>, String> {
        let all = self.call("", "Target.getTargets", json!({}))?;
        Ok(all["targetInfos"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|t| t["type"] == "page" && !t["url"].as_str().unwrap_or("").starts_with("devtools://"))
            .map(|t| {
                (
                    t["targetId"].as_str().unwrap_or("").into(),
                    t["title"].as_str().unwrap_or("").into(),
                    t["url"].as_str().unwrap_or("").into(),
                )
            })
            .collect())
    }

    /// There is a tab to work on, and it is connected.
    fn ready(&mut self) -> Result<(), String> {
        let tabs = self.tabs()?;
        if !tabs.iter().any(|(id, ..)| *id == self.tab) {
            self.page.clear();
            self.tab = match tabs.first() {
                Some((id, ..)) => id.clone(),
                None => self.call("", "Target.createTarget", json!({"url": "about:blank"}))?["targetId"].as_str().unwrap_or("").into(),
            };
        }
        if self.page.is_empty() {
            self.attach()?;
        }
        Ok(())
    }

    fn attach(&mut self) -> Result<(), String> {
        self.frames.clear();
        self.worlds.clear();
        self.seen.clear();
        let made = self.call("", "Target.attachToTarget", json!({"targetId": self.tab, "flatten": true}))?;
        self.page = made["sessionId"].as_str().ok_or("the tab could not be reached")?.into();
        let page = self.page.clone();
        self.call(&page, "Page.enable", json!({}))?;
        self.call(&page, "Runtime.enable", json!({}))?;
        self.call(&page, "Target.setAutoAttach", json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}))?;
        Ok(())
    }

    fn front(&mut self) {
        if crate::desktop::behind() {
            // Without the window coming to the front, let the page think it has the focus.
            let page = self.page.clone();
            let _ = self.call(&page, "Emulation.setFocusEmulationEnabled", json!({"enabled": true}));
            return;
        }
        self.raise();
    }

    /// Brings it to the front where the user can see it.
    fn raise(&mut self) {
        let _ = self.call("", "Target.activateTarget", json!({"targetId": self.tab}));
    }

    /// An expression in Kovan's world; the script is put there first if missing.
    fn run(&mut self, session: &str, code: &str) -> Result<Value, String> {
        for _ in 0..3 {
            let world = match self.worlds.get(session) {
                Some(world) => *world,
                None => {
                    if session != self.page {
                        let _ = self.call(session, "Runtime.enable", json!({}));
                    }
                    let tree = self.call(session, "Page.getFrameTree", json!({}))?;
                    let made = self.call(
                        session,
                        "Page.createIsolatedWorld",
                        json!({"frameId": tree["frameTree"]["frame"]["id"], "worldName": "kovan"}),
                    )?;
                    let world = made["executionContextId"].as_i64().ok_or("the page is not ready")?;
                    if self.call(session, "Runtime.evaluate", json!({"expression": SCRIPT, "contextId": world})).is_err() {
                        continue;
                    }
                    self.worlds.insert(session.into(), world);
                    world
                }
            };
            match self.call(session, "Runtime.evaluate", json!({"expression": code, "contextId": world, "returnByValue": true})) {
                Ok(said) if said["exceptionDetails"].is_null() => {
                    return serde_json::from_str(said["result"]["value"].as_str().unwrap_or("null")).map_err(|e| e.to_string());
                }
                Ok(said) => {
                    return Err(format!(
                        "the page refused: {}",
                        said["exceptionDetails"]["exception"]["description"].as_str().unwrap_or("?").lines().next().unwrap_or("")
                    ))
                }
                Err(_) => drop(self.worlds.remove(session)), // the page changed meanwhile
            }
        }
        Err("the page keeps changing: wait a moment and read it again".into())
    }

    /// Waits until the page has loaded and settled, `most` at the longest.
    fn settle(&mut self, stop: &Stop, most: Duration) {
        let until = Instant::now() + most;
        let (mut last, mut same) = (String::new(), 0);
        while Instant::now() < until && same < 3 {
            if !stop.sleep(Duration::from_millis(130)) {
                return;
            }
            if self.page.is_empty() && self.ready().is_err() {
                return;
            }
            let page = self.page.clone();
            let now = self
                .call(&page, "Runtime.evaluate", json!({"expression": "document.readyState + location.href + document.getElementsByTagName('*').length", "returnByValue": true}))
                .ok()
                .and_then(|v| v["result"]["value"].as_str().map(String::from))
                .unwrap_or_default();
            same = if now == last && !now.starts_with("loading") { same + 1 } else { 0 };
            last = now;
        }
    }

    fn read(&mut self, from: usize) -> Result<String, String> {
        self.seen.clear();
        let page = self.page.clone();
        let main = self.run(&page, "__kovan.read(1)")?;
        let mut text = main["text"].as_str().unwrap_or("").to_string();
        let note = |seen: &mut Vec<(String, usize, String)>, session: &str, told: &Value| {
            for (n, name) in told["names"].as_array().into_iter().flatten().enumerate() {
                seen.push((session.into(), n, name.as_str().unwrap_or("").into()));
            }
        };
        note(&mut self.seen, &page, &main);
        for frame in self.frames.clone() {
            let first = self.seen.len() + 1;
            let Ok(told) = self.run(&frame, &format!("__kovan.read({first})")) else { continue };
            if a_check(told["url"].as_str().unwrap_or("")) {
                continue; // the inside of a robot check is not shown to the model: that is the user's place
            }
            let inside = told["text"].as_str().unwrap_or("");
            if !inside.trim().is_empty() {
                text += &format!("\n--- frame of {}\n{inside}", told["url"].as_str().unwrap_or("").split('/').nth(2).unwrap_or(""));
                note(&mut self.seen, &frame, &told);
            }
        }
        let account = if main["login"] == true {
            secrets::host_of(main["origin"].as_str().unwrap_or("")).ok().and_then(|h| secrets::login(&h))
        } else {
            None
        };
        if let Some(account) = account {
            text = format!("(an account of the user is saved for this site: \"{}\"; web_fill signs in with it)\n{text}", account.user);
        }
        if main["check"] == "asks" {
            text = format!("(THIS PAGE CHECKS THAT A PERSON IS THERE (CAPTCHA). It is for the user, not for you: do not click or solve it. Fill in the rest of the form first if there is one, then call web_human and wait.)\n{text}");
        }
        let all = text.chars().count();
        let shown: String = text.chars().skip(from).take(MOST).collect();
        let more = if from + MOST < all { format!("\n… more: web_read with from={}", from + MOST) } else { String::new() };
        let boxes: String = self.said.drain(..).map(|s| format!("({s})\n")).collect();
        Ok(format!(
            "{boxes}{}\n{}\n\n{}{more}",
            main["title"].as_str().unwrap_or(""),
            main["url"].as_str().unwrap_or(""),
            if shown.trim().is_empty() { "(nothing to read on this page yet)" } else { &shown }
        ))
    }

    fn element(&self, number: usize) -> Result<(String, usize, String), String> {
        number
            .checked_sub(1)
            .and_then(|n| self.seen.get(n))
            .cloned()
            .ok_or_else(|| format!("there is no element {number}: read the page first"))
    }

    fn enter(&mut self, session: &str) -> Result<(), String> {
        for kind in ["keyDown", "keyUp"] {
            self.call(session, "Input.dispatchKeyEvent", json!({"type": kind, "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": if kind == "keyDown" { "\r" } else { "" }}))?;
        }
        Ok(())
    }
}

fn gone(told: &Value) -> Result<(), String> {
    told["gone"].as_str().map_or(Ok(()), |why| Err(why.into()))
}

/// Is this the address of a frame that does a robot check.
fn a_check(url: &str) -> bool {
    let low = url.to_lowercase();
    low.contains("recaptcha/api2/")
        || low.contains("recaptcha/enterprise/")
        || ["hcaptcha.com", "challenges.cloudflare.com", "arkoselabs.com", "funcaptcha.com", "captcha-delivery.com", "geetest.com"]
            .iter()
            .any(|h| low.split('/').nth(2).is_some_and(|host| host == *h || host.ends_with(&format!(".{h}"))))
}

/// Web addresses only: not files or the browser's own settings pages.
pub fn address(url: &str) -> Result<String, String> {
    let url = url.trim();
    let low = url.to_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") {
        return Ok(url.into());
    }
    if low.contains("://")
        || low
            .split('/')
            .next()
            .is_some_and(|host| host.contains(':') && !host.rsplit(':').next().unwrap_or("").chars().all(|c| c.is_ascii_digit()))
        || !low.contains('.') && !low.starts_with("localhost")
    {
        return Err("web_open takes web addresses only (https://…)".into());
    }
    Ok(format!("https://{url}"))
}

// --- tools ---------------------------------------------------------------------------------------

pub fn open(url: &str, new_tab: bool, stop: &Stop) -> Result<String, String> {
    let url = address(url)?;
    with(stop, true, |web| {
        if new_tab {
            let made = web.call("", "Target.createTarget", json!({"url": "about:blank"}))?;
            web.tab = made["targetId"].as_str().unwrap_or("").into();
            web.attach()?;
        }
        web.front();
        let page = web.page.clone();
        let went = web.call(&page, "Page.navigate", json!({"url": url}))?;
        if let Some(why) = went["errorText"].as_str().filter(|w| !w.is_empty() && *w != "net::ERR_ABORTED") {
            return Err(format!("the page did not open: {why}"));
        }
        web.settle(stop, Duration::from_secs(12));
        web.read(0)
    })
}

pub fn read(from: usize, stop: &Stop) -> Result<String, String> {
    with(stop, false, |web| {
        web.settle(stop, Duration::from_millis(900));
        web.read(from)
    })
}

/// Before the permission decision. An error if the field is the user's own (password, card, one-time code).
pub fn about(number: usize, stop: &Stop) -> Result<About, String> {
    with(stop, false, |web| {
        let (session, n, name) = web.element(number)?;
        let told = web.run(&session, &format!("__kovan.about({n}, {})", json!(name)))?;
        gone(&told)?;
        if told["secret"] == true {
            return Err(
                "that field is for a password, card or one-time code: use web_fill, which has Kovan fill it in without showing it to you"
                    .into(),
            );
        }
        Ok(About { name, sends: told["sends"].as_str().unwrap_or("").into() })
    })
}

/// The page's robot check: `None` none, `Some(true)` waiting, `Some(false)` passed; and the page's site.
pub fn check(front: bool, stop: &Stop) -> Result<(Option<bool>, String), String> {
    with(stop, false, |web| {
        if front {
            web.raise();
        }
        let page = web.page.clone();
        let told = web.run(&page, "JSON.stringify({check: __kovan.check(), host: location.host})")?;
        let state = match told["check"].as_str() {
            Some("asks") => Some(true),
            Some("done") => Some(false),
            _ => None,
        };
        Ok((state, told["host"].as_str().unwrap_or("").into()))
    })
}

/// The text of a page through a separate browser without a window: for "when a page changes". It does not see
/// signed-in accounts; it gives up if a robot check appears.
pub fn peek(url: &str) -> Result<String, String> {
    let url = address(url)?;
    let program = browser().ok_or("no Chrome, Edge or Brave was found")?;
    let folder = store::log_folder().with_file_name("browser-peek");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(folder.join("DevToolsActivePort"));
    let mut run = Command::new(program);
    run.arg(format!("--user-data-dir={}", folder.display()))
        .args([
            "--headless=new",
            "--remote-debugging-port=0",
            "--no-first-run",
            "--no-default-browser-check",
            "--mute-audio",
            "about:blank",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if !cfg!(windows) {
        run.arg("--no-sandbox");
    }
    let mut process = crate::proc::spawn(&mut run, true).map_err(|e| e.to_string())?;
    let stop = Stop::default();
    let result = (|| {
        let until = Instant::now() + Duration::from_secs(25);
        let line = loop {
            stop.sleep(Duration::from_millis(200));
            if let Some(line) = knock(&folder) {
                break line;
            }
            if Instant::now() > until {
                return Err("the browser did not open in time".to_string());
            }
        };
        let mut web = Web::new(line)?;
        web.ready()?;
        let page = web.page.clone();
        let went = web.call(&page, "Page.navigate", json!({"url": url}))?;
        if let Some(why) = went["errorText"].as_str().filter(|w| !w.is_empty()) {
            return Err(why.to_string());
        }
        web.settle(&stop, Duration::from_secs(15));
        let page = web.page.clone();
        let told = web.run(&page, "__kovan.read(1)")?;
        let _ = web.call("", "Browser.close", json!({}));
        if told["check"] == "asks" {
            return Err("the page checks that a person is there".into());
        }
        Ok(told["text"].as_str().unwrap_or("").to_string())
    })();
    std::thread::sleep(Duration::from_millis(300));
    process.kill();
    result
}

/// The fields to be filled and the site they belong to.
pub struct Fields {
    /// The site the account belongs to: that of the field's own frame.
    pub host: String,
    /// The site of the page the user sees.
    pub page: String,
    pub needs: Vec<(usize, Need)>,
}

pub fn fields(numbers: &[usize], stop: &Stop) -> Result<Fields, String> {
    with(stop, false, |web| {
        let page = web.page.clone();
        let top = web.run(&page, "JSON.stringify({origin: location.origin})")?;
        let page = secrets::host_of(top["origin"].as_str().unwrap_or(""))?;
        let (mut hosts, mut told) = (vec![], vec![]);
        for number in numbers {
            let (session, n, name) = web.element(*number)?;
            let one = web.run(&session, &format!("__kovan.about({n}, {})", json!(name)))?;
            gone(&one)?;
            hosts.push(secrets::host_of(one["origin"].as_str().unwrap_or(""))?);
            told.push((*number, name, one));
        }
        let code = told.iter().any(|(.., one)| one["wants"] == "code");
        let mut needs = vec![];
        for (number, name, one) in told {
            // A code split into six boxes: most of the boxes have no name.
            let kind = if code && one["single"] == true { "code" } else { one["wants"].as_str().unwrap_or("") };
            needs.push((number, Need::from(kind).ok_or_else(|| format!("\"{name}\" is not a field that web_fill fills: use web_type"))?));
        }
        let host = hosts[0].clone();
        if hosts.iter().any(|h| *h != host) && needs.iter().any(|(_, need)| !need.of_card()) {
            return Err("those fields belong to different sites: fill them one at a time".into());
        }
        Ok(Fields { host, page, needs })
    })
}

/// Puts the value in the page; the value appears in no answer and no log.
pub fn put(number: usize, need: Need, value: &str, stop: &Stop) -> Result<(), String> {
    write(number, value, false, stop)?;
    with(stop, false, |web| {
        let (session, n, name) = web.element(number)?;
        let now = web.run(
            &session,
            &format!("__kovan.veil({n}, {})", matches!(need, Need::Password | Need::NewPassword | Need::Code | Need::Number | Need::Cvc)),
        )?;
        if now["filled"] == true {
            Ok(())
        } else {
            Err(format!("\"{name}\" did not take the value"))
        }
    })
}

pub fn name_of(number: usize) -> Option<String> {
    let slot = WEB.lock().unwrap_or_else(|broken| broken.into_inner());
    slot.as_ref()?.element(number).ok().map(|(_, _, name)| name)
}

/// `accept`: a confirmation the page asks for on the click is accepted too.
pub fn click(number: usize, accept: bool, stop: &Stop) -> Result<String, String> {
    with(stop, false, |web| {
        web.front();
        web.accept = accept;
        let (session, n, name) = web.element(number)?;
        let spot = web.run(&session, &format!("__kovan.spot({n}, {})", json!(name)))?;
        gone(&spot)?;
        if spot["free"] == true {
            let at = |kind: &str, buttons: i32| json!({"type": kind, "x": spot["x"], "y": spot["y"], "button": "left", "buttons": buttons, "clickCount": 1});
            web.call(&session, "Input.dispatchMouseEvent", at("mouseMoved", 0))?;
            web.call(&session, "Input.dispatchMouseEvent", at("mousePressed", 1))?;
            web.call(&session, "Input.dispatchMouseEvent", at("mouseReleased", 0))?;
        } else {
            web.run(&session, &format!("__kovan.press({n})"))?;
        }
        web.settle(stop, Duration::from_secs(6));
        web.accept = false;
        web.read(0).map(|page| format!("clicked \"{name}\". The page now:\n{page}"))
    })
}

pub fn write(number: usize, text: &str, enter: bool, stop: &Stop) -> Result<String, String> {
    with(stop, false, |web| {
        web.front();
        let (session, n, name) = web.element(number)?;
        let told = web.run(&session, &format!("__kovan.fill({n}, {}, {})", json!(name), json!(text)))?;
        gone(&told)?;
        if told["done"] != true {
            // As if it came from the keyboard: the page's own scripts see it too.
            let _ = web.call(
                &session,
                "Input.dispatchKeyEvent",
                json!({"type": "keyDown", "key": "Backspace", "code": "Backspace", "windowsVirtualKeyCode": 8}),
            );
            let _ = web.call(
                &session,
                "Input.dispatchKeyEvent",
                json!({"type": "keyUp", "key": "Backspace", "code": "Backspace", "windowsVirtualKeyCode": 8}),
            );
            web.call(&session, "Input.insertText", json!({"text": text}))?;
        }
        if enter {
            web.enter(&session)?;
            web.settle(stop, Duration::from_secs(8));
            return web.read(0).map(|page| format!("written and Enter pressed. The page now:\n{page}"));
        }
        let now = web.run(&session, &format!("__kovan.now({n})"))?;
        Ok(format!("\"{name}\" now holds {} characters", now["value"]))
    })
}

pub fn upload(number: usize, path: &str, stop: &Stop) -> Result<String, String> {
    if !std::path::Path::new(path).is_file() {
        return Err(format!("there is no file {path}"));
    }
    with(stop, false, |web| {
        let (session, n, _) = web.element(number)?;
        let world = *web.worlds.get(&session).ok_or("read the page first")?;
        let found = web.call(&session, "Runtime.evaluate", json!({"expression": format!("__kovan.all[{n}].el"), "contextId": world}))?;
        web.call(&session, "DOM.setFileInputFiles", json!({"files": [path], "objectId": found["result"]["objectId"]}))?;
        web.settle(stop, Duration::from_secs(2));
        web.read(0)
    })
}

pub fn scroll(pages: f64, stop: &Stop) -> Result<String, String> {
    with(stop, false, |web| {
        let page = web.page.clone();
        web.call(
            &page,
            "Runtime.evaluate",
            json!({"expression": format!("window.scrollBy(0, innerHeight * {})", pages.clamp(-50.0, 50.0))}),
        )?;
        web.settle(stop, Duration::from_secs(3));
        web.read(0)
    })
}

/// `back`, `forward`, `reload`; or tabs: `tabs`, `switch`, `close`.
pub fn go(action: &str, tab: Option<usize>, stop: &Stop) -> Result<String, String> {
    with(stop, false, |web| {
        let page = web.page.clone();
        match action {
            "tabs" | "switch" | "close" => {
                let mut tabs = web.tabs()?;
                if let ("switch" | "close", Some(n)) = (action, tab) {
                    let (id, ..) = n.checked_sub(1).and_then(|n| tabs.get(n)).cloned().ok_or("there is no such tab")?;
                    if action == "close" {
                        web.call("", "Target.closeTarget", json!({"targetId": id}))?;
                        std::thread::sleep(Duration::from_millis(200));
                        tabs = web.tabs()?;
                    } else {
                        web.tab = id;
                        web.attach()?;
                        web.front();
                        return web.read(0);
                    }
                }
                let now = web.tab.clone();
                Ok(tabs
                    .iter()
                    .enumerate()
                    .map(|(n, (id, title, url))| format!("{}{} \"{title}\" {url}", n + 1, if *id == now { " (this one)" } else { "" }))
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            "back" | "forward" => {
                let history = web.call(&page, "Page.getNavigationHistory", json!({}))?;
                let at = history["currentIndex"].as_i64().unwrap_or(0) + if action == "back" { -1 } else { 1 };
                let entry = usize::try_from(at).ok().and_then(|at| history["entries"].get(at)).ok_or("there is no page that way")?;
                web.call(&page, "Page.navigateToHistoryEntry", json!({"entryId": entry["id"]}))?;
                web.settle(stop, Duration::from_secs(8));
                web.read(0)
            }
            "reload" => {
                web.call(&page, "Page.reload", json!({}))?;
                web.settle(stop, Duration::from_secs(8));
                web.read(0)
            }
            other => Err(format!("there is no action {other}")),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_robot_check_is_known_by_its_address() {
        for url in [
            "https://www.google.com/recaptcha/api2/bframe?k=1",
            "https://newassets.hcaptcha.com/x",
            "https://challenges.cloudflare.com/turnstile",
        ] {
            assert!(super::a_check(url), "{url}");
        }
        for url in ["https://site.com/blog/hcaptcha.com", "https://nothcaptcha.com/", "about:blank"] {
            assert!(!super::a_check(url), "{url}");
        }
    }

    #[test]
    fn an_address_stays_one_argument() {
        assert_eq!(new_window("https://a.b/?q=x y").unwrap(), "--new-window \"https://a.b/?q=x%20y\"");
        assert_eq!(new_window("https://a.b/\" --load-extension=\"c").unwrap(), "--new-window \"https://a.b/%22%20--load-extension=%22c\"");
        assert!(new_window("notepad").is_none() && new_window("file:///c:/x").is_none());
    }

    #[test]
    fn only_web_addresses_open() {
        for url in ["https://a.b/c?d=e:f", "example.com", "example.com/a:b", "localhost:3000/x", "www.site.com.tr/yol"] {
            assert!(address(url).is_ok(), "{url}");
        }
        for url in ["file:///C:/x", "chrome://settings", "javascript:alert(1)", "data:text/html,x", "about:blank", "C:\\a.html", "what now"]
        {
            assert!(address(url).is_err(), "{url}");
        }
    }
}
