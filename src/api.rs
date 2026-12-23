//! An OpenAI-compatible server (Ollama, LM Studio, llama.cpp, OpenRouter, OpenAI…): Kovan runs the loop.

use crate::desktop::load_key;
use crate::engines::{conversation, rules, Failure, Turn};
use crate::lang::t;
use crate::session::{clip, Event, Session};
use crate::store::Settings;
use crate::tools;
use base64::Engine as _;
use serde_json::{json, Value};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

const STEPS: usize = 100;

fn local(url: &str) -> bool {
    let host = url.split("://").nth(1).unwrap_or("").split(['/', '?']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    ["127.0.0.1", "localhost", "[::1]"].iter().any(|one| host == *one || host.starts_with(&format!("{one}:")))
}

fn agent(patience: Duration) -> Result<ureq::Agent, String> {
    let tls = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
    Ok(ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(patience)
        .redirects(0) // the key must not be carried to another address
        .build())
}

fn request(url: &str, key: Option<String>, body: Option<Value>, patience: Duration) -> Result<Value, String> {
    let agent = agent(patience)?;
    let mut request = if body.is_some() { agent.post(url) } else { agent.get(url) };
    if let Some(key) = &key {
        request = request.set("Authorization", &format!("Bearer {key}"));
    }
    let answer = match body {
        Some(body) => request.send_json(body),
        None => request.call(),
    };
    match answer {
        Ok(answer) => answer.into_json().map_err(|e| crate::tr!("okunamayan bir cevap geldi: {e}", "the answer could not be read: {e}")),
        Err(ureq::Error::Status(code, answer)) => {
            let text = answer.into_string().unwrap_or_default();
            let said = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v["error"]["message"].as_str().or(v["error"].as_str()).map(String::from));
            Err(crate::tr!("sunucu {code} dedi: {}", "the server said {code}: {}", clip(&said.unwrap_or(text), 400)))
        }
        Err(e) => Err(crate::tr!("sunucuya ulaşılamadı: {e}", "the server could not be reached: {e}")),
    }
}

/// One request; watches Stop while waiting. (A local model may think for long.)
fn ask(session: &Session, url: String, key: Option<String>, body: Option<Value>) -> Result<Value, Failure> {
    let (send, answer) = channel();
    std::thread::spawn(move || send.send(request(&url, key, body, Duration::from_secs(1200))));
    loop {
        match answer.recv_timeout(Duration::from_millis(100)) {
            Ok(said) => return said.map_err(Failure::Failed),
            Err(RecvTimeoutError::Timeout) if session.stop.is_set() => return Err(Failure::Stopped),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(Failure::Failed(t("istek yarıda kaldı", "the request broke off").into())),
        }
    }
}

/// The address and the key, if the key may be sent there.
fn place(settings: &Settings) -> Result<(String, Option<String>), String> {
    let base = settings.api_url.trim().trim_end_matches('/').to_string();
    if !base.starts_with("http://") && !base.starts_with("https://") {
        return Err(t("API adresi http:// ya da https:// ile başlamalı.", "The API address must begin with http:// or https://.").into());
    }
    let key = load_key("api").filter(|k| !k.is_empty());
    if key.is_some() && base.starts_with("http://") && !local(&base) {
        return Err(t(
            "Anahtar, şifresiz (http) bir adrese gönderilmez: https kullan ya da anahtarı sil.",
            "The key is not sent to an unencrypted (http) address: use https or delete the key.",
        )
        .into());
    }
    Ok((base, key))
}

/// The server's own list of models.
pub fn models(settings: &Settings) -> Result<Value, String> {
    let (base, key) = place(settings)?;
    request(&format!("{base}/models"), key, None, Duration::from_secs(20))
}

pub fn run(settings: &Settings, talk: &[Turn], session: &Arc<Session>, said: &mut String) -> Result<(), Failure> {
    let (base, key) = place(settings).map_err(Failure::Failed)?;
    let mut model = settings.models.get("api").map(|m| m.trim().to_string()).unwrap_or_default();
    if model.is_empty() {
        let list = ask(session, format!("{base}/models"), key.clone(), None)?;
        model = list["data"][0]["id"].as_str().unwrap_or("").to_string();
        if model.is_empty() {
            return Err(Failure::Failed(
                t("Sunucuda model yok: ayarlardan bir model adı yaz.", "The server has no model: write a model name in Settings.").into(),
            ));
        }
    }
    (session.sink)(Event::Model(model.clone()));
    let offered: Vec<Value> = tools::all()
        .into_iter()
        .filter(|_| !settings.judging)
        .filter(|t| settings.api_images || (t["name"] != "screenshot" && t["name"] != "zoom"))
        .map(|t| json!({"type": "function", "function": {"name": t["name"], "description": t["description"], "parameters": t["inputSchema"]}}))
        .collect();
    let blind = if settings.api_images || settings.judging {
        ""
    } else {
        "\n- You cannot see pictures here, so there is no screenshot tool: use read_ui, click_element, set_text, press_keys and run_powershell."
    };
    let mut messages = vec![json!({"role": "system", "content": format!("{}{blind}", rules(settings))})];
    messages.extend(conversation(talk));

    for _ in 0..STEPS {
        let mut body = json!({"model": model, "messages": messages, "stream": false});
        if !offered.is_empty() {
            body["tools"] = json!(offered);
        }
        let answer = ask(session, format!("{base}/chat/completions"), key.clone(), Some(body))?;
        let message = answer["choices"][0]["message"].clone();
        if !message.is_object() {
            return Err(Failure::Failed(t("sunucu boş bir cevap verdi", "the server gave an empty answer").into()));
        }
        let text = message["content"].as_str().unwrap_or("").trim().to_string();
        if !text.is_empty() {
            let shown = if said.is_empty() { text.clone() } else { format!("\n\n{text}") };
            said.push_str(&shown);
            (session.sink)(Event::Text(shown));
        }
        let calls = message["tool_calls"].as_array().cloned().unwrap_or_default();
        if calls.is_empty() {
            return Ok(());
        }
        messages.push(json!({"role": "assistant", "content": message["content"], "tool_calls": calls}));
        let mut pictures = vec![];
        for call in &calls {
            let args = match &call["function"]["arguments"] {
                Value::String(text) => serde_json::from_str(text).unwrap_or(json!({})),
                other => other.clone(),
            };
            let reply = session.call(call["function"]["name"].as_str().unwrap_or(""), args);
            if session.stop.is_set() {
                return Err(Failure::Stopped);
            }
            let text = if reply.ok { reply.text } else { format!("error: {}", reply.text) };
            messages.push(json!({"role": "tool", "tool_call_id": call["id"], "content": text}));
            if let Some(shot) = reply.picture {
                let data = base64::engine::general_purpose::STANDARD.encode(&shot.jpeg);
                pictures.push(json!({"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{data}")}}));
            }
        }
        if !pictures.is_empty() {
            // Old screenshots are no longer true and take up room: only the last ones stay.
            for old in messages.iter_mut().filter(|m| m["role"] == "user" && m["content"].is_array()) {
                old["content"] = json!("(an earlier screenshot, no longer kept)");
            }
            pictures.insert(0, json!({"type": "text", "text": "The screenshot you asked for (from the tool, not from the user):"}));
            messages.push(json!({"role": "user", "content": pictures}));
        }
    }
    Err(Failure::Failed(crate::tr!("{STEPS} adımda bitmedi, durduruldu", "not finished in {STEPS} steps, so it was stopped")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn local_is_this_computer_only() {
        assert!(super::local("http://127.0.0.1:11434/v1") && super::local("http://localhost/v1") && super::local("http://[::1]:80/"));
        assert!(
            !super::local("http://127.0.0.1.evil.com/v1")
                && !super::local("http://localhost@evil.com/")
                && !super::local("http://10.0.0.2/v1")
        );
    }
}
