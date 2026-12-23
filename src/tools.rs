//! The list and schemas of the tools offered to the model.

use crate::lang::t;
use serde_json::{json, Value};

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false
        }
    })
}

/// The tools offered now: without those of Kovan's own browser window where the user's browser is used.
pub fn all() -> Vec<Value> {
    let own = crate::web::USERS.load(std::sync::atomic::Ordering::Relaxed);
    every().into_iter().filter(|t| !own || !t["name"].as_str().unwrap_or("").starts_with("web_")).collect()
}

fn every() -> Vec<Value> {
    let xy = || {
        json!({
            "x": {"type": "number", "description": "x in pixels of the LAST screenshot"},
            "y": {"type": "number", "description": "y in pixels of the LAST screenshot"}
        })
    };
    let with = |mut base: Value, more: Value| {
        let base_map = base.as_object_mut().unwrap();
        for (k, v) in more.as_object().unwrap() {
            base_map.insert(k.clone(), v.clone());
        }
        base
    };
    let element = || json!({"element": {"type": "integer", "description": "the number read_ui gave it"}});
    vec![
        tool("screenshot", "Take a picture of the screen. Coordinates for click, drag and scroll are pixels of the latest picture. Kovan's own window is never in it.",
            json!({"window": {"type": "integer", "description": "id from list_windows, for that window alone; leave out for the whole desktop"}}), &[]),
        tool("zoom", "Look at a part of the last screenshot in the screen's full resolution, to read small text. Coordinates for clicking stay those of the last screenshot, never of this picture. Not available where you cannot see pictures.",
            with(xy(), json!({"to_x": {"type": "number"}, "to_y": {"type": "number"}})), &["x", "y", "to_x", "to_y"]),
        tool("move_mouse", "Move the mouse to a point without clicking, for menus and tips that open on hover.", xy(), &["x", "y"]),
        tool("list_windows", "List the open windows: id, program, title, position, which one is active.", json!({}), &[]),
        tool("read_ui", "List a window's buttons, fields, menus and texts as numbered elements (Windows UI Automation). Prefer this with click_element and set_text over guessing coordinates; use a screenshot where it shows little (games, canvases).",
            json!({"window": {"type": "integer", "description": "id from list_windows; leave out for the active window"}}), &[]),
        tool("click_element", "Click an element of the latest read_ui.",
            with(element(), json!({"button": {"type": "string", "enum": ["left", "right"]}, "double": {"type": "boolean"}})), &["element"]),
        tool("set_text", "Replace the text of a field of the latest read_ui.",
            with(element(), json!({"text": {"type": "string"}})), &["element", "text"]),
        tool("click", "Click at a point of the last screenshot.",
            with(xy(), json!({"button": {"type": "string", "enum": ["left", "right", "middle"]}, "double": {"type": "boolean"}})), &["x", "y"]),
        tool("drag", "Press the left button at one point and release it at another.",
            with(xy(), json!({"to_x": {"type": "number"}, "to_y": {"type": "number"}})), &["x", "y", "to_x", "to_y"]),
        tool("scroll", "Turn the wheel at a point. Positive goes down, negative up; 1 is one notch.",
            with(xy(), json!({"amount": {"type": "integer"}})), &["x", "y", "amount"]),
        tool("type_text", "Type text into the active window, as a keyboard would. A line feed presses Enter.",
            json!({"text": {"type": "string"}}), &["text"]),
        tool("press_keys", "Press one key or a combination in the active window: \"enter\", \"ctrl+s\", \"alt+f4\", \"win+d\", \"volume_up\", \"play_pause\".",
            json!({"keys": {"type": "string"}, "times": {"type": "integer", "minimum": 1, "maximum": 50}, "then_type": {"type": "string", "description": "text to type right after, in the same go; a line feed presses Enter. For a box that closes when it loses the keyboard: \"f2\" in Explorer, then the new name and a line feed"}}), &["keys"]),
        tool("window", "Activate, minimize, maximize, restore, close or move a window.",
            json!({"window": {"type": "integer"}, "action": {"type": "string", "enum": ["activate", "minimize", "maximize", "restore", "close", "move"]},
                   "x": {"type": "integer"}, "y": {"type": "integer"}, "width": {"type": "integer"}, "height": {"type": "integer"}}), &["window", "action"]),
        tool("open", "Open a program, a file, a folder or a web address, as double-clicking or Win+R would.",
            json!({"target": {"type": "string", "description": "e.g. notepad, the name of a Store app as the Start menu shows it, C:\\\\x\\\\a.docx, https://…"}, "arguments": {"type": "string"}}), &["target"]),
        tool("show_files", "Show files or folders to the user: opens their folder in Explorer with them selected.",
            json!({"paths": {"type": "array", "items": {"type": "string"}, "description": "full paths, at most 50"}}), &["paths"]),
        tool("run_powershell", "Run a Windows PowerShell command and return its output. Good for settings, files in bulk, services, network and system facts.",
            json!({"command": {"type": "string"}, "about": {"type": "string", "description": "what it does, in a few plain words in the user's language: they see this while it runs"}, "follow": {"type": "string", "description": "full path of a log file the program writes: its last line is shown to the user while it runs"}, "timeout_seconds": {"type": "integer", "minimum": 1, "maximum": 1800}}), &["command"]),
        tool("list_processes", "List running programs with their process ids.", json!({"name": {"type": "string", "description": "only names containing this"}}), &[]),
        tool("end_process", "End a program by its process id. Unsaved work in it is lost.", json!({"pid": {"type": "integer"}}), &["pid"]),
        tool("list_dir", "List a folder.", json!({"path": {"type": "string"}}), &["path"]),
        tool("read_file", "Read a text file.", json!({"path": {"type": "string"}, "from_line": {"type": "integer"}, "lines": {"type": "integer"}}), &["path"]),
        tool("read_document", "Read a PDF, Word, Excel or text document, or a photo or scan of one. Each line comes with its place, page:line, for fill_form.",
            json!({"path": {"type": "string"}, "page": {"type": "integer", "minimum": 1, "description": "start at this page"}, "picture": {"type": "boolean", "description": "that page as a picture instead, where its text is not enough"}}), &["path"]),
        tool("plan_files", "Move, copy, rename or delete files: THE way to do it for more than two or three files, instead of run_powershell. Kovan works out every single file, shows the user the list to untick or approve, does it, and can undo it. Nothing is overwritten (a taken name gets a number) and deleted files go to the Recycle Bin. Give all of the job in one call.",
            json!({"title": {"type": "string", "description": "the job in a few words, in the user's language"},
                   "actions": {"type": "array", "minItems": 1, "maxItems": 500, "items": {"type": "object", "additionalProperties": false, "required": ["do", "from"], "properties": {
                       "do": {"type": "string", "enum": ["move", "copy", "rename", "delete"]},
                       "from": {"type": "string", "description": "full path of a file or folder, or a pattern for the files of a folder: C:\\x\\*.pdf"},
                       "to": {"type": "string", "description": "move, copy: the folder (it is made if missing) or the full new path. rename: the new name; {name}, {ext}, {n} (1, 2, 3…) and {date} (last change) are filled in for each file"},
                       "find": {"type": "string", "description": "rename: replace this part of each name instead of giving to"}, "replace": {"type": "string"}}}}}), &["title", "actions"]),
        tool("lookout", "Have the computer watch for something by itself and then tell the user, start a job, or shut down: \"tell me when this render is done\", \"shut down when the download ends\", \"say when this number passes 100\". It uses no model while it waits, so use it instead of waiting or looking again and again. For a place on the screen take a screenshot first and give the smallest rectangle that holds what matters (the progress bar, the number alone).",
            with(xy(), json!({"to_x": {"type": "number"}, "to_y": {"type": "number"},
                "name": {"type": "string", "description": "what is waited for, in a few words, in the user's language"},
                "when": {"type": "string", "enum": ["still", "changes", "words_appear", "words_go", "number_above", "number_below", "download_ends", "program_closes"], "description": "still: nothing moves there any more (a render, a progress bar). download_ends: a browser download; for other programs use a place on the screen"},
                "seconds": {"type": "integer", "description": "still: for how long, 45 if left out; longer for slow work"},
                "words": {"type": "string"}, "number": {"type": "number"},
                "folder": {"type": "string", "description": "download_ends: the full path of the downloads folder"},
                "program": {"type": "string", "description": "program_closes: its name, e.g. blender"},
                "then": {"type": "string", "enum": ["tell", "job", "shutdown", "sleep"]},
                "job": {"type": "string", "description": "then=job: the whole job, understandable without this conversation"}})), &["name", "when", "then"]),
        tool("undo_files", "Undo the last plan_files.", json!({}), &[]),
        tool("fill_form", "Fill in a form with what stands in a document. Read the document (read_document) and the form (web_read or read_ui) first, then give ALL the fields of the form in one call, each with the value and the place it stands in the document. Kovan checks every value against the document, shows the user the list with its sources to correct or approve, and writes it. It does not send the form.",
            json!({"document": {"type": "string", "description": "full path"}, "where": {"type": "string", "enum": ["web", "window"], "description": "web: elements of web_read; window: elements of read_ui, or points of the last screenshot"},
                   "fields": {"type": "array", "minItems": 1, "maxItems": 80, "items": {"type": "object", "additionalProperties": false, "required": ["label", "value"], "properties": {
                       "element": {"type": "integer", "description": "the field's number"},
                       "x": {"type": "number", "description": "only where the program gives no elements"}, "y": {"type": "number"},
                       "label": {"type": "string", "description": "the field's name as the form shows it"},
                       "value": {"type": "string", "description": "as this form wants it written (its date and number format); EMPTY where the document does not say it or you are not sure: never guess"},
                       "source": {"type": "string", "description": "page:line where the value stands"},
                       "note": {"type": "string", "description": "for an empty value: in a few words, in the user's language, why"}}}}}), &["document", "where", "fields"]),
        tool("write_file", "Write a text file, replacing what is there.", json!({"path": {"type": "string"}, "content": {"type": "string"}}), &["path", "content"]),
        tool("web_open", "Open a web address in Kovan's own browser window and read the page: its text, and its links, buttons and fields as numbered elements. For anything on the web use the web_ tools, not screenshots. The user signs in to sites in that window once; where a page wants a sign-in, ask the user to do it there.",
            json!({"url": {"type": "string"}, "new_tab": {"type": "boolean"}}), &["url"]),
        tool("web_read", "Read the open web page again.", json!({"from": {"type": "integer", "description": "go on from this character of a long page"}}), &[]),
        tool("web_click", "Click a numbered element of the web page; returns the page as it is then. Numbers are those of the latest reading.",
            json!({"element": {"type": "integer"}, "accept_box": {"type": "boolean", "description": "also accept the confirmation box the page shows; only after seeing what it says"}}), &["element"]),
        tool("web_type", "Replace the text of a field of the web page, or choose an entry of a list. With enter, press Enter after it (search, send).",
            json!({"element": {"type": "integer"}, "text": {"type": "string"}, "enter": {"type": "boolean"}}), &["element", "text"]),
        tool("web_fill", "Have Kovan fill in fields for a password, user name, card or one-time code on the web page, from what the user saved for that site or types in now. You never see the values. Give all the fields of the form at once, the user name field too. It does not submit the form.",
            json!({"elements": {"type": "array", "items": {"type": "integer"}, "minItems": 1, "maxItems": 12}}), &["elements"]),
        tool("web_human", "Hand the page to the user because it checks that a person is there (CAPTCHA, \"I'm not a robot\"), or because of another step only they can do in the browser. Kovan shows them the page and waits; returns the page once they are through. Never try to pass such a check yourself, neither with web_ tools nor by clicking on a screenshot.", json!({}), &[]),
        tool("web_go", "back, forward, reload; or the browser's tabs: tabs (list them), switch, close.",
            json!({"action": {"type": "string", "enum": ["back", "forward", "reload", "tabs", "switch", "close"]}, "tab": {"type": "integer", "description": "the tab's number, for switch and close"}}), &["action"]),
        tool("web_scroll", "Scroll the web page, for pages that load more as they are scrolled; the text of a page is read whole without it. 1 is one screen down.", json!({"pages": {"type": "number"}}), &["pages"]),
        tool("web_upload", "Put a file of this computer into a file field of the web page.", json!({"element": {"type": "integer"}, "path": {"type": "string"}}), &["element", "path"]),
        tool("clipboard_get", "Read the text on the clipboard.", json!({}), &[]),
        tool("clipboard_set", "Put text on the clipboard.", json!({"text": {"type": "string"}}), &["text"]),
        tool("wait", "Wait for something to load, or for a long program to end (pid): it returns as soon as that has ended, with the end of its log (follow), which the user sees live meanwhile. Use this instead of Start-Sleep and of asking again and again.",
            json!({"seconds": {"type": "number", "minimum": 0.1, "maximum": 1500, "description": "at the longest"}, "about": {"type": "string", "description": "what is waited for, in a few words in the user's language"},
                   "pid": {"type": "integer"}, "follow": {"type": "string", "description": "full path of the log file"}}), &["seconds"]),
        tool("read_recipe", "Read a recipe the user saved: what it does and the steps that worked before.", json!({"name": {"type": "string"}}), &["name"]),
        tool("save_recipe", "Save a job as a recipe the user can run again by its name, or at set times. Only when the user asks to save or repeat something. The user confirms it. An existing recipe of that name is replaced.",
            json!({"name": {"type": "string", "description": "short, in the user's language"}, "task": {"type": "string", "description": "the whole job, understandable without this conversation"},
                   "time": {"type": "string", "description": "HH:MM, to run by itself; leave out for none"}, "days": {"type": "array", "items": {"type": "integer", "minimum": 1, "maximum": 7}, "description": "1 Monday … 7 Sunday; leave out for every day"},
                   "file_folder": {"type": "string", "description": "instead of a time: start when a new file arrives in this folder (full path)"}, "file_pattern": {"type": "string", "description": "which files: *.pdf, or a word in the name; leave out for all"},
                   "page_url": {"type": "string", "description": "instead of a time: start when this public page changes"}, "page_words": {"type": "string", "description": "a word or label that stands beside what matters on it, e.g. the word before the price; strongly advised"}, "page_minutes": {"type": "integer", "minimum": 15, "description": "how often to look; 60 if left out"},
                   "program": {"type": "string", "description": "instead of a time: start when this program or window opens"}}), &["name", "task"]),
        tool("notify", "Tell the user something with a Windows notification, for jobs that run while they do something else: a price that fell, a file that was filed. One or two short sentences.", json!({"text": {"type": "string"}}), &["text"]),
        tool("ask_user", "Ask the user a question and wait for the answer. Only where you truly cannot decide.", json!({"question": {"type": "string"}}), &["question"]),
    ]
}

pub fn names() -> Vec<String> {
    all().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
}

/// The trigger `save_recipe` asks for; more than one, or a broken one, is an error.
pub fn trigger_of(args: &Value) -> Result<Option<crate::triggers::Trigger>, String> {
    use crate::triggers::{Trigger, OFTEN};
    let s = |k: &str| args.get(k).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(String::from);
    let mut all = vec![];
    all.extend(s("file_folder").map(|folder| Trigger::File { folder, pattern: s("file_pattern").unwrap_or_default() }));
    all.extend(s("page_url").map(|url| Trigger::Page {
        url,
        words: s("page_words").unwrap_or_default(),
        minutes: args["page_minutes"].as_u64().unwrap_or(60).max(OFTEN as u64) as u32,
    }));
    all.extend(s("program").map(|name| Trigger::Program { name }));
    if all.len() + s("time").iter().count() > 1 {
        return Err("give only one of time, file_folder, page_url and program".into());
    }
    let one = all.pop();
    if let Some(one) = &one {
        one.check()?;
    }
    Ok(one)
}

/// A call described to the user in one line.
pub fn describe(name: &str, args: &Value) -> String {
    let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let n = |k: &str| args.get(k).map(|v| v.to_string()).unwrap_or_default();
    match name {
        "screenshot" => t("Ekrana baktı", "Looked at the screen").into(),
        "zoom" => t("Ekranın bir parçasına yakından baktı", "Looked closely at a part of the screen").into(),
        "move_mouse" => crate::tr!("Fareyi götür: {}, {}", "Move the mouse: {}, {}", n("x"), n("y")),
        "list_windows" => t("Açık pencerelere baktı", "Looked at the open windows").into(),
        "read_ui" => t("Penceredeki öğeleri okudu", "Read what is in the window").into(),
        "click_element" => crate::tr!("Öğeye tıkla: {}", "Click element: {}", n("element")),
        "set_text" => crate::tr!("Alana yaz: {}", "Write in the field: {}", s("text")),
        "click" => crate::tr!("Tıkla: {}, {}", "Click: {}, {}", n("x"), n("y")),
        "drag" => crate::tr!("Sürükle: {}, {} → {}, {}", "Drag: {}, {} → {}, {}", n("x"), n("y"), n("to_x"), n("to_y")),
        "scroll" => crate::tr!("Kaydır: {}", "Scroll: {}", n("amount")),
        "type_text" => crate::tr!("Yaz: {}", "Type: {}", s("text")),
        "press_keys" if !s("then_type").is_empty() => {
            crate::tr!("Tuş ve yazı ({}): {}", "Keys and text ({}): {}", s("keys"), s("then_type"))
        }
        "press_keys" => crate::tr!("Tuş: {}", "Keys: {}", s("keys")),
        "window" => crate::tr!(
            "Pencere: {}",
            "Window: {}",
            match s("action").as_str() {
                "activate" => t("öne getir", "bring to front"),
                "minimize" => t("küçült", "minimize"),
                "maximize" => t("büyüt", "maximize"),
                "restore" => t("geri getir", "restore"),
                "close" => t("kapat", "close"),
                "move" => t("taşı", "move"),
                _ => "?",
            }
        ),
        "open" => crate::tr!("Aç: {} {}", "Open: {} {}", s("target"), s("arguments")).trim_end().into(),
        "show_files" => crate::tr!(
            "Gezginde göster: {}",
            "Show in Explorer: {}",
            args["paths"]
                .as_array()
                .map(|all| all
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|p| p.rsplit(['\\', '/']).next().unwrap_or(p))
                    .collect::<Vec<_>>()
                    .join(", "))
                .unwrap_or_default()
        ),
        "run_powershell" if !s("about").is_empty() => {
            crate::tr!("{}\nKomut: {}", "{}\nCommand: {}", crate::session::clip(&s("about"), 120), s("command"))
        }
        "run_powershell" => crate::tr!("Komut: {}", "Command: {}", s("command")),
        "list_processes" => t("Çalışan programlara baktı", "Looked at the running programs").into(),
        "end_process" => crate::tr!("Programı sonlandır: {}", "End the program: {}", n("pid")),
        "list_dir" => crate::tr!("Klasöre bak: {}", "Look in the folder: {}", s("path")),
        "read_file" => crate::tr!("Dosya oku: {}", "Read the file: {}", s("path")),
        "read_document" => crate::tr!("Belgeyi oku: {}", "Read the document: {}", s("path")),
        "fill_form" => crate::tr!(
            "Formu belgeden doldur: {} ({} alan)",
            "Fill in the form from the document: {} ({} fields)",
            s("document").rsplit(['\\', '/']).next().unwrap_or(""),
            args["fields"].as_array().map_or(0, Vec::len)
        ),
        "plan_files" => crate::tr!("Dosya işi: {}", "Work on files: {}", s("title")),
        "lookout" => crate::tr!(
            "Nöbetçi koy: {} ({} → {})",
            "Set a lookout: {} ({} → {})",
            s("name"),
            s("when"),
            if s("then") == "job" { s("job") } else { s("then") }
        ),
        "undo_files" => t("Son dosya işini geri al", "Undo the last work on files").into(),
        "write_file" => crate::tr!("Dosya yaz: {}", "Write the file: {}", s("path")),
        "web_open" => crate::tr!("Sayfa aç: {}", "Open the page: {}", s("url")),
        "web_read" => t("Sayfayı okudu", "Read the page").into(),
        "web_click" => crate::tr!("Sayfada tıkla: {}", "Click on the page: {}", n("element")),
        "web_type" => crate::tr!("Sayfaya yaz: {}", "Write on the page: {}", s("text")),
        "web_fill" => t("Sayfadaki giriş ya da kart bilgilerini doldur", "Fill in the sign-in or card details on the page").into(),
        "web_human" => t("Robot doğrulamasını sana bıraktı", "Left the robot check to you").into(),
        "web_go" => crate::tr!(
            "Tarayıcı: {}",
            "Browser: {}",
            match s("action").as_str() {
                "back" => t("geri", "back"),
                "forward" => t("ileri", "forward"),
                "reload" => t("yenile", "reload"),
                "tabs" => t("sekmelere bak", "look at the tabs"),
                "switch" => t("sekme değiştir", "switch tabs"),
                "close" => t("sekmeyi kapat", "close the tab"),
                _ => "?",
            }
        ),
        "web_scroll" => t("Sayfayı kaydır", "Scroll the page").into(),
        "web_upload" => crate::tr!("Sayfaya dosya koy: {}", "Put a file on the page: {}", s("path")),
        "clipboard_get" => t("Panoyu oku", "Read the clipboard").into(),
        "clipboard_set" => t("Panoya koy", "Put on the clipboard").into(),
        "wait" if !s("about").is_empty() => crate::tr!("Bekliyor: {}", "Waiting: {}", crate::session::clip(&s("about"), 120)),
        "wait" => crate::tr!("Bekle: {} sn", "Wait: {} s", n("seconds")),
        "read_recipe" => crate::tr!("Tarife baktı: {}", "Looked at the recipe: {}", s("name")),
        "save_recipe" => {
            let time = s("time");
            if let Ok(Some(on)) = trigger_of(args) {
                crate::tr!("Tarif olarak kaydet: {} ({})\n{}", "Save as a recipe: {} ({})\n{}", s("name"), on.text(), s("task"))
            } else if time.is_empty() {
                crate::tr!("Tarif olarak kaydet: {}\n{}", "Save as a recipe: {}\n{}", s("name"), s("task"))
            } else {
                let days: Vec<u8> = args["days"].as_array().into_iter().flatten().filter_map(Value::as_u64).map(|d| d as u8).collect();
                crate::tr!(
                    "Tarif olarak kaydet: {} ({}, {time})\n{}",
                    "Save as a recipe: {} ({}, {time})\n{}",
                    s("name"),
                    crate::recipes::days_text(&days),
                    s("task")
                )
            }
        }
        "notify" => crate::tr!("Haber verdi: {}", "Notified: {}", s("text")),
        "ask_user" => crate::tr!("Soru: {}", "Question: {}", s("question")),
        other => other.into(),
    }
}
