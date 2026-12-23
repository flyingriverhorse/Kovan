//! Two small programs the CLIs start: the tool bridge and agy's hook.

use crate::mcp::SERVER;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;

/// Carries lines between the CLI (stdio) and Kovan (local connection).
pub fn carry(file: &str) -> i32 {
    let told: Value = match std::fs::read_to_string(file).map(|t| serde_json::from_str(&t)) {
        Ok(Ok(told)) => told,
        _ => {
            eprintln!("kovan: {file} could not be read");
            return 1;
        }
    };
    let port = told["port"].as_u64().unwrap_or(0) as u16;
    let mut kovan = match TcpStream::connect(("127.0.0.1", port)) {
        Ok(kovan) => kovan,
        Err(e) => {
            eprintln!("kovan: the tool server could not be reached: {e}");
            return 1;
        }
    };
    let Ok(from_kovan) = kovan.try_clone() else { return 1 };
    if kovan.write_all(format!("{}\n", told["key"].as_str().unwrap_or("")).as_bytes()).is_err() {
        return 1;
    }
    std::thread::spawn(move || {
        let mut lines = BufReader::new(from_kovan);
        let mut line = Vec::new();
        while lines.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let mut out = std::io::stdout().lock();
            if out.write_all(&line).and_then(|()| out.flush()).is_err() {
                break;
            }
            line.clear();
        }
        std::process::exit(0); // Kovan closed it: nothing is left to carry
    });
    let mut input = std::io::stdin().lock();
    let mut line = Vec::new();
    while input.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        if !line.ends_with(b"\n") {
            line.push(b'\n');
        }
        if kovan.write_all(&line).is_err() {
            return 1;
        }
        line.clear();
    }
    0
}

/// `kovan-cli mcp`: the MCP server given to other agents (Claude Code, Codex, Copilot, KOLONİ…).
/// It lists the tools itself and connects to Kovan only when a tool is really called (starting it if
/// closed). Kovan's window decides, asks and logs: no tool runs here.
pub fn guest() -> i32 {
    let mut kovan: Option<TcpStream> = None;
    let mut who = json!({"name": "A program"});
    let mut input = std::io::stdin().lock();
    let mut line = Vec::new();
    let say = |message: Value| {
        let mut out = std::io::stdout().lock();
        out.write_all(format!("{message}\n").as_bytes()).and_then(|()| out.flush()).is_ok()
    };
    while input.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        let request: Value = serde_json::from_slice(&line).unwrap_or(Value::Null);
        line.clear();
        let (id, method) = (request["id"].clone(), request["method"].as_str().unwrap_or(""));
        if id.is_null() || method.is_empty() {
            continue; // a notification
        }
        if method == "initialize" && request["params"]["clientInfo"].is_object() {
            who = request["params"]["clientInfo"].clone();
        }
        if method != "tools/call" {
            let said = match crate::mcp::describe(method, &request["params"]) {
                Some(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                None => {
                    json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("method not supported: {method}")}})
                }
            };
            if !say(said) {
                break;
            }
            continue;
        }
        let mut sent = false;
        let mut why = String::new();
        for _ in 0..2 {
            if kovan.is_none() {
                match reach(&who) {
                    Ok(door) => kovan = Some(door),
                    Err(reason) => {
                        why = reason;
                        break;
                    }
                }
            }
            sent = kovan.as_mut().is_some_and(|k| k.write_all(format!("{request}\n").as_bytes()).is_ok());
            if sent {
                break;
            }
            kovan = None; // Kovan closed meanwhile: try once more
        }
        if !sent {
            say(
                json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": format!("error: {why}")}], "isError": true}}),
            );
        }
    }
    0
}

const KNOCK: &str = "kovan-hello";

/// Connects to Kovan's outside door; starts Kovan if it is closed.
fn reach(who: &Value) -> Result<TcpStream, String> {
    if !crate::store::load().guests {
        return Err("Kovan does not let other agents in: the user can allow it in Kovan's settings (Settings > Other agents)".into());
    }
    let knock = || -> Option<(TcpStream, Value)> {
        let told: Value = serde_json::from_str(&std::fs::read_to_string(crate::store::door_file()).ok()?).ok()?;
        TcpStream::connect(("127.0.0.1", told["port"].as_u64()? as u16)).ok().map(|door| (door, told))
    };
    let mut found = knock();
    if found.is_none() {
        let here = std::env::current_exe().map_err(|e| e.to_string())?;
        let window = here.with_file_name(if cfg!(windows) { "kovan.exe" } else { "kovan" });
        // Through Explorer: the agent closes the MCP server with everything it started, and Kovan must not go with it.
        let mut run = if cfg!(all(windows, not(feature = "wine"))) {
            let mut run = std::process::Command::new("explorer.exe");
            run.arg(window);
            run
        } else {
            std::process::Command::new(window)
        };
        run.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        run.spawn().map_err(|e| format!("Kovan could not be opened: {e}"))?;
        for _ in 0..80 {
            std::thread::sleep(std::time::Duration::from_millis(250));
            found = knock();
            if found.is_some() {
                break;
            }
        }
    }
    let (mut door, told) = found.ok_or("Kovan did not open in time")?;
    let hello =
        json!({"jsonrpc": "2.0", "id": KNOCK, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "clientInfo": who}});
    door.write_all(format!("{}\n{hello}\n", told["key"].as_str().unwrap_or("")).as_bytes()).map_err(|e| e.to_string())?;
    let mut lines = BufReader::new(door.try_clone().map_err(|e| e.to_string())?);
    let mut first = String::new();
    lines.read_line(&mut first).map_err(|e| e.to_string())?;
    if !first.contains(KNOCK) {
        return Err("Kovan did not answer".into());
    }
    let waker = door.try_clone().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let mut line = Vec::new();
        while lines.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let mut out = std::io::stdout().lock();
            if out.write_all(&line).and_then(|()| out.flush()).is_err() {
                break;
            }
            line.clear();
        }
        let _ = waker.shutdown(std::net::Shutdown::Both); // make the next write fail, so that it reconnects
    });
    Ok(door)
}

/// May one of agy's tools run? Only Kovan's tools and reading their definitions.
pub fn agy_may(call: &Value) -> bool {
    let (name, args) = (call["toolCall"]["name"].as_str().unwrap_or(""), &call["toolCall"]["args"]);
    // The spelling of the keys may vary (ServerName, server_name): only letters are compared.
    let find = |wanted: &str| {
        args.as_object().and_then(|all| {
            all.iter()
                .find(|(key, _)| key.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase() == wanted)
                .and_then(|(_, value)| value.as_str())
        })
    };
    match name {
        "call_mcp_tool" => find("servername").or_else(|| find("server")) == Some(SERVER),
        "view_file" => find("absolutepath").or_else(|| find("path")).is_some_and(|path| {
            let path = path.replace('\\', "/").to_lowercase();
            path.contains(&format!("/.gemini/antigravity-cli/mcp/{SERVER}/")) && !path.contains("..") && path.ends_with(".json")
        }),
        _ => false,
    }
}

pub fn agy_hook() -> i32 {
    let mut text = String::new();
    let read = std::io::stdin().read_to_string(&mut text);
    let allowed = read.is_ok() && serde_json::from_str::<Value>(&text).is_ok_and(|call| agy_may(&call));
    let answer = if allowed {
        json!({"decision": "allow", "reason": ""})
    } else {
        json!({"decision": "deny", "reason": "your own tools are off here: use the tools of the \"kovan\" MCP server through call_mcp_tool"})
    };
    println!("{answer}");
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn agy_gets_only_our_tools() {
        let call = |name: &str, args: Value| json!({"toolCall": {"name": name, "args": args}, "stepIdx": 3});
        assert!(agy_may(&call("call_mcp_tool", json!({"ServerName": "kovan", "ToolName": "screenshot"}))));
        assert!(agy_may(&call("view_file", json!({"AbsolutePath": "C:\\t\\.gemini\\antigravity-cli\\mcp\\kovan\\click.json"}))));
        assert!(!agy_may(&call("call_mcp_tool", json!({"ServerName": "github", "ToolName": "x"}))));
        assert!(!agy_may(&call("run_command", json!({"CommandLine": "dir"}))));
        assert!(!agy_may(&call("view_file", json!({"AbsolutePath": "C:\\t\\.gemini\\antigravity-cli\\mcp\\kovan\\..\\..\\a.json"}))));
        assert!(!agy_may(&json!({})));
    }
}
