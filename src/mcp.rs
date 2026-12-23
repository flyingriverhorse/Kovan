//! The MCP server that gives the CLIs their tools (the Rust form of `ToolServer` in KOLONİ).
//! Talks only to this computer and only to those who know its key.

use crate::lang::t;
use crate::proc::Stop;
use crate::session::{Event, Reply, Rules, Session, Sink};
use crate::tools;
use base64::Engine as _;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const SERVER: &str = "kovan";
const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// The session for a connection: the engine inside always gets the same one, each guest gets its own.
/// The second part: the job to stop if the guest leaves.
type Open = Arc<dyn Fn(&str) -> (Arc<Session>, Option<Stop>) + Send + Sync>;

pub struct Server {
    port: u16,
    key: String,
    pub connected: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
}

impl Server {
    pub fn start(session: Arc<Session>) -> Result<Server, String> {
        Server::listen(Arc::new(move |_| (session.clone(), None)), None)
    }

    /// For other agents that use Kovan as a tool. `busy`: calls of guests are turned away while
    /// Kovan does its own job.
    pub fn for_guests(rules: Rules, pause: Stop, busy: Arc<AtomicBool>, sink: Sink) -> Result<Server, String> {
        let open: Open = Arc::new(move |who| {
            let stop = Stop::under(&pause);
            let (name, outer, met) = (who.to_string(), sink.clone(), AtomicBool::new(false));
            let sink: Sink = Arc::new(move |event| {
                if !met.swap(true, Ordering::SeqCst) {
                    outer(Event::Notice(crate::tr!("{name} bilgisayarı kullanıyor.", "{name} is using the computer.")));
                }
                outer(match event {
                    Event::Ask { line, detail, why, may_always, by_hand, second, reply } => Event::Ask {
                        line,
                        detail,
                        why: crate::tr!("{name} istiyor. {why}", "{name} wants this. {why}"),
                        may_always,
                        by_hand,
                        second,
                        reply,
                    },
                    Event::Question { text, reply } => {
                        Event::Question { text: crate::tr!("{name} soruyor: {text}", "{name} asks: {text}"), reply }
                    }
                    Event::Secret(ask) => Event::Secret(crate::session::SecretAsk { who: Some(name.clone()), ..ask }),
                    Event::Form(ask) => Event::Form(crate::session::FormAsk { who: Some(name.clone()), ..ask }),
                    Event::Plan(ask) => Event::Plan(crate::session::PlanAsk { who: Some(name.clone()), ..ask }),
                    other => other,
                });
            });
            // The mode is shared with Kovan's; "always allow" belongs to this connection only.
            let rules = Rules { mode: rules.mode.clone(), guest: true, ..Default::default() };
            (Session::start(rules, stop.clone(), sink), Some(stop))
        });
        Server::listen(open, Some(busy))
    }

    fn listen(open: Open, busy: Option<Arc<AtomicBool>>) -> Result<Server, String> {
        let door = TcpListener::bind(("127.0.0.1", 0))
            .map_err(|e| crate::tr!("yerel bağlantı açılamadı: {e}", "the local connection could not be opened: {e}"))?;
        let port = door.local_addr().map_err(|e| e.to_string())?.port();
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
        let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let (connected, closed) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (mine, seen, over) = (key.clone(), connected.clone(), closed.clone());
        std::thread::spawn(move || {
            for guest in door.incoming() {
                if over.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(guest) = guest else { continue };
                let (open, busy, key, seen, over) = (open.clone(), busy.clone(), mine.clone(), seen.clone(), over.clone());
                std::thread::spawn(move || {
                    let mut leaving = None;
                    let _ = serve(guest, open, busy, &key, &seen, &over, &mut leaving);
                    if let Some(stop) = leaving {
                        stop.set(); // the guest left: its waiting approval and command end too
                    }
                });
            }
        });
        Ok(Server { port, key, connected, closed })
    }

    /// The file the bridge reads: port and key. They are not put on the command line.
    pub fn write_file(&self, folder: &Path) -> std::io::Result<std::path::PathBuf> {
        let file = folder.join("door.json");
        self.write(&file)?;
        Ok(file)
    }

    pub fn write(&self, file: &Path) -> std::io::Result<()> {
        std::fs::write(file, json!({"port": self.port, "key": self.key}).to_string())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.port)); // wake the waiting `accept`
    }
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

fn serve(
    guest: TcpStream,
    open: Open,
    busy: Option<Arc<AtomicBool>>,
    key: &str,
    seen: &AtomicBool,
    over: &AtomicBool,
    leaving: &mut Option<Stop>,
) -> std::io::Result<()> {
    guest.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut lines = BufReader::new(guest.try_clone()?);
    let mut presented = Vec::new();
    lines.by_ref().take(200).read_until(b'\n', &mut presented)?;
    if !same(presented.trim_ascii(), key.as_bytes()) {
        return Ok(());
    }
    guest.set_read_timeout(None)?;
    let out = Arc::new(Mutex::new(guest));
    let mut line = Vec::new();
    let mut session: Option<Arc<Session>> = None;
    loop {
        line.clear();
        if lines.read_until(b'\n', &mut line)? == 0 || over.load(Ordering::SeqCst) {
            return Ok(());
        }
        let Ok(request) = serde_json::from_slice::<Value>(&line) else { continue };
        let (Some(id), Some(method)) = (request.get("id").cloned(), request["method"].as_str().map(String::from)) else { continue };
        seen.store(true, Ordering::SeqCst);
        if session.is_none() {
            // It gives its own name: shown, not trusted.
            let who: String = request["params"]["clientInfo"]["name"]
                .as_str()
                .unwrap_or(t("Bir program", "A program"))
                .chars()
                .filter(|c| !c.is_control())
                .take(40)
                .collect();
            let (fresh, stop) = open(&who);
            session = Some(fresh);
            *leaving = stop;
        }
        let Some(session) = session.clone() else { continue };
        if method == "tools/call" && busy.as_ref().is_some_and(|b| b.load(Ordering::SeqCst)) {
            let told = json!({"content": [{"type": "text", "text": "error: Kovan is doing a job of its own for the user now: try again later"}], "isError": true});
            let _ = out.lock().unwrap().write_all(format!("{}\n", json!({"jsonrpc": "2.0", "id": id, "result": told})).as_bytes());
            continue;
        }
        // Each request on its own: a "ping" must not go unanswered while a long tool runs. Tools still take turns.
        let out = out.clone();
        std::thread::spawn(move || {
            let answer = match handle(&method, &request["params"], &session) {
                Some(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                None => {
                    json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("method not supported: {method}")}})
                }
            };
            let _ = out.lock().unwrap().write_all(format!("{answer}\n").as_bytes());
        });
    }
}

/// The answer to requests that run no tool.
pub fn describe(method: &str, params: &Value) -> Option<Value> {
    Some(match method {
        "initialize" => {
            let wanted = params["protocolVersion"].as_str().unwrap_or("");
            json!({
                "protocolVersion": if PROTOCOLS.contains(&wanted) { wanted } else { PROTOCOLS[0] },
                "capabilities": {"tools": {}},
                "serverInfo": {"name": SERVER, "version": env!("CARGO_PKG_VERSION")}
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools::all()}),
        "resources/list" => json!({"resources": []}),
        "resources/templates/list" => json!({"resourceTemplates": []}),
        _ => return None,
    })
}

fn handle(method: &str, params: &Value, session: &Session) -> Option<Value> {
    match method {
        "tools/call" => {
            let args = if params["arguments"].is_object() { params["arguments"].clone() } else { json!({}) };
            Some(content(&session.call(params["name"].as_str().unwrap_or(""), args)))
        }
        _ => describe(method, params),
    }
}

fn content(reply: &Reply) -> Value {
    let mut parts = vec![json!({"type": "text", "text": if reply.ok { reply.text.clone() } else { format!("error: {}", reply.text) }})];
    if let Some(shot) = &reply.picture {
        parts
            .push(json!({"type": "image", "mimeType": "image/jpeg", "data": base64::engine::general_purpose::STANDARD.encode(&shot.jpeg)}));
    }
    json!({"content": parts, "isError": !reply.ok})
}
