//! The thread that runs the tool calls of a job in turn: decision, approval, execution, log.

mod form;
mod lookout;
mod plan;
pub use form::{FormAsk, Row};
pub use plan::PlanAsk;

use crate::desktop::{self, Desktop, Shot, Thumb};
use crate::policy::{self, Mode, Target, Verdict};
use crate::proc::Stop;
use crate::second::{Look, Second};
use crate::secrets::{self, Card, Given, Login, Need};
use crate::{store, tools};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Answer {
    Once,
    Always,
    No,
}

pub enum Event {
    Engine {
        name: String,
    },
    Model(String),
    Text(String),
    /// The model is writing its next call; this many characters so far.
    Writing {
        tool: String,
        length: usize,
    },
    Tool {
        id: usize,
        tool: String,
        line: String,
        detail: String,
        risk: &'static str,
    },
    /// What the running step says now: the last line a long command or a log has written.
    Progress(String),
    ToolDone {
        id: usize,
        ok: bool,
        result: String,
        picture: Option<Thumb>,
        step: Option<Step>,
    },
    /// `by_hand`: approved only with the button, not by voice.
    Ask {
        line: String,
        detail: String,
        why: String,
        may_always: bool,
        by_hand: bool,
        /// What the second model says of this step, if there is one; it may come after the card.
        second: Option<Arc<Mutex<Look>>>,
        reply: Sender<Answer>,
    },
    /// The second model is looking at a step that is not asked (its name), or has ended (`None`).
    Looking(Option<String>),
    /// The second model agreed with a step that was therefore not asked.
    Agreed {
        name: String,
        why: String,
    },
    /// The opinion on the open card has come.
    Looked,
    Question {
        text: String,
        reply: Sender<String>,
    },
    Secret(SecretAsk),
    /// What will be written in a form and where each value comes from.
    Form(FormAsk),
    /// What will be done to many files.
    Plan(PlanAsk),
    /// It was done, and can be undone.
    Batch {
        id: String,
        count: usize,
        deleted: usize,
    },
    /// A robot check on the page is waiting for the user. Answer: go on / give up.
    Human {
        host: String,
        reply: Sender<bool>,
    },
    /// It was seen to be passed by itself.
    HumanDone,
    /// A Windows notification.
    Notify(String),
    /// Kovan moved to the right edge of the screen, beside the program it uses.
    Aside,
    /// The recipes' file changed.
    Recipes,
    Notice(String),
    Finished {
        error: Option<String>,
    },
}

/// Secrets a page asks for: answered only in Kovan's window, never returned to the model.
pub struct SecretAsk {
    /// The name of the agent asking, if it is another one.
    pub who: Option<String>,
    pub host: String,
    pub page: String,
    pub needs: Vec<Need>,
    pub login: Option<Login>,
    pub reply: Sender<Option<Given>>,
}

/// A step for the recipe: its description, and the call itself if the user approved it by hand.
#[derive(Clone, Debug)]
pub struct Step {
    pub line: String,
    pub approved: Option<String>,
}

/// The full identity of a call: only the very same call is allowed in advance in a recipe.
pub fn call_key(name: &str, args: &Value) -> String {
    json!([name, args]).to_string()
}

pub type Sink = Arc<dyn Fn(Event) + Send + Sync>;

pub struct Reply {
    pub ok: bool,
    pub text: String,
    pub picture: Option<Shot>,
}

impl Reply {
    fn error(text: impl Into<String>) -> Reply {
        Reply { ok: false, text: text.into(), picture: None }
    }
}

/// Permissions that last for the whole chat.
#[derive(Clone, Default)]
pub struct Rules {
    pub mode: Arc<Mutex<Mode>>,
    pub always: Arc<Mutex<HashSet<String>>>,
    /// In a running recipe, calls the user approved before and does not want to be asked about again.
    pub trusted: Arc<Mutex<HashSet<String>>>,
    /// Another agent: saved accounts are never filled for it without asking.
    pub guest: bool,
    /// The model that looks at risky steps too.
    pub second: Arc<Mutex<Option<Arc<Second>>>>,
    /// The second model itself: every tool is refused.
    pub silent: bool,
}

struct Call {
    name: String,
    args: Value,
    reply: Sender<Reply>,
}

pub struct Session {
    calls: Mutex<Sender<Call>>,
    pub stop: Stop,
    pub sink: Sink,
    pub in_flight: AtomicUsize,
    /// What was done in this job, one line each: told to the next engine if the engine changes.
    pub done: Mutex<Vec<String>>,
    trace: Arc<Mutex<(Vec<String>, Vec<String>)>>,
    silent: bool,
}

impl Session {
    pub fn start(rules: Rules, stop: Stop, sink: Sink) -> Arc<Session> {
        let (calls, waiting) = channel::<Call>();
        let session = Arc::new(Session {
            calls: Mutex::new(calls),
            stop: stop.clone(),
            sink: sink.clone(),
            in_flight: AtomicUsize::new(0),
            done: Mutex::new(vec![]),
            trace: Arc::default(),
            silent: rules.silent,
        });
        if session.silent {
            return session;
        }
        let trace = session.trace.clone();
        let weak = Arc::downgrade(&session);
        std::thread::spawn(move || {
            let mut hands = Hands { desktop: Desktop::new(), rules, stop, sink, count: 0, trace, so_far: vec![], approved: false };
            work(&mut hands, waiting, weak);
        });
        session
    }

    /// A new job begins: only its steps should go into the recipe.
    pub fn new_task(&self) {
        *self.trace.lock().unwrap() = Default::default();
    }

    pub fn call(&self, name: &str, args: Value) -> Reply {
        if self.silent {
            return Reply::error("you have no tools here: answer from what you were given");
        }
        self.in_flight.fetch_add(1, Ordering::SeqCst);
        let (reply, answer) = channel();
        let sent = self.calls.lock().unwrap().send(Call { name: name.into(), args, reply });
        let result = match sent {
            Ok(()) => answer.recv().unwrap_or_else(|_| Reply::error("the tool failed inside Kovan")),
            Err(_) => Reply::error("the session has ended"),
        };
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        result
    }
}

fn work(hands: &mut Hands, waiting: Receiver<Call>, session: std::sync::Weak<Session>) {
    while let Ok(call) = waiting.recv() {
        // An error in one tool must not bring down the whole job.
        let reply = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hands.handle(&call.name, &call.args)))
            .unwrap_or_else(|_| Reply::error("that tool failed inside Kovan"));
        if let Some(session) = session.upgrade() {
            let mark = if reply.ok { "done" } else { "failed" };
            let line = tools::describe(&call.name, &call.args);
            session.done.lock().unwrap().push(format!("{mark}: {}", clip(&line, 300)));
        }
        let _ = call.reply.send(reply);
    }
}

/// One hand at a time: two agents must not reach for the mouse together.
static DESK: Mutex<()> = Mutex::new(());

struct Hands {
    desktop: Desktop,
    rules: Rules,
    stop: Stop,
    sink: Sink,
    count: usize,
    /// What was done and approved in this job: `save_recipe` puts these in the recipe.
    trace: Arc<Mutex<(Vec<String>, Vec<String>)>>,
    /// Every step of the chat in one line, for the second model.
    so_far: Vec<String>,
    approved: bool,
}

pub fn clip(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}… ({} more characters)", &text[..at], text[at..].chars().count()),
        None => text.into(),
    }
}

fn number(args: &Value, key: &str) -> Option<f64> {
    args.get(key).and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()))
}

fn need(args: &Value, key: &str) -> Result<f64, String> {
    number(args, key).ok_or_else(|| format!("{key} is missing or is not a number"))
}

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).ok_or_else(|| format!("{key} is missing or is not text"))
}

impl Hands {
    fn handle(&mut self, name: &str, args: &Value) -> Reply {
        let _turn = DESK.lock().unwrap_or_else(|broken| broken.into_inner());
        if self.stop.is_set() {
            return Reply::error("the user stopped this work: end now");
        }
        if !tools::names().iter().any(|n| n == name) {
            return Reply::error(format!("there is no tool {name}"));
        }
        self.count += 1;
        let id = self.count;
        let mut line = tools::describe(name, args);
        if matches!(name, "web_click" | "web_type") {
            let known = crate::web::name_of(number(args, "element").unwrap_or(0.0) as usize).filter(|n| !n.trim().is_empty());
            if let Some(known) = known {
                line = if name == "web_type" {
                    crate::tr!(
                        "Sayfada “{known}” alanına yaz: {}",
                        "Write in “{known}” on the page: {}",
                        args["text"].as_str().unwrap_or("")
                    )
                } else {
                    crate::tr!("Sayfada tıkla: “{known}”", "Click on the page: “{known}”")
                };
            }
        }
        if name == "click_element" || name == "set_text" {
            let number = number(args, "element").unwrap_or(0.0) as usize;
            let known = self.desktop.element_name(number).filter(|n| !n.trim().is_empty());
            if let Some(known) = known {
                line = if name == "set_text" {
                    crate::tr!("“{known}” alanına yaz: {}", "Write in the field “{known}”: {}", args["text"].as_str().unwrap_or(""))
                } else {
                    crate::tr!("Tıkla: “{known}”", "Click: “{known}”")
                };
            }
        }
        let detail = serde_json::to_string_pretty(args).unwrap_or_default();
        (self.sink)(Event::Tool { id, tool: name.into(), line: line.clone(), detail: detail.clone(), risk: policy::risk_of(name) });
        self.approved = false;
        let result = self.permitted(name, args, &line, &detail).and_then(|()| self.run(name, args));
        let (ok, text, picture) = match result {
            Ok((text, picture)) => (true, clip(&text, 30_000), picture),
            Err(text) => (false, clip(&text, 30_000), None),
        };
        self.so_far.push(format!("{}: {}", if ok { "done" } else { "failed" }, clip(&line, 200)));
        store::log("tool", json!({"tool": name, "args": args, "ok": ok, "error": if ok { Value::Null } else { json!(clip(&text, 500)) }}));
        // Looking does not go into the recipe; what was done and worked does.
        let step = (ok && policy::risk_of(name) != "looks" && !matches!(name, "save_recipe" | "move_mouse"))
            .then(|| Step { line: clip(&line, 1500), approved: self.approved.then(|| call_key(name, args)) });
        if let Some(step) = &step {
            let mut trace = self.trace.lock().unwrap();
            trace.0.push(step.line.clone());
            trace.1.extend(step.approved.clone());
        }
        (self.sink)(Event::ToolDone { id, ok, result: text.clone(), picture: picture.as_ref().map(|p| p.thumb.clone()), step });
        Reply { ok, text, picture }
    }

    fn point(&self, args: &Value, x: &str, y: &str) -> Result<(i32, i32), String> {
        self.desktop
            .frame
            .ok_or("take a screenshot first: coordinates are pixels of the last one")?
            .to_screen(need(args, x)?, need(args, y)?)
    }

    /// The windows and buttons a call would touch, for the permission decision.
    fn targets(&self, name: &str, args: &Value) -> Result<Vec<Target>, String> {
        let mut targets = vec![match name {
            "click" | "drag" => self.desktop.target_at(Some(self.point(args, "x", "y")?)),
            "click_element" => self.desktop.target_of_element(need(args, "element")? as usize),
            "web_click" | "web_type" => {
                let about = crate::web::about(need(args, "element")? as usize, &self.stop)?;
                // When typing, what matters is not the field's name but the button Enter will press.
                let element = if name == "web_click" {
                    about.name
                } else if args["enter"] == true {
                    about.sends
                } else {
                    String::new()
                };
                Target { element, ..Default::default() }
            }
            // A field's name is not a button ("Person to send to"): only its window is looked at.
            "set_text" => Target { element: String::new(), ..self.desktop.target_of_element(need(args, "element")? as usize) },
            "type_text" | "press_keys" => {
                let mut target = self.desktop.target_at(None);
                let (keys, typed) = (args["keys"].as_str().unwrap_or("").to_lowercase(), [&args["text"], &args["then_type"]]);
                let has = |c: char| typed.iter().any(|t| t.as_str().is_some_and(|t| t.contains(c)));
                let enter = has('\n') || keys.contains("enter") || keys.contains("return");
                // Enter and space press a focused button; in a chat box of a page only Enter sends.
                let presses =
                    enter || (target.element != "(message)" && (has(' ') || keys.contains("space") && !keys.contains("backspace")));
                if !presses {
                    target.element.clear();
                }
                target
            }
            _ => Target::default(),
        }];
        if name == "drag" {
            targets.push(self.desktop.target_at(Some(self.point(args, "to_x", "to_y")?)));
        }
        Ok(targets)
    }

    fn permitted(&mut self, name: &str, args: &Value, line: &str, detail: &str) -> Result<(), String> {
        let targets = self.targets(name, args)?;
        let mode = *self.rules.mode.lock().unwrap();
        let second = self.rules.second.lock().unwrap().clone();
        for target in &targets {
            let mut verdict = policy::judge(mode, name, args, target);
            // On "Full auto" the second model stands in for the question; the user is asked if it objects.
            let mut instead = false;
            if let (Mode::FullAuto, Verdict::Allow, Some(_)) = (mode, &verdict, &second) {
                verdict = policy::judge(Mode::Balanced, name, args, target);
                instead = true;
            }
            let Verdict::Ask { why, always } = verdict else { continue };
            // No "always allow" for commands: each command is a different thing (Full auto exists for those who want it).
            let may_always = !always && !matches!(name, "run_powershell" | "end_process");
            if may_always && self.rules.always.lock().unwrap().contains(name) {
                continue;
            }
            if !always && self.rules.trusted.lock().unwrap().contains(&call_key(name, args)) {
                self.approved = true; // (if a new recipe comes out of this job, carry the approval over)
                continue;
            }
            let look = second.as_ref().map(|second| {
                let step = json!({"tool": name, "arguments": args, "in_words": line, "program": target.process, "button": target.element, "why_it_is_risky": why});
                let sink = self.sink.clone();
                second.look(step, self.so_far.clone(), &self.stop, move || sink(Event::Looked))
            });
            let mut by_hand = always;
            if let (true, Some(look)) = (instead, &look) {
                if self.agreed(look)? {
                    continue;
                }
                by_hand = true;
            }
            let before = desktop::remember_foreground();
            let (reply, answer) = channel();
            (self.sink)(Event::Ask {
                line: line.into(),
                detail: detail.into(),
                why: why.clone(),
                may_always,
                by_hand,
                second: look,
                reply,
            });
            desktop::raise_self();
            let said = self.wait_for(answer).unwrap_or(Answer::No);
            store::log("approval", json!({"tool": name, "args": args, "why": why, "answer": format!("{said:?}")}));
            if self.stop.is_set() {
                return Err("the user stopped this work: end now".into());
            }
            match said {
                Answer::No => return Err("the user said no to this step. Do not try it another way; go on with the rest or ask".into()),
                Answer::Always => drop(self.rules.always.lock().unwrap().insert(name.into())),
                Answer::Once => {}
            }
            self.approved = !always;
            desktop::back_to(before);
            break; // a step is asked once
        }
        Ok(())
    }

    /// Waits for the second model on a step that would not be asked. No answer counts as no agreement.
    fn agreed(&self, look: &Arc<Mutex<Look>>) -> Result<bool, String> {
        let name = look.lock().unwrap().name.clone();
        (self.sink)(Event::Looking(Some(name.clone())));
        let said = loop {
            if let Some(said) = look.lock().unwrap().said.clone() {
                break said;
            }
            if !self.stop.sleep(Duration::from_millis(100)) {
                return Err("the user stopped this work: end now".into());
            }
        };
        (self.sink)(Event::Looking(None));
        let agrees = said.agrees == Some(true);
        if agrees {
            (self.sink)(Event::Agreed { name, why: said.why });
        }
        Ok(agrees)
    }

    fn wait_for<T>(&self, answer: Receiver<T>) -> Option<T> {
        loop {
            match answer.recv_timeout(Duration::from_millis(100)) {
                Ok(said) => return Some(said),
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) if self.stop.is_set() => return None,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    fn run(&mut self, name: &str, args: &Value) -> Result<(String, Option<Shot>), String> {
        let window = number(args, "window").map(|n| n as i64);
        let whole = |key: &str| number(args, key).map(|n| n as i32);
        let yes = |key: &str| args.get(key).and_then(Value::as_bool).unwrap_or(false);
        let stop = self.stop.clone();
        let said = match name {
            "screenshot" => {
                self.make_room();
                let shot = self.desktop.screenshot(window)?;
                return Ok((format!("the screen, {} x {} pixels", shot.width, shot.height), Some(shot)));
            }
            "read_document" => return self.read_document(args),
            "zoom" => {
                let (from, to) = (self.point(args, "x", "y")?, self.point(args, "to_x", "to_y")?);
                let shot = self.desktop.zoom(from, to)?;
                return Ok(("that part of the screen, for reading only: click by the last screenshot's coordinates".into(), Some(shot)));
            }
            "move_mouse" => {
                let (x, y) = self.point(args, "x", "y")?;
                self.desktop.hover(x, y)
            }
            "list_windows" => self.desktop.list_windows(),
            "read_ui" => self.desktop.read_ui(window, &stop),
            "click_element" => {
                self.desktop.click_element(need(args, "element")? as usize, args["button"].as_str() == Some("right"), yes("double"), &stop)
            }
            "set_text" => self.desktop.set_text(need(args, "element")? as usize, text(args, "text")?, &stop),
            "click" => {
                let (x, y) = self.point(args, "x", "y")?;
                self.desktop.click(x, y, args["button"].as_str().unwrap_or("left"), yes("double"), &stop)
            }
            "drag" => {
                let (from, to) = (self.point(args, "x", "y")?, self.point(args, "to_x", "to_y")?);
                self.desktop.drag(from, to, &stop)
            }
            "scroll" => {
                let (x, y) = self.point(args, "x", "y")?;
                self.desktop.scroll(x, y, need(args, "amount")? as i32, &stop)
            }
            "type_text" => self.desktop.type_text(text(args, "text")?, &stop),
            "press_keys" => self.desktop.press_keys(
                text(args, "keys")?,
                number(args, "times").unwrap_or(1.0) as u32,
                args["then_type"].as_str().unwrap_or(""),
                &stop,
            ),
            "window" => self.desktop.window(
                need(args, "window")? as i64,
                text(args, "action")?,
                [whole("x"), whole("y"), whole("width"), whole("height")],
            ),
            "open" => {
                let (target, more) = (text(args, "target")?, args["arguments"].as_str().unwrap_or(""));
                match crate::web::in_own_window(target).filter(|_| more.is_empty()) {
                    Some((browser, address)) => self.desktop.open(&browser, &address),
                    None => self.desktop.open(target, more).or_else(|why| self.open_by_name(target, more, why)),
                }
            }
            "show_files" => {
                let paths: Vec<String> =
                    args["paths"].as_array().into_iter().flatten().filter_map(Value::as_str).take(50).map(String::from).collect();
                self.desktop.show_files(&paths)
            }
            "run_powershell" => crate::proc::powershell_told(
                text(args, "command")?,
                Duration::from_secs(number(args, "timeout_seconds").unwrap_or(120.0).clamp(1.0, 1800.0) as u64),
                &stop,
                &mut self.teller(args),
            ),
            "list_processes" => self.desktop.list_processes(args["name"].as_str().unwrap_or("")),
            "end_process" => self.desktop.end_process(need(args, "pid")? as u32),
            "list_dir" => list_dir(text(args, "path")?),
            "read_file" => read_file(text(args, "path")?, number(args, "from_line"), number(args, "lines")),
            "write_file" => {
                let (path, content) = (text(args, "path")?, text(args, "content")?);
                if let Some(folder) = std::path::Path::new(path).parent() {
                    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
                }
                std::fs::write(path, content).map(|()| format!("wrote {} characters", content.chars().count())).map_err(|e| e.to_string())
            }
            "web_open" => crate::web::open(text(args, "url")?, yes("new_tab"), &stop),
            "web_read" => crate::web::read(number(args, "from").unwrap_or(0.0) as usize, &stop),
            "web_click" => crate::web::click(need(args, "element")? as usize, yes("accept_box"), &stop),
            "web_type" => crate::web::write(need(args, "element")? as usize, text(args, "text")?, yes("enter"), &stop),
            "web_fill" => self.fill(args),
            "fill_form" => self.fill_form(args),
            "plan_files" => self.plan_files(args),
            "undo_files" => self.undo_files(),
            "lookout" => self.set_lookout(args),
            "web_human" => self.human(),
            "web_go" => crate::web::go(text(args, "action")?, number(args, "tab").map(|n| n as usize), &stop),
            "web_scroll" => crate::web::scroll(need(args, "pages")?, &stop),
            "web_upload" => crate::web::upload(need(args, "element")? as usize, text(args, "path")?, &stop),
            "clipboard_get" => arboard::Clipboard::new()
                .and_then(|mut c| c.get_text())
                .map_err(|e| format!("the clipboard holds no text that can be read: {e}")),
            "clipboard_set" => {
                let text = text(args, "text")?.to_string();
                arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).map(|()| "done".into()).map_err(|e| e.to_string())
            }
            "wait" => self.wait(args),
            "read_recipe" => {
                let name = text(args, "name")?;
                let all = crate::recipes::load();
                crate::recipes::find(&all, name).map(crate::recipes::told).ok_or_else(|| {
                    format!("there is no recipe {name}; there are: {}", all.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(", "))
                })
            }
            "save_recipe" => {
                let days = args["days"].as_array().into_iter().flatten().filter_map(Value::as_u64).map(|d| d as u8).collect();
                let when = match args["time"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
                    Some(time) => Some(crate::recipes::When::new(time, days)?),
                    None => None,
                };
                let on = crate::tools::trigger_of(args)?;
                let (steps, trusted) = self.trace.lock().unwrap().clone();
                crate::recipes::put(crate::recipes::Recipe {
                    name: text(args, "name")?.trim().into(),
                    task: text(args, "task")?.trim().into(),
                    when,
                    on,
                    steps,
                    trusted,
                    ..Default::default()
                })?;
                (self.sink)(Event::Recipes);
                Ok("saved".into())
            }
            "notify" => {
                (self.sink)(Event::Notify(clip(text(args, "text")?, 400)));
                Ok("the user is told".into())
            }
            "ask_user" => {
                let (reply, answer) = channel();
                let before = desktop::remember_foreground();
                (self.sink)(Event::Question { text: text(args, "question")?.into(), reply });
                desktop::raise_self();
                let said = self
                    .wait_for(answer)
                    .ok_or("no answer: nobody is here to ask. Decide yourself where it is safe, else stop and say why");
                desktop::back_to(before);
                said.map_err(String::from)
            }
            other => Err(format!("there is no tool {other}")),
        }?;
        if matches!(name, "window" | "open") {
            self.make_room();
        }
        Ok((said, None))
    }

    /// So that the user can go on reading beside a program that fills the screen.
    fn make_room(&self) {
        if !self.rules.guest && desktop::make_room() {
            (self.sink)(Event::Aside);
        }
    }
}

impl Hands {
    /// Passes on what a long step writes: its own last line, or that of the log it named with `follow`.
    fn teller(&self, args: &Value) -> impl FnMut(&str) + use<> {
        let (sink, mut last) = (self.sink.clone(), String::new());
        let log = args["follow"].as_str().map(std::path::PathBuf::from);
        move |line: &str| {
            let end = log.as_deref().and_then(|log| crate::proc::end_of(log, 4000)).map(|b| crate::proc::last_line(&b)).unwrap_or_default();
            let now = if end.is_empty() { line } else { &end };
            if !now.is_empty() && now != last {
                last = now.into();
                sink(Event::Progress(last.clone()));
            }
        }
    }

    /// Waits for a time, or until a program ends, while the user sees what its log says.
    fn wait(&self, args: &Value) -> Result<String, String> {
        let time = need(args, "seconds")?.clamp(0.1, 1500.0);
        let pid = number(args, "pid").map(|n| n as u32);
        let mut tell = self.teller(args);
        let (begun, mut ended) = (std::time::Instant::now(), false);
        while begun.elapsed().as_secs_f64() < time && !ended {
            let left = (time - begun.elapsed().as_secs_f64()).clamp(0.01, 0.5);
            if !self.stop.sleep(Duration::from_secs_f64(left)) {
                return Err("stopped".into());
            }
            tell("");
            ended = pid.is_some_and(|pid| !desktop::is_alive(pid));
        }
        let waited = begun.elapsed().as_secs();
        let mut told = match (pid, ended) {
            (Some(pid), true) => format!("the program {pid} ended after {waited} seconds"),
            (Some(pid), false) => format!("waited {waited} seconds; the program {pid} still runs"),
            _ => format!("waited {time} seconds"),
        };
        if let Some(end) = args["follow"].as_str().and_then(|log| crate::proc::end_of(std::path::Path::new(log), 3000)) {
            let text = String::from_utf8_lossy(&end.into_iter().filter(|b| *b != 0).collect::<Vec<_>>()).into_owned();
            told += &format!("\nthe end of the log:\n{}", text.trim());
        }
        Ok(told)
    }

    /// A Store app has no program file to start: it is looked up by its name in the Start menu.
    fn open_by_name(&self, name: &str, arguments: &str, why: String) -> Result<String, String> {
        if !why.contains("could not find") || !arguments.is_empty() || name.contains(['\\', '/', ':']) {
            return Err(why);
        }
        let list =
            crate::proc::powershell("Get-StartApps | ForEach-Object { $_.Name + '|' + $_.AppID }", Duration::from_secs(30), &self.stop)?;
        let (found, id) = start_app(&list, name).ok_or(why)?;
        if policy::opens_a_console(&found, &id) {
            return Err(format!("\"{found}\" can run commands: open it by the name of its program"));
        }
        self.desktop.open(&format!("shell:AppsFolder\\{id}"), "").map(|_| format!("opened \"{found}\" from the Start menu"))
    }

    /// The user passes the check in their own browser window; the job goes on once it is seen to be passed.
    fn human(&mut self) -> Result<String, String> {
        let (first, host) = crate::web::check(true, &self.stop)?;
        let (reply, answer) = channel();
        (self.sink)(Event::Human { host: host.clone(), reply });
        let mut looked = std::time::Instant::now();
        let passed = loop {
            match answer.recv_timeout(Duration::from_millis(150)) {
                Ok(going_on) => break going_on,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("nobody is here to pass the check: stop and say that this page needs a person".into())
                }
                Err(RecvTimeoutError::Timeout) if self.stop.is_set() => return Err("the user stopped this work: end now".into()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            // If the check cannot be seen on the page (an unknown kind), only the user's word counts.
            if first == Some(true) && looked.elapsed() > Duration::from_millis(900) {
                looked = std::time::Instant::now();
                if matches!(crate::web::check(false, &self.stop), Ok((None | Some(false), _))) {
                    break true;
                }
            }
        };
        (self.sink)(Event::HumanDone);
        store::log("human", json!({"site": host, "passed": passed}));
        if !passed {
            return Err("the user did not want to do it. Do not try another way around the check; go on with the rest or stop".into());
        }
        crate::web::read(0, &self.stop).map(|page| format!("the user is through. The page now:\n{page}"))
    }

    /// Fills password, card and code fields. The values go from the user or the vault to the page;
    /// the model, the log and the chat only learn how many fields were filled.
    fn fill(&mut self, args: &Value) -> Result<String, String> {
        let numbers: Vec<usize> =
            args["elements"].as_array().into_iter().flatten().filter_map(Value::as_u64).map(|n| n as usize).take(12).collect();
        if numbers.is_empty() {
            return Err("elements is missing".into());
        }
        let mut fields = crate::web::fields(&numbers, &self.stop)?;
        let of_card = fields.needs.iter().any(|(_, n)| n.of_card());
        if of_card {
            // An unnamed text field in a card form is the name on the card.
            fields.needs.iter_mut().filter(|(_, n)| *n == Need::User).for_each(|(_, n)| *n = Need::Holder);
        }
        let mut needs: Vec<Need> = fields.needs.iter().map(|(_, need)| *need).collect();
        needs.sort();
        needs.dedup();
        if of_card && needs.iter().any(|n| !n.of_card()) {
            return Err("fill in the card fields on their own, and the other fields with web_type".into());
        }
        let login = secrets::login(&fields.host);
        if needs == [Need::User] && login.is_none() {
            return Err(format!("no account is saved for {}: write what the user told you with web_type, or ask them", fields.host));
        }
        let kept = |need: &Need| match (need, &login) {
            (Need::User, Some(l)) => Some(l.user.clone()).filter(|u| !u.is_empty()),
            (Need::Password, Some(l)) => Some(l.password.clone()).filter(|p| !p.is_empty()),
            _ => None,
        };
        let saved: std::collections::BTreeMap<Need, String> = needs.iter().filter_map(|n| Some((*n, kept(n)?))).collect();
        let quiet = !self.rules.guest
            && *self.rules.mode.lock().unwrap() != Mode::AskAll
            && saved.len() == needs.len()
            && login.as_ref().is_some_and(|l| l.quiet);
        let mut given = Given { values: saved.clone(), ..Default::default() };
        if !quiet {
            let (reply, answer) = channel();
            let before = desktop::remember_foreground();
            (self.sink)(Event::Secret(SecretAsk {
                who: None,
                host: fields.host.clone(),
                page: fields.page.clone(),
                needs: needs.clone(),
                login: login.clone(),
                reply,
            }));
            desktop::raise_self();
            let said = self.wait_for(answer);
            desktop::back_to(before);
            given = match said {
                Some(Some(given)) => given,
                Some(None) => {
                    return Err("the user did not want this filled in. Do not try it another way; go on with the rest or ask".into())
                }
                None => return Err("nobody is here to give it: stop and say that a sign-in is needed".into()),
            };
        }
        store::log("fill", json!({"site": fields.host, "fields": needs.len(), "asked": !quiet}));
        let mut boxes = 0;
        let code_boxes = fields.needs.iter().filter(|(_, n)| *n == Need::Code).count();
        for (number, need) in &fields.needs {
            let value = given.values.get(need).filter(|v| !v.is_empty()).ok_or("a value is missing: ask for the fields again")?;
            if *need == Need::Code && code_boxes > 1 {
                let one = value.chars().nth(boxes).ok_or("the code is shorter than its boxes")?;
                boxes += 1;
                crate::web::put(*number, *need, &one.to_string(), &self.stop)?;
            } else {
                crate::web::put(*number, *need, value, &self.stop)?;
            }
        }
        // (After the page accepted it: something written in the wrong place must not be saved.)
        if given.save {
            let get = |need: Need| given.values.get(&need).cloned().unwrap_or_default();
            let kept = if of_card {
                match Card::read(&get(Need::Holder), &get(Need::Number), &format!("{} {}", get(Need::Month), get(Need::Year))) {
                    Some(card) => secrets::save_card(&card),
                    None => Ok(()),
                }
            } else {
                let old = login.unwrap_or_default();
                let password =
                    [get(Need::NewPassword), get(Need::Password), old.password].into_iter().find(|p| !p.is_empty()).unwrap_or_default();
                let user = [get(Need::User), old.user].into_iter().find(|u| !u.is_empty()).unwrap_or_default();
                secrets::save_login(&Login { host: fields.host.clone(), user, password, quiet: given.quiet })
            };
            if let Err(why) = kept {
                (self.sink)(Event::Notice(why));
            }
        }
        Ok(format!(
            "{} field(s) filled in on {}; the values are not shown to you. The form is not submitted yet",
            fields.needs.len(),
            fields.host
        ))
    }
}

/// The app of that name in a list of "name|id" lines: the same name first, else the shortest that has it.
fn start_app(list: &str, wanted: &str) -> Option<(String, String)> {
    let plain = |text: &str| text.to_lowercase().trim_end_matches(".exe").replace([' ', '-'], "");
    let wanted = plain(wanted);
    if wanted.chars().count() < 2 {
        return None;
    }
    list.lines()
        .filter_map(|line| line.trim().rsplit_once('|'))
        .filter(|(name, id)| plain(name).contains(&wanted) && !id.is_empty())
        .min_by_key(|(name, _)| (plain(name) != wanted, !plain(name).starts_with(&wanted), name.len()))
        .map(|(name, id)| (name.to_string(), id.to_string()))
}

fn list_dir(path: &str) -> Result<String, String> {
    const MOST: usize = 500;
    let mut names: Vec<(bool, String, u64)> = std::fs::read_dir(path)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|one| {
            let about = one.metadata().ok();
            let folder = about.as_ref().is_some_and(|m| m.is_dir());
            (!folder, one.file_name().to_string_lossy().into_owned(), about.map_or(0, |m| m.len()))
        })
        .collect();
    names.sort_by_key(|(file, name, _)| (*file, name.to_lowercase()));
    let more = names.len().saturating_sub(MOST);
    let mut lines: Vec<String> = names
        .into_iter()
        .take(MOST)
        .map(|(file, name, size)| if file { format!("{name}  {size} bytes") } else { format!("{name}\\") })
        .collect();
    if more > 0 {
        lines.push(format!("… and {more} more"));
    }
    Ok(if lines.is_empty() { "empty".into() } else { lines.join("\n") })
}

fn read_file(path: &str, from: Option<f64>, count: Option<f64>) -> Result<String, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > 20_000_000 {
        return Err(format!("too large to read whole ({size} bytes): read a part of it with run_powershell"));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let whole = match bytes.as_slice() {
        // Notepad's "Unicode".
        [0xff, 0xfe, rest @ ..] => {
            String::from_utf16_lossy(&rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
        }
        bytes if bytes.iter().take(4000).any(|b| *b == 0) => return Err("that is not a text file".into()),
        bytes => String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)).into_owned(),
    };
    let from = from.unwrap_or(1.0).max(1.0) as usize;
    let count = count.unwrap_or(400.0).clamp(1.0, 5000.0) as usize;
    let lines: Vec<&str> = whole.lines().collect();
    let shown = lines.iter().skip(from - 1).take(count).copied().collect::<Vec<_>>().join("\n");
    let last = (from - 1 + count).min(lines.len());
    Ok(if last < lines.len() || from > 1 { format!("{shown}\n(lines {from}-{last} of {})", lines.len()) } else { shown })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_app_is_found_by_its_name() {
        let list = "Outlook (classic)|Microsoft.Office.OUTLOOK.EXE.15\r\nOutlook|Microsoft.OutlookForWindows_8wekyb3d8bbwe!Microsoft.OutlookforWindows\r\nSticky Notes|Microsoft.MicrosoftStickyNotes_8wekyb3d8bbwe!App\r\nWindows PowerShell|{1AC14E77}\\WindowsPowerShell\\v1.0\\powershell.exe";
        let id = |name: &str| start_app(list, name).map(|(_, id)| id);
        assert!(id("outlook").unwrap().contains("OutlookForWindows") && id("stickynotes").unwrap().ends_with("!App"));
        assert!(id("no such app").is_none() && id("").is_none());
        let (name, id) = start_app(list, "windows powershell").unwrap();
        assert!(policy::opens_a_console(&name, &id) && !policy::opens_a_console("Outlook", "Microsoft.OutlookForWindows"));
    }
}
