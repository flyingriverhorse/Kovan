//! Kovan from the outside: the real `kovan-cli`, with a scripted model in place of a real one.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

/// A folder of its own for each test, removed at the end.
struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Place {
        let folder = std::env::temp_dir().join(format!("kovan-test-{name}-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("Kovan")).unwrap();
        Place(folder)
    }
    /// `kovan-cli` with its settings and logs in this folder.
    fn kovan(&self) -> Command {
        let mut run = Command::new(env!("CARGO_BIN_EXE_kovan-cli"));
        run.env("APPDATA", &self.0).env("LOCALAPPDATA", &self.0).env_remove("KOVAN_API_KEY");
        run
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An OpenAI-compatible server whose model asks for these tools in turn and then says "Done."
/// Returns its address and what each tool answered.
fn model(steps: Vec<(&'static str, Value)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let door = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("http://{}/v1", door.local_addr().unwrap());
    let answers = Arc::new(Mutex::new(vec![]));
    let heard = answers.clone();
    std::thread::spawn(move || {
        for mut guest in door.incoming().flatten() {
            let mut from = BufReader::new(guest.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                from.read_line(&mut line).unwrap();
                if let Some(count) = line.to_lowercase().strip_prefix("content-length:") {
                    length = count.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            from.read_exact(&mut body).unwrap();
            let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
            let said: Vec<String> = asked["messages"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|m| m["role"] == "tool")
                .map(|m| m["content"].as_str().unwrap_or("").to_string())
                .collect();
            // The second model is this server too: it agrees with everything but "secret".
            let whole = asked.to_string();
            let judging = whole.contains("second pair of eyes");
            assert!(!judging || asked.get("tools").is_none(), "the second model must have no tools");
            let message = match steps.get(said.len()) {
                _ if judging => {
                    let agree = !whole.contains("secret");
                    let why = if agree { "It is what you asked for." } else { "You did not ask for that." };
                    json!({"role": "assistant", "content": json!({"agree": agree, "why": why}).to_string()})
                }
                Some((name, args)) => {
                    let call = json!({"name": name, "arguments": args.to_string()});
                    json!({"role": "assistant", "content": null, "tool_calls": [{"id": format!("c{}", said.len()), "type": "function", "function": call}]})
                }
                None => json!({"role": "assistant", "content": "Done."}),
            };
            if !judging {
                *heard.lock().unwrap() = said;
            }
            let answer = json!({"choices": [{"message": message}]}).to_string();
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", answer.len());
            let _ = guest.write_all(head.as_bytes()).and_then(|()| guest.write_all(answer.as_bytes()));
        }
    });
    (address, answers)
}

fn job(place: &Place, address: &str, more: &[&str]) -> Output {
    std::fs::write(place.0.join("Kovan/settings.json"), json!({"api_url": address}).to_string()).unwrap();
    place.kovan().args(["run", "--engine", "api", "--model", "scripted"]).args(more).arg("Write the note").output().unwrap()
}

#[test]
fn a_risky_step_is_refused_when_nobody_can_approve_it() {
    let place = Place::new("refused");
    let note = place.0.join("note.txt");
    let (address, answers) = model(vec![("list_windows", json!({})), ("write_file", json!({"path": note, "content": "hello"}))]);
    let done = job(&place, &address, &[]);
    let told = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{told}");
    assert!(String::from_utf8_lossy(&done.stdout).contains("Done."));
    assert!(told.contains("needed approval, refused"), "{told}");
    assert_eq!(answers.lock().unwrap().len(), 2);
    assert!(!note.exists());
}

/// The command only prints a word that Kovan treats as destructive: harmless even if it ran.
#[test]
fn full_auto_writes_a_file_but_still_asks_about_a_destructive_command() {
    let place = Place::new("auto");
    let note = place.0.join("note.txt");
    let command = "Write-Output 'the words clear-recyclebin in a sentence'";
    let (address, _) =
        model(vec![("write_file", json!({"path": note, "content": "hello"})), ("run_powershell", json!({"command": command}))]);
    let done = job(&place, &address, &["--full-auto"]);
    let told = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{told}");
    assert_eq!(std::fs::read_to_string(&note).unwrap(), "hello");
    assert!(told.contains("needed approval, refused"), "{told}");
}

#[test]
fn on_full_auto_only_what_the_second_model_agrees_with_is_done() {
    let place = Place::new("second");
    let (good, bad) = (place.0.join("good.txt"), place.0.join("bad.txt"));
    let (address, answers) = model(vec![
        ("write_file", json!({"path": good, "content": "hello"})),
        ("write_file", json!({"path": bad, "content": "the secret"})),
    ]);
    let done = job(&place, &address, &["--full-auto", "--second", "api=judge"]);
    let told = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{told}");
    assert!(told.contains("agrees: It is what you asked for.") && told.contains("You did not ask for that."), "{told}");
    assert!(good.exists() && !bad.exists(), "{told}");
    assert_eq!(answers.lock().unwrap().len(), 2);
}

#[test]
fn a_form_is_filled_unasked_only_if_every_value_stands_in_the_document() {
    let place = Place::new("form");
    let bill = place.0.join("bill.txt");
    std::fs::write(&bill, "Invoice AUR-187\nTotal: 1,314.60\n").unwrap();
    let form = |total: &str| json!({"document": bill, "where": "window", "fields": [{"element": 1, "label": "Total", "value": total, "source": "1:2"}]});
    let (address, answers) =
        model(vec![("read_document", json!({"path": bill})), ("fill_form", form("1314.60")), ("fill_form", form("1500"))]);
    job(&place, &address, &["--full-auto"]);
    let answers = answers.lock().unwrap();
    assert!(answers[0].contains("1:2 Total: 1,314.60"), "{answers:?}");
    assert!(answers[1].contains("1 of 1 fields written"), "{answers:?}");
    assert!(answers[2].contains("nobody is here to check the form"), "{answers:?}");
}

#[test]
fn many_files_are_moved_in_one_step_and_come_back() {
    let place = Place::new("many");
    for name in ["a.pdf", "b.pdf", "c.txt"] {
        std::fs::write(place.0.join(name), name).unwrap();
    }
    let actions = json!([{"do": "move", "from": place.0.join("*.pdf"), "to": place.0.join("pdf")}]);
    let step = || ("plan_files", json!({"title": "PDFs", "actions": actions}));
    let (address, answers) = model(vec![step(), ("undo_files", json!({})), step()]);
    job(&place, &address, &["--full-auto"]);
    let told = answers.lock().unwrap().clone();
    assert!(told[0].contains("done: 2 of 2") && told[1].contains("2 back in place"), "{told:?}");
    assert!(place.0.join("pdf/b.pdf").exists() && place.0.join("c.txt").exists());
    // Without "Full auto" the list has to be looked at.
    let (address, answers) =
        model(vec![("plan_files", json!({"title": "x", "actions": [{"do": "delete", "from": place.0.join("c.txt")}]}))]);
    job(&place, &address, &[]);
    assert!(answers.lock().unwrap()[0].contains("nobody is here to look at the list") && place.0.join("c.txt").exists());
}

#[test]
fn the_log_keeps_the_length_of_a_written_text_and_not_the_text() {
    let place = Place::new("log");
    let (address, _) = model(vec![("write_file", json!({"path": place.0.join("note.txt"), "content": "correct horse battery"}))]);
    job(&place, &address, &["--full-auto"]);
    let files = std::fs::read_dir(place.0.join("Kovan/logs")).unwrap().flatten();
    let logs: String = files.map(|one| std::fs::read_to_string(one.path()).unwrap()).collect();
    assert!(logs.contains("write_file") && logs.contains("21 characters"), "{logs}");
    assert!(!logs.contains("battery"));
}

#[test]
fn other_agents_see_the_tools_but_stay_out_until_the_user_lets_them_in() {
    let place = Place::new("guest");
    let mut run = place.kovan().arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = run.stdin.take().unwrap();
    let me = json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test"}});
    for request in [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": me}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "screenshot", "arguments": {}}}),
    ] {
        writeln!(input, "{request}").unwrap();
    }
    drop(input);
    let said = String::from_utf8(run.wait_with_output().unwrap().stdout).unwrap();
    let said: Vec<Value> = said.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(said.iter().map(|a| a["id"].as_u64().unwrap()).collect::<Vec<_>>(), [1, 2, 3]);
    let names: Vec<&str> = said[1]["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
    assert!(names.contains(&"screenshot") && names.contains(&"web_open"), "{names:?}");
    assert_eq!(said[2]["result"]["isError"], true);
}

#[test]
fn a_wrong_option_is_named_and_nothing_runs() {
    let place = Place::new("option");
    let done = place.kovan().args(["run", "--everything", "x"]).output().unwrap();
    assert_eq!(done.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&done.stderr).contains("unknown option: --everything"));
}
