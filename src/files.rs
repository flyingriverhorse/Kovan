//! Work on many files at once: first worked out in full and shown, then done, and kept so that it can be
//! undone. Nothing is ever overwritten, and what is deleted goes to the Recycle Bin.

use crate::proc::Stop;
use crate::{desktop, store, triggers};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Move,
    Copy,
    Rename,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Op {
    pub kind: Kind,
    pub from: PathBuf,
    /// Empty for a deletion.
    pub to: PathBuf,
    pub size: u64,
    pub folder: bool,
    /// The wanted name was taken: it got a number.
    pub renumbered: bool,
    /// A copy as it was right after it was made: undoing leaves it alone if it is different by then.
    #[serde(default)]
    copied: Option<State>,
}

/// How many files and folders, their size together, and when the newest was changed.
type State = (u64, u64, SystemTime);

/// What was done in one go; written to disk so that it can be undone later too.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Batch {
    pub id: String,
    pub title: String,
    pub ops: Vec<Op>,
    /// Folders made on the way: they go again if they are empty.
    made: Vec<PathBuf>,
}

pub const MOST: usize = 5000;

fn key(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `\\?\C:\Windows` and `\\.\C:\Windows` are C:\Windows too, written past the checks below.
fn is_device(low: &str) -> bool {
    low.starts_with("\\\\?\\") || low.starts_with("\\\\.\\")
}

/// Windows, programs, whole drives and the user's folder itself are not for such work.
fn forbidden(path: &Path) -> bool {
    let low = key(path);
    let low = low.trim_end_matches('\\');
    let parts = path.components().filter(|c| matches!(c, Component::Normal(_))).count();
    let system = [
        "\\windows\\",
        "\\program files\\",
        "\\program files (x86)\\",
        "\\programdata\\",
        "\\$recycle.bin\\",
        "\\system volume information\\",
    ];
    let whole = ["\\users", "\\windows", "\\program files", "\\program files (x86)", "\\programdata"];
    parts == 0
        || is_device(low)
        || (cfg!(windows) && low.contains("\\users\\") && parts <= 2)
        || system.iter().any(|s| low.get(2..).is_some_and(|rest| rest.starts_with(s)))
        || whole.iter().any(|w| low.get(2..) == Some(w))
        || path.components().any(|c| c == Component::ParentDir)
        || !path.is_absolute()
}

fn bad_name(name: &str) -> bool {
    name.trim().is_empty() || name.ends_with(['.', ' ']) || name.chars().any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
}

/// The files an action means: one path, or a pattern in its last part (`C:\x\*.pdf`).
fn sources(from: &str) -> Result<Vec<PathBuf>, String> {
    let path = PathBuf::from(from.trim());
    let last = name_of(&path);
    if !last.contains(['*', '?']) {
        return if path.exists() { Ok(vec![path]) } else { Err(format!("there is no {from}")) };
    }
    let folder = path.parent().ok_or("give the full path")?;
    let mut all: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|e| format!("{}: {e}", folder.display()))?
        .flatten()
        .filter(|one| one.metadata().is_ok_and(|m| m.is_file()))
        .map(|one| one.path())
        .filter(|one| {
            triggers::is_like(&last, &name_of(one)) && !["desktop.ini", "thumbs.db"].contains(&name_of(one).to_lowercase().as_str())
        })
        .collect();
    all.sort_by_key(|p| key(p));
    if all.is_empty() {
        return Err(format!("no file is like {from}"));
    }
    Ok(all)
}

/// `{name}`, `{ext}`, `{n}` and `{date}` in a new name.
fn fill_in(pattern: &str, from: &Path, nth: usize, count: usize) -> String {
    let stem = from.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = from.extension().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let changed = std::fs::metadata(from).and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
    let date = chrono::DateTime::<chrono::Local>::from(changed).format("%Y-%m-%d").to_string();
    let wide = count.to_string().len();
    let name = pattern.replace("{name}", &stem).replace("{n}", &format!("{nth:0wide$}")).replace("{date}", &date).replace("{ext}", &ext);
    name.trim_end_matches('.').into()
}

/// Works out every single step of the wanted actions, without touching anything.
pub fn plan(actions: &[Value]) -> Result<Vec<Op>, String> {
    let (mut ops, mut taken, mut used): (Vec<Op>, HashSet<String>, HashSet<String>) = Default::default();
    for action in actions {
        let get = |k: &str| action[k].as_str().unwrap_or("").trim();
        let kind = match get("do") {
            "move" => Kind::Move,
            "copy" => Kind::Copy,
            "rename" => Kind::Rename,
            "delete" => Kind::Delete,
            other => return Err(format!("do is move, copy, rename or delete, not \"{other}\"")),
        };
        let from = sources(get("from"))?;
        let (count, many) = (from.len(), name_of(Path::new(get("from"))).contains(['*', '?']));
        for (n, from) in from.into_iter().enumerate() {
            if forbidden(&from) {
                return Err(format!("{} belongs to Windows or is a whole folder of the user: not this way", from.display()));
            }
            if kind != Kind::Copy && !used.insert(key(&from)) {
                continue; // (two patterns met on the same file: the first counts)
            }
            let about = std::fs::metadata(&from).map_err(|e| format!("{}: {e}", from.display()))?;
            let mut op = Op { kind, to: PathBuf::new(), size: about.len(), folder: about.is_dir(), renumbered: false, copied: None, from };
            if kind != Kind::Delete {
                op.to = target(&op, get("to"), (get("find"), get("replace")), many, (n + 1, count))?;
                if op.to == op.from {
                    continue;
                }
                let only_case = key(&op.to) == key(&op.from);
                let wanted = op.to.clone();
                let mut number = 2;
                while !only_case && (op.to.exists() || taken.contains(&key(&op.to))) {
                    op.to = numbered(&wanted, number);
                    op.renumbered = true;
                    number += 1;
                }
                taken.insert(key(&op.to));
            }
            ops.push(op);
            if ops.len() > MOST {
                return Err(format!("more than {MOST} files: do it in parts"));
            }
        }
    }
    if ops.is_empty() {
        return Err("nothing would change".into());
    }
    Ok(ops)
}

fn target(op: &Op, to: &str, (find, replace): (&str, &str), many: bool, (nth, count): (usize, usize)) -> Result<PathBuf, String> {
    let name = name_of(&op.from);
    let path = if op.kind == Kind::Rename {
        let new = if !find.is_empty() {
            name.replace(find, replace)
        } else if to.is_empty() {
            return Err("rename needs to (the new name) or find and replace".into());
        } else {
            fill_in(&name_of(Path::new(to)), &op.from, nth, count)
        };
        if bad_name(&new) {
            return Err(format!("\"{new}\" is not a valid name"));
        }
        op.from.with_file_name(new)
    } else {
        if to.is_empty() {
            return Err("to is missing".into());
        }
        let place = PathBuf::from(to);
        let folder = many || to.ends_with(['\\', '/']) || place.is_dir();
        if folder {
            place.join(&name)
        } else {
            place
        }
    };
    if forbidden(&path) || bad_name(&name_of(&path)) {
        return Err(format!("{} cannot be the new place: give a full path with a valid name", path.display()));
    }
    if op.folder && key(&path).starts_with(&(key(&op.from) + "\\")) {
        return Err(format!("{} cannot go inside itself", op.from.display()));
    }
    Ok(path)
}

fn numbered(path: &Path, number: usize) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    match path.extension() {
        Some(ext) => path.with_file_name(format!("{stem} ({number}).{}", ext.to_string_lossy())),
        None => path.with_file_name(format!("{stem} ({number})")),
    }
}

/// Copies to a place where nothing is yet; what fails halfway leaves nothing there.
fn copy_all(from: &Path, to: &Path) -> Result<(), String> {
    copy_tree(from, to).map_err(|e| {
        let _ = if to.is_dir() { std::fs::remove_dir_all(to) } else { std::fs::remove_file(to) };
        e.to_string()
    })
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        return std::fs::copy(from, to).map(|_| ());
    }
    std::fs::create_dir_all(to)?;
    for one in std::fs::read_dir(from)? {
        let one = one?;
        copy_tree(&one.path(), &to.join(one.file_name()))?;
    }
    Ok(())
}

fn state_of(path: &Path) -> std::io::Result<State> {
    let about = std::fs::metadata(path)?;
    let mut all = (1, about.len(), about.modified()?);
    if about.is_dir() {
        for one in std::fs::read_dir(path)? {
            let (count, size, newest) = state_of(&one?.path())?;
            all = (all.0 + count, all.1 + size, all.2.max(newest));
        }
    }
    Ok(all)
}

/// Moves without ever taking the place of another file; to another drive by copying first.
fn carry(from: &Path, to: &Path) -> Result<(), String> {
    if to.exists() && key(from) != key(to) {
        return Err("something with that name is there now".into());
    }
    match std::fs::rename(from, to) {
        // (17: another drive in Windows, 18: elsewhere)
        Err(e) if matches!(e.raw_os_error(), Some(17 | 18)) => {
            copy_all(from, to)?;
            if from.is_dir() { std::fs::remove_dir_all(from) } else { std::fs::remove_file(from) }
                .map_err(|e| format!("copied, but the old one stays: {e}"))
        }
        done => done.map_err(|e| e.to_string()),
    }
}

/// Makes the folders above a path; the new ones are noted.
fn make_way(path: &Path, made: &mut Vec<PathBuf>) -> Result<(), String> {
    let Some(folder) = path.parent().filter(|f| !f.exists()) else { return Ok(()) };
    make_way(folder, made)?;
    std::fs::create_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    made.push(folder.into());
    Ok(())
}

fn shelf() -> PathBuf {
    store::folder("LOCALAPPDATA").join("undo")
}

fn write(batch: &Batch) -> Result<(), String> {
    let text = serde_json::to_string(batch).map_err(|e| e.to_string())?;
    std::fs::write(shelf().join(format!("{}.json", batch.id)), text).map_err(|e| e.to_string())
}

/// The time, as a name no other batch has: its file is made here, so two that start together do not share one.
fn new_id() -> std::io::Result<String> {
    std::fs::create_dir_all(shelf())?;
    loop {
        let id = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f").to_string();
        match std::fs::File::create_new(shelf().join(format!("{id}.json"))) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => std::thread::sleep(std::time::Duration::from_millis(1)),
            made => return made.map(|_| id),
        }
    }
}

/// Does the steps. What could not be done is told with its reason; the rest goes on.
pub fn perform(title: &str, ops: Vec<Op>, stop: &Stop) -> Result<(Batch, Vec<(Op, String)>), String> {
    let id = new_id().map_err(|e| format!("the way back could not be kept, so nothing was done: {e}"))?;
    let mut batch = Batch { id, title: title.into(), ops, made: vec![] };
    // Written before the first step: if the computer goes off in between it can still be undone.
    write(&batch).map_err(|e| format!("the way back could not be kept, so nothing was done: {e}"))?;
    let (mut done, mut failed) = (vec![], vec![]);
    for mut op in std::mem::take(&mut batch.ops) {
        if stop.is_set() {
            failed.push((op, "stopped".into()));
            continue;
        }
        let result = match op.kind {
            Kind::Delete => desktop::recycle(&op.from),
            _ if !op.from.exists() => Err("it is not there any more".into()),
            Kind::Copy if op.to.exists() => Err("something with that name is there now".into()),
            Kind::Copy => make_way(&op.to, &mut batch.made).and_then(|()| copy_all(&op.from, &op.to)),
            _ => make_way(&op.to, &mut batch.made).and_then(|()| carry(&op.from, &op.to)),
        };
        match result {
            Ok(()) => {
                if op.kind == Kind::Copy {
                    op.copied = state_of(&op.to).ok();
                }
                done.push(op)
            }
            Err(why) => failed.push((op, why)),
        }
    }
    batch.ops = done;
    write(&batch)?;
    tidy();
    Ok((batch, failed))
}

/// The newest thirty are kept.
fn tidy() {
    let mut all = kept();
    while all.len() > 30 {
        let _ = std::fs::remove_file(all.remove(0));
    }
}

fn kept() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(shelf())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    all.sort();
    all
}

#[derive(Debug, Default, PartialEq)]
pub struct Undone {
    pub title: String,
    pub back: usize,
    /// Deleted files: they are in the Recycle Bin.
    pub in_bin: usize,
    pub stayed: Vec<String>,
}

/// Takes a batch back, the last one if none is named. What the user changed since then is left alone.
pub fn undo(id: Option<&str>) -> Result<Undone, String> {
    let file = match id {
        Some(id) => kept().into_iter().find(|p| p.file_stem().is_some_and(|s| s.to_string_lossy() == id)),
        None => kept().pop(),
    }
    .ok_or("there is nothing to undo")?;
    let batch: Batch =
        std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))?;
    let mut told = Undone { title: batch.title, ..Default::default() };
    for op in batch.ops.iter().rev() {
        let result = match op.kind {
            Kind::Delete => {
                told.in_bin += 1;
                continue;
            }
            _ if !op.to.exists() => Err("it is not where it was put".to_string()),
            Kind::Copy if op.copied.is_none() || state_of(&op.to).ok() != op.copied => {
                Err("the copy was changed since, or never finished".into())
            }
            Kind::Copy => desktop::recycle(&op.to),
            _ => make_way(&op.from, &mut vec![]).and_then(|()| carry(&op.to, &op.from)),
        };
        match result {
            Ok(()) => told.back += 1,
            Err(why) => told.stayed.push(format!("{}: {why}", op.to.display())),
        }
    }
    for folder in batch.made.iter().rev() {
        let _ = std::fs::remove_dir(folder); // (only if it is empty)
    }
    let _ = std::fs::rename(&file, file.with_extension("undone"));
    store::log("undo", serde_json::json!({"back": told.back, "stayed": told.stayed.len()}));
    Ok(told)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn place(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("kovan-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("in")).unwrap();
        for file in ["a.pdf", "b.pdf", "note.txt"] {
            std::fs::write(folder.join("in").join(file), file).unwrap();
        }
        folder
    }

    #[test]
    fn a_batch_is_planned_done_and_undone() {
        let home = place("batch");
        let path = |p: &str| home.join(p).display().to_string();
        std::fs::create_dir_all(home.join("out")).unwrap();
        std::fs::write(home.join("out/a.pdf"), "another").unwrap();
        let ops = plan(&[
            json!({"do": "move", "from": path("in/*.pdf"), "to": path("out")}),
            json!({"do": "rename", "from": path("in/note.txt"), "to": "{name} {n}.{ext}"}),
            json!({"do": "copy", "from": path("in/note.txt"), "to": path("new/deep/copy.txt")}),
        ])
        .unwrap();
        let names: Vec<String> = ops.iter().map(|o| name_of(&o.to)).collect();
        assert_eq!(names, ["a (2).pdf", "b.pdf", "note 1.txt", "copy.txt"]);
        assert!(ops[0].renumbered && !ops[1].renumbered && home.join("in/a.pdf").exists());
        // The file to be copied was renamed before: that one step is told, the others are done.
        let (batch, failed) = perform("test", ops, &Stop::default()).unwrap();
        assert_eq!((batch.ops.len(), failed.len()), (3, 1));
        assert_eq!(std::fs::read_to_string(home.join("out/a.pdf")).unwrap(), "another");
        assert_eq!(std::fs::read_to_string(home.join("out/a (2).pdf")).unwrap(), "a.pdf");
        let told = undo(Some(&batch.id)).unwrap();
        assert_eq!((told.back, told.stayed.len()), (3, 0));
        assert!(home.join("in/a.pdf").exists() && home.join("in/note.txt").exists() && !home.join("out/b.pdf").exists());
        assert!(undo(Some(&batch.id)).is_err());
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn a_copy_and_its_new_folders_go_away_again() {
        let home = place("copy");
        let path = |p: &str| home.join(p).display().to_string();
        let ops = plan(&[json!({"do": "copy", "from": path("in/note.txt"), "to": path("new/deep/copy.txt")})]).unwrap();
        let (batch, failed) = perform("test", ops, &Stop::default()).unwrap();
        assert!(failed.is_empty() && home.join("new/deep/copy.txt").exists() && home.join("in/note.txt").exists());
        assert_eq!(undo(Some(&batch.id)).unwrap().back, 1);
        assert!(!home.join("new").exists());
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn a_copy_the_user_changed_stays() {
        let home = place("changed");
        let path = |p: &str| home.join(p).display().to_string();
        let ops = plan(&[
            json!({"do": "copy", "from": path("in/note.txt"), "to": path("copy.txt")}),
            json!({"do": "copy", "from": path("in"), "to": path("all")}),
            json!({"do": "copy", "from": path("in"), "to": path("same")}),
        ])
        .unwrap();
        let (batch, failed) = perform("test", ops, &Stop::default()).unwrap();
        assert!(failed.is_empty());
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(home.join("copy.txt"), "NOTE.TXT").unwrap(); // (as long as before)
        std::fs::write(home.join("all/a.pdf"), "A.PDF").unwrap();
        let told = undo(Some(&batch.id)).unwrap();
        assert_eq!((told.back, told.stayed.len()), (1, 2));
        assert!(home.join("copy.txt").exists() && home.join("all/a.pdf").exists() && !home.join("same").exists());
        let _ = std::fs::remove_dir_all(home);
    }

    #[cfg(unix)]
    #[test]
    fn half_a_copy_does_not_stay() {
        let home = place("half");
        let path = |p: &str| home.join(p).display().to_string();
        std::os::unix::fs::symlink(home.join("nowhere"), home.join("in/broken")).unwrap();
        let ops = plan(&[json!({"do": "copy", "from": path("in"), "to": path("all")})]).unwrap();
        let (batch, failed) = perform("test", ops, &Stop::default()).unwrap();
        assert_eq!((batch.ops.len(), failed.len()), (0, 1));
        assert!(!home.join("all").exists() && home.join("in/a.pdf").exists());
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn batches_that_start_together_have_their_own_way_back() {
        let ids: HashSet<String> = std::thread::scope(|scope| {
            let all: Vec<_> = (0..8).map(|_| scope.spawn(|| new_id().unwrap())).collect();
            all.into_iter().map(|one| one.join().unwrap()).collect()
        });
        for id in &ids {
            std::fs::remove_file(shelf().join(format!("{id}.json"))).unwrap();
        }
        assert_eq!(ids.len(), 8);
    }

    #[test]
    fn what_must_not_be_touched_is_refused() {
        for path in ["C:\\Windows\\System32\\x.dll", "C:\\", "relative.txt", "C:\\Program Files\\a\\b.txt", "/a/../b"] {
            assert!(forbidden(Path::new(path)) || !cfg!(windows) && path.starts_with('C'), "{path}");
        }
        for path in ["\\\\?\\C:\\Windows\\x.dll", "\\\\.\\C:\\Windows\\x.dll", "//?/C:/Windows/x.dll"] {
            assert!(is_device(&key(Path::new(path))) && forbidden(Path::new(path)), "{path}");
        }
        assert!(!is_device(&key(Path::new("\\\\server\\share\\a.txt"))));
        assert!(bad_name("a?b") && bad_name("") && bad_name("end.") && !bad_name("Fatura 2026-12.pdf"));
        assert!(plan(&[json!({"do": "burn", "from": "/x"})]).is_err() && plan(&[json!({"do": "delete", "from": "/no/such"})]).is_err());
    }
}
