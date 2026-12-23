//! Chat history: one file per chat. Screenshots and typed text are not kept.

use crate::engines::Turn;
use crate::store;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Older ones than this are deleted as new ones are added.
const MOST: usize = 300;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Entry {
    You { text: String },
    Says { text: String },
    Step { line: String, ok: bool, risk: String, result: String },
    Note { text: String, bad: bool },
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub at: i64,
    pub entries: Vec<Entry>,
    /// The form sent to the model, so that the chat goes on where it was.
    pub talk: Vec<Turn>,
}

/// The row seen in the sidebar.
#[derive(Clone)]
pub struct Head {
    pub id: String,
    pub title: String,
    pub at: i64,
}

fn folder() -> PathBuf {
    store::folder("APPDATA").join("chats")
}

/// Only ids we gave ourselves become file names.
fn file(id: &str) -> Option<PathBuf> {
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_digit() || c == '-')).then(|| folder().join(format!("{id}.json")))
}

pub fn new_id() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S-%3f").to_string()
}

pub fn title_of(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    let short: String = line.chars().take(60).collect();
    if short.len() < line.len() {
        format!("{}…", short.trim_end())
    } else {
        short
    }
}

pub fn save(chat: &Chat) -> Result<(), String> {
    let file = file(&chat.id).ok_or("no id")?;
    let fresh = !file.exists();
    store::write_whole(&file, &serde_json::to_string(chat).unwrap())?;
    if fresh {
        for old in list().into_iter().skip(MOST) {
            forget(&old.id);
        }
    }
    Ok(())
}

pub fn open(id: &str) -> Option<Chat> {
    serde_json::from_str(&std::fs::read_to_string(file(id)?).ok()?).ok()
}

pub fn forget(id: &str) {
    if let Some(file) = file(id) {
        let _ = std::fs::remove_file(file);
    }
}

/// From new to old.
pub fn list() -> Vec<Head> {
    let mut all: Vec<Head> = std::fs::read_dir(folder())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|one| one.path().extension().is_some_and(|e| e == "json"))
        .filter_map(|one| {
            #[derive(Deserialize)]
            struct Top {
                id: String,
                title: String,
                at: i64,
            }
            let top: Top = serde_json::from_str(&std::fs::read_to_string(one.path()).ok()?).ok()?;
            Some(Head { id: top.id, title: top.title, at: top.at })
        })
        .collect();
    all.sort_by_key(|h| std::cmp::Reverse(h.at));
    all
}

/// Typed text may be a password: only its length stays in the saved line.
pub fn without_typed(tool: &str, line: &str) -> String {
    if !matches!(tool, "type_text" | "set_text" | "web_type") && !(tool == "press_keys" && line.contains("): ")) {
        return line.into();
    }
    let (head, typed) = line.split_once(": ").unwrap_or((line, ""));
    crate::tr!("{head}: ({} karakter)", "{head}: ({} characters)", typed.chars().count())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_text_is_not_kept() {
        let kept = without_typed("web_type", "In the page, write in “Name”: a secret");
        assert!(!kept.contains("secret") && kept.contains("Name") && kept.contains('8'), "{kept}");
        assert!(!without_typed("press_keys", "Keys and text (f2): a secret").contains("secret"));
        assert_eq!(without_typed("press_keys", "Keys: ctrl+s"), "Keys: ctrl+s");
        assert_eq!(without_typed("open", "Open: notepad"), "Open: notepad");
        assert!(file("../../x").is_none() && file("20261223-090000-123").is_some());
    }
}
