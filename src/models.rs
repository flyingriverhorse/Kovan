//! Which models can be chosen: the CLI itself is asked, so the list is the one of the user's own
//! account and version. Nothing is sent to a model.

use crate::engines::{line_for, program, Folder};
use crate::proc::{output, spawn};
use crate::store::Settings;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// What the CLI is given.
    pub id: String,
    pub name: String,
    pub about: String,
}

/// Slow (it starts the CLI): called in a thread of its own.
pub fn list(settings: &Settings, engine: &str) -> Result<Vec<Model>, String> {
    let found = match engine {
        "api" => read("api", &crate::api::models(settings)?),
        "agy" => {
            let program = program(settings, engine).ok_or(crate::lang::t("program bulunamadı", "the program was not found"))?;
            printed(&output(&program, &["models"], Duration::from_secs(30))?)
        }
        _ => read(engine, &ask(settings, engine)?),
    };
    Ok(found)
}

/// The requests each CLI is sent in turn; the answer to the last one holds the models.
fn questions(engine: &str) -> Vec<Value> {
    let me = json!({"name": "kovan", "title": "Kovan", "version": env!("CARGO_PKG_VERSION")});
    match engine {
        "claude" => vec![json!({"type": "control_request", "request_id": "1", "request": {"subtype": "initialize"}})],
        "codex" => vec![
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"clientInfo": me}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "model/list", "params": {"limit": 100}}),
        ],
        // (The way KOLONİ asks it, measured there with real accounts.)
        _ => vec![
            json!({"jsonrpc": "2.0", "id": 1, "method": "ping", "params": {}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "models.list", "params": {}}),
        ],
    }
}

fn ask(settings: &Settings, engine: &str) -> Result<Value, String> {
    let program = program(settings, engine).ok_or(crate::lang::t("program bulunamadı", "the program was not found"))?;
    let folder = Folder::new().map_err(|e| e.to_string())?;
    let mut line = line_for(engine, true, "", &folder.0, &folder.0.join("no-door"))?;
    let framed = engine == "copilot";
    if framed {
        line.args = ["--headless", "--no-auto-update", "--log-level", "error", "--stdio"].map(String::from).to_vec();
    }
    let mut command = Command::new(program);
    command.args(&line.args).current_dir(&folder.0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    for (variable, _) in std::env::vars_os() {
        if (line.unset)(&variable.to_string_lossy().to_uppercase()) {
            command.env_remove(&variable);
        }
    }
    command.envs(line.set);
    let mut process = spawn(&mut command, true).map_err(|e| e.to_string())?;
    let mut input = process.child.stdin.take().unwrap();
    let mut out = BufReader::new(process.child.stdout.take().unwrap());
    let (send, lines) = channel::<Value>();
    std::thread::spawn(move || {
        while let Some(text) = if framed { frame(&mut out) } else { line_of(&mut out) } {
            if serde_json::from_slice(&text).is_ok_and(|event| send.send(event).is_err()) {
                break;
            }
        }
    });
    let until = Instant::now() + Duration::from_secs(40);
    let mut last = Err(crate::lang::t("cevap vermedi", "it gave no answer").to_string());
    'all: for (n, question) in questions(engine).into_iter().enumerate() {
        if engine == "codex" && n == 1 {
            let _ = writeln!(input, "{}", json!({"jsonrpc": "2.0", "method": "initialized"}));
        }
        let question = question.to_string();
        let _ = if framed { write!(input, "Content-Length: {}\r\n\r\n{question}", question.len()) } else { writeln!(input, "{question}") }
            .and_then(|()| input.flush());
        loop {
            let Ok(event) = lines.recv_timeout(until.saturating_duration_since(Instant::now())) else { break 'all };
            if event["type"] == "control_response" {
                last = Ok(event["response"]["response"].clone());
            } else if event["id"] == n + 1 && event["method"].is_null() {
                last = match event["error"]["message"].as_str() {
                    Some(why) => Err(why.to_string()),
                    None => Ok(event["result"].clone()),
                };
            } else {
                continue;
            }
            if last.is_err() && !(framed && n == 0) {
                break 'all;
            }
            break;
        }
    }
    process.kill();
    last
}

fn line_of(from: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut line = vec![];
    from.read_until(b'\n', &mut line).ok().filter(|n| *n > 0).map(|_| line)
}

/// One message with a "Content-Length" header before it.
fn frame(from: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut length = 0;
    loop {
        let line = String::from_utf8_lossy(&line_of(from)?).trim().to_ascii_lowercase();
        if let Some(count) = line.strip_prefix("content-length:") {
            length = count.trim().parse().ok().filter(|n: &usize| *n < 32 << 20)?;
        } else if line.is_empty() && length > 0 {
            let mut body = vec![0; length];
            return from.read_exact(&mut body).ok().map(|()| body);
        }
    }
}

/// What `agy models` prints: an id, a tab and its name on each line; other lines are not models.
fn printed(text: &str) -> Vec<Model> {
    text.lines()
        .filter_map(|line| line.trim_end().split_once('\t'))
        .filter(|(id, name)| {
            !id.is_empty() && !name.trim().is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        })
        .map(|(id, name)| Model { id: id.into(), name: name.trim().into(), about: String::new() })
        .collect()
}

fn read(engine: &str, answer: &Value) -> Vec<Model> {
    let (list, id, name) = match engine {
        "claude" => (&answer["models"], "value", "displayName"),
        "codex" => (&answer["data"], "model", "displayName"),
        "copilot" => (&answer["models"], "id", "name"),
        _ => (&answer["data"], "id", "id"),
    };
    let text = |one: &Value, key: &str| one[key].as_str().unwrap_or("").trim().to_string();
    // Copilot's own choice of a model; without premium requests left it may be all the account offers.
    let tiers = answer["auto"]["tiers"].as_array().into_iter().flatten();
    let auto = tiers.filter(|t| t["type"] == "auto" && t["status"]["enabled"] == true).take(1).map(|_| Model {
        id: "auto".into(),
        name: "Auto".into(),
        about: crate::lang::t("modeli Copilot seçer", "Copilot picks the model").into(),
    });
    let named = list
        .as_array()
        .into_iter()
        .flatten()
        .filter(|one| one["hidden"] != true)
        .map(|one| Model {
            id: text(one, id),
            name: Some(text(one, name)).filter(|n| !n.is_empty()).unwrap_or(text(one, id)),
            about: text(one, "description"),
        })
        // (Claude Code lists its default too: that is what an empty choice means.)
        .filter(|m| !m.id.is_empty() && m.id != "default" && m.id != "auto");
    auto.chain(named).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_list_is_read_in_its_own_form() {
        let ids = |engine: &str, answer: Value| read(engine, &answer).into_iter().map(|m| (m.id, m.name)).collect::<Vec<_>>();
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(
            ids("claude", json!({"models": [{"value": "default", "displayName": "Default"}, {"value": "opus", "displayName": "Opus"}]})),
            [pair("opus", "Opus")]
        );
        assert_eq!(ids("codex", json!({"data": [{"model": "a", "displayName": "A"}, {"model": "b", "hidden": true}]})), [pair("a", "A")]);
        let auto = json!({"tiers": [{"id": "balance", "type": "auto", "status": {"enabled": true}}, {"id": "hydrafusion", "type": "fusion", "status": {"enabled": false}}]});
        assert_eq!(ids("copilot", json!({"models": [], "auto": auto})), [pair("auto", "Auto")]);
        assert_eq!(ids("copilot", json!({"models": [{"id": "gpt-6-luna"}]})), [pair("gpt-6-luna", "gpt-6-luna")]);
        assert_eq!(ids("api", json!({"data": [{"id": "qwen"}]})), [pair("qwen", "qwen")]);
        assert!(ids("codex", Value::Null).is_empty());
        let agy = printed("Fetching available models...\ngemini-3.8-flash-low\tGemini 3.8 Flash (Low)\r\nwarning: a\tb\n");
        assert_eq!(
            agy.iter().map(|m| (m.id.as_str(), m.name.as_str())).collect::<Vec<_>>(),
            [("gemini-3.8-flash-low", "Gemini 3.8 Flash (Low)")]
        );
        let mut two = std::io::Cursor::new(b"Content-Length: 2\r\n\r\n{}Content-Type: x\r\nContent-Length: 3\r\n\r\n[1]".to_vec());
        assert_eq!((frame(&mut two).unwrap(), frame(&mut two).unwrap(), frame(&mut two)), (b"{}".to_vec(), b"[1]".to_vec(), None));
    }
}
