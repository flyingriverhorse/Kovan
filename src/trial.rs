//! Kovan testing itself on real Windows: opens a test window of its own, calls the tools the way a
//! model would and writes the results in a report. It does not touch the user's windows.

use crate::policy::Mode;
use crate::proc::Stop;
use crate::session::{clip, Answer, Event, Reply, Rules, Session, Sink};
use crate::{desktop, engines, proc, store};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const TITLE: &str = "Kovan self-test";

struct Trial {
    lines: Vec<String>,
    good: usize,
    bad: usize,
}

impl Trial {
    fn say(&mut self, line: String) {
        println!("{line}");
        self.lines.push(line);
    }
    fn check(&mut self, name: &str, result: Result<String, String>) -> bool {
        let ok = result.is_ok();
        let (mark, text) = match result {
            Ok(text) => ("OK  ", text),
            Err(text) => ("FAIL", text),
        };
        if ok {
            self.good += 1
        } else {
            self.bad += 1
        }
        let text = clip(&text.replace(['\r', '\n'], " / "), 700);
        self.say(format!("[{mark}] {name}{}{text}", if text.is_empty() { "" } else { ": " }));
        ok
    }
}

fn session(mode: Mode, stop: &Stop, asked: Arc<AtomicUsize>) -> Arc<Session> {
    let rules = Rules::default();
    *rules.mode.lock().unwrap() = mode;
    let sink: Sink = Arc::new(move |event| {
        if let Event::Ask { reply, .. } = event {
            asked.fetch_add(1, Ordering::SeqCst);
            let _ = reply.send(Answer::No);
        }
    });
    Session::start(rules, stop.clone(), sink)
}

fn said(reply: Reply) -> Result<String, String> {
    if reply.ok {
        Ok(reply.text)
    } else {
        Err(reply.text)
    }
}

/// The number and title of the test window (it writes its counters in its title).
fn window(s: &Session) -> Result<(i64, String), String> {
    let list = said(s.call("list_windows", json!({})))?;
    let line = list.lines().find(|l| l.contains(TITLE)).ok_or("the test window is not in the list")?;
    let id = line.split_whitespace().nth(1).and_then(|n| n.parse().ok()).ok_or("its number could not be read")?;
    Ok((id, line.split('"').nth(1).unwrap_or("").to_string()))
}

/// Waits a short while for the expected text to appear in the title.
fn shows(s: &Session, wanted: &str) -> Result<String, String> {
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        let (_, title) = window(s)?;
        if title.contains(wanted) {
            return Ok(String::new());
        }
        if Instant::now() > until {
            return Err(format!("expected “{wanted}”, the window shows: {title}"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The number of an element in the output of read_ui.
fn element(ui: &str, parts: &[&str]) -> Result<i64, String> {
    ui.lines()
        .find(|l| l.starts_with('[') && parts.iter().all(|p| l.contains(p)))
        .and_then(|l| l[1..].split(']').next()?.parse().ok())
        .ok_or_else(|| format!("{parts:?} is not among what was read: {}", clip(ui, 900)))
}

/// The centre of a colour in the picture.
fn middle_of(jpeg: &[u8], close: impl Fn([u8; 3]) -> bool) -> Result<(f64, f64), String> {
    let picture = image::load_from_memory(jpeg).map_err(|e| e.to_string())?.to_rgb8();
    let (mut x, mut y, mut n) = (0f64, 0f64, 0f64);
    for (px, py, color) in picture.enumerate_pixels() {
        if close(color.0) {
            x += px as f64;
            y += py as f64;
            n += 1.0;
        }
    }
    if n < 100.0 {
        return Err("the coloured square was not found in the picture".into());
    }
    Ok((x / n, y / n))
}

fn pink(c: [u8; 3]) -> bool {
    c[0] > 215 && c[1] < 60 && c[2] > 215
}
fn cyan(c: [u8; 3]) -> bool {
    c[0] < 60 && c[1] > 215 && c[2] > 215
}

pub fn run() -> i32 {
    crate::lang::choose("en"); // (the report is in English)
    desktop::prepare_process();
    let mut t = Trial { lines: vec![], good: 0, bad: 0 };
    t.say(format!("Kovan {} self-test, {}", env!("CARGO_PKG_VERSION"), chrono::Local::now().format("%Y-%m-%d %H:%M")));
    println!("Takes about a minute and asks you to say a sentence at the end. Do not touch the mouse or keyboard until it is done. Ctrl+Shift+F9 stops it.\n");
    std::thread::sleep(Duration::from_secs(2));
    let before = desktop::remember_foreground();
    let stop = Stop::default();
    let on_key = stop.clone();
    let key = desktop::stop_key(move || on_key.set());
    t.check("Stop shortcut", key.map(|()| "listening".into()));

    let nobody = Arc::new(AtomicUsize::new(0));
    let s = session(Mode::FullAuto, &stop, nobody);
    commands(&mut t, &s);
    match std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("test-window").spawn()) {
        Ok(mut form) => {
            std::thread::sleep(Duration::from_millis(1500));
            screen(&mut t, &s, &stop);
            documents(&mut t, &s);
            behind(&mut t, &s, before);
            watching(&mut t, &s);
            let _ = form.kill();
            let _ = form.wait();
        }
        Err(e) => drop(t.check("Test window", Err(e.to_string()))),
    }
    light(&mut t);
    many_files(&mut t, &s);
    another_program(&mut t, &s);
    store_app(&mut t, &s, "Store app: Calculator", "Microsoft.WindowsCalculator", 20);
    store_app(&mut t, &s, "Store app: Outlook", "Microsoft.OutlookForWindows", 25);
    web(&mut t, &stop);
    programs(&mut t);

    if stop.is_set() {
        t.say("Stopped: some of the failures above come from that.".into());
    }
    t.say(format!("\nResult: {} OK, {} failed", t.good, t.bad));
    let beside = std::env::current_exe().ok().map(|e| e.with_file_name("test-report.txt"));
    let text = t.lines.join("\r\n");
    let place = beside.filter(|p| std::fs::write(p, &text).is_ok()).or_else(|| {
        let other = store::log_folder().join("test-report.txt");
        std::fs::create_dir_all(other.parent()?).ok()?;
        std::fs::write(&other, &text).ok().map(|()| other)
    });
    match place {
        Some(place) => println!("Report: {}", place.display()),
        None => println!("The report could not be written: copy the lines above."),
    }
    i32::from(t.bad > 0)
}

fn commands(t: &mut Trial, s: &Arc<Session>) {
    let ps = |command: &str, seconds: u64| said(s.call("run_powershell", json!({"command": command, "timeout_seconds": seconds})));
    let expect = |result: Result<String, String>, wanted: &str| match result {
        Ok(text) if text.contains(wanted) => Ok(text),
        Ok(text) | Err(text) => Err(format!("expected “{wanted}”, got: {text}")),
    };
    t.check(
        "PowerShell version",
        expect(ps("'version ' + $PSVersionTable.PSVersion.ToString() + ' / ' + [Environment]::OSVersion.VersionString", 60), "version "),
    );
    t.check("PowerShell: Turkish letters", expect(ps("Write-Output 'ğüşİıöç ĞÜŞÖÇ'", 60), "ğüşİıöç ĞÜŞÖÇ"));
    t.check(
        "PowerShell: quotes and backslashes",
        expect(ps("$a = \"C:\\one two\\\"; Write-Output \"[$a] 'single' `\"double`\"\"", 60), "[C:\\one two\\] 'single' \"double\""),
    );
    t.check(
        "PowerShell: several lines",
        expect(ps("$x = 0\nforeach ($i in 1..4) {\n  $x += $i\n}\nWrite-Output \"total=$x\"", 60), "total=10"),
    );
    t.check("PowerShell: pipeline", expect(ps("(Get-Process | Measure-Object).Count -gt 5", 60), "True"));
    t.check(
        "PowerShell: errors are reported",
        match ps("Get-Item 'C:\\no-such-thing-123'", 60) {
            Err(text) if text.contains("[errors]") => Ok("the error reaches the model".into()),
            Ok(text) | Err(text) => Err(format!("the error was not seen: {text}")),
        },
    );
    let began = Instant::now();
    t.check(
        "PowerShell: time limit",
        match ps("Start-Sleep 40", 3) {
            Err(text) if text.contains("without finishing") && began.elapsed() < Duration::from_secs(15) => {
                Ok(format!("cut off after {:.1} s", began.elapsed().as_secs_f32()))
            }
            Ok(text) | Err(text) => Err(text),
        },
    );
    let halt = Stop::default();
    let later = halt.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        later.set();
    });
    let began = Instant::now();
    // A second program started inside must close too.
    let result = proc::powershell("Write-Output $PID; ping.exe -n 60 127.0.0.1", Duration::from_secs(60), &halt);
    let gone = match &result {
        Err(text) if text.contains("stopped") => match text.lines().find_map(|l| l.trim().parse::<u32>().ok()) {
            Some(parent) => expect(ps(&format!("@(Get-CimInstance Win32_Process -Filter \"ParentProcessId=$({parent})\").Count"), 60), "0")
                .map(|_| format!("after {:.1} s, with its child program", began.elapsed().as_secs_f32())),
            None => Ok("stopped (its child program could not be checked)".into()),
        },
        Ok(text) | Err(text) => Err(text.clone()),
    };
    t.check("PowerShell: Stop", gone);
}

fn screen(t: &mut Trial, s: &Arc<Session>, stop: &Stop) {
    let found = window(s);
    if !t.check("Window list", found.as_ref().map(|(_, title)| title.clone()).map_err(String::clone)) {
        return;
    }
    let id = found.unwrap().0;
    let win = |action: &str, more: Value| {
        let mut args = json!({"window": id, "action": action});
        for (k, v) in more.as_object().into_iter().flatten() {
            args[k] = v.clone();
        }
        said(s.call("window", args))
    };
    t.check(
        "Window: minimize, restore, move",
        win("minimize", json!({}))
            .and_then(|_| win("restore", json!({})))
            .and_then(|_| win("move", json!({"x": 120, "y": 90})))
            .map(|_| String::new()),
    );
    t.check(
        "Window: bring to front",
        win("activate", json!({})).and_then(|text| if text.contains(TITLE) { Ok(String::new()) } else { Err(text) }),
    );

    // --- buttons and fields (UI Automation) ------------------------------------------------------
    let ui = said(s.call("read_ui", json!({"window": id})));
    t.check("Reading buttons and fields", ui.clone().and_then(|ui| if ui.contains("[1]") { Ok(ui) } else { Err(ui) }));
    let ui = ui.unwrap_or_default();
    t.check(
        "Password field is hidden",
        element(&ui, &["password field"]).and_then(|_| {
            if ui.contains("secret-test") {
                Err("the password was read".into())
            } else {
                Ok("its content is not read".into())
            }
        }),
    );
    let edit = ui
        .lines()
        .find(|l| l.starts_with('[') && l.contains("] Edit") && !l.contains("password"))
        .and_then(|l| l[1..].split(']').next()?.parse::<i64>().ok())
        .ok_or("the text field was not found".to_string());
    t.check(
        "Writing in a field (by element)",
        edit.and_then(|n| said(s.call("set_text", json!({"element": n, "text": "Name ğ"})))).and_then(|_| shows(s, "[Name ğ]")),
    );
    t.check(
        "Reading it back",
        said(s.call("read_ui", json!({"window": id}))).and_then(|ui| element(&ui, &["Name ğ"]).map(|_| String::new())),
    );
    let again = said(s.call("read_ui", json!({"window": id}))).unwrap_or_default();
    t.check(
        "Pressing a button (by element)",
        element(&again, &["Button", "\"Save\""])
            .and_then(|n| said(s.call("click_element", json!({"element": n}))))
            .and_then(|_| shows(s, "K1 ")),
    );

    // --- mouse: from the place in the picture ----------------------------------------------------
    let _ = win("activate", json!({}));
    let look = || {
        let shot = s.call("screenshot", json!({"window": id}));
        let picture = shot.picture.as_ref().ok_or(shot.text.clone())?;
        Ok::<_, String>((middle_of(&picture.jpeg, pink)?, middle_of(&picture.jpeg, cyan)?, format!("{}x{}", picture.width, picture.height)))
    };
    let seen = look();
    t.check("Picture of the window", seen.as_ref().map(|(_, _, size)| size.clone()).map_err(String::clone));
    if let Ok(((x, y), (x2, y2), _)) = seen {
        t.check("Mouse click", said(s.call("click", json!({"x": x, "y": y}))).and_then(|_| shows(s, "R1 ")));
        t.check("Double click", said(s.call("click", json!({"x": x, "y": y, "double": true}))).and_then(|_| shows(s, "R3 ")));
        t.check("Drag", said(s.call("drag", json!({"x": x, "y": y, "to_x": x2, "to_y": y2}))).and_then(|_| shows(s, "T1 ")));
        t.check("Scroll", said(s.call("scroll", json!({"x": x, "y": y, "amount": 3}))).and_then(|_| shows(s, "S-3 ")));
    }
    if let Ok(((x, y), _, _)) = look() {
        let near = s.call("zoom", json!({"x": x - 25.0, "y": y - 15.0, "to_x": x + 25.0, "to_y": y + 15.0}));
        let result = near
            .picture
            .as_ref()
            .ok_or(near.text.clone())
            .and_then(|p| middle_of(&p.jpeg, pink).map(|_| format!("{}x{}", p.width, p.height)));
        t.check("Zoom", result);
        t.check("Moving the mouse", said(s.call("move_mouse", json!({"x": x, "y": y}))).map(|_| String::new()));
    }
    // The whole desktop: scaling and several screens are involved as well.
    let whole = s.call("screenshot", json!({}));
    let point = whole
        .picture
        .as_ref()
        .ok_or(whole.text.clone())
        .and_then(|p| middle_of(&p.jpeg, pink).map(|at| (at, format!("{}x{}", p.width, p.height))));
    t.check(
        "Click from the whole desktop",
        point.and_then(|((x, y), size)| {
            let (_, before) = window(s)?;
            said(s.call("click", json!({"x": x, "y": y})))?;
            std::thread::sleep(Duration::from_millis(300));
            let (_, after) = window(s)?;
            if before != after {
                Ok(size)
            } else {
                Err(format!("the click did not land ({size}, {x:.0},{y:.0}): {after}"))
            }
        }),
    );

    // --- keyboard --------------------------------------------------------------------------------
    let field = said(s.call("read_ui", json!({"window": id}))).and_then(|ui| element(&ui, &["Name ğ"]));
    let focus = field.and_then(|n| said(s.call("click_element", json!({"element": n}))));
    t.check("Focusing a field", focus.map(|_| String::new()));
    // (Not Ctrl+A: old kinds of boxes do not know it.)
    let keys = |keys: &str| said(s.call("press_keys", json!({"keys": keys})));
    t.check(
        "Keyboard: home, shift+end, delete",
        keys("home").and_then(|_| keys("shift+end")).and_then(|_| keys("delete")).and_then(|_| shows(s, "[]")),
    );
    t.check(
        "Keyboard: Turkish letters and an emoji",
        said(s.call("type_text", json!({"text": "ğüşİıöç 🙂 2"}))).and_then(|_| shows(s, "[ğüşİıöç 🙂 2]")),
    );

    // --- permissions -----------------------------------------------------------------------------
    let asked = Arc::new(AtomicUsize::new(0));
    let careful = session(Mode::Balanced, stop, asked.clone());
    let refused =
        said(careful.call("read_ui", json!({"window": id}))).and_then(|ui| element(&ui, &["Button", "Delete account"])).and_then(|n| {
            let reply = careful.call("click_element", json!({"element": n}));
            let (_, title) = window(s)?;
            if asked.load(Ordering::SeqCst) == 1 && !reply.ok && title.contains("D0 ") {
                Ok("asked, and not pressed when refused".into())
            } else {
                Err(format!("asked {}, {title}", asked.load(Ordering::SeqCst)))
            }
        });
    t.check("Permission: the “Delete account” button", refused);
    let shot = careful.call("screenshot", json!({"window": id}));
    let coordinate = shot.picture.as_ref().ok_or(shot.text.clone()).and_then(|p| {
        // The same button, this time from the mouse position: Windows must give its name.
        let ((x, y), _) = (middle_of(&p.jpeg, |c| c[0] > 215 && c[1] > 215 && c[2] < 60)?, ());
        let before = asked.load(Ordering::SeqCst);
        let _ = careful.call("click", json!({"x": x + 90.0 * p.width as f64 / 520.0, "y": y}));
        let (_, title) = window(s)?;
        if asked.load(Ordering::SeqCst) > before && title.contains("D0 ") {
            Ok("recognised by position too".into())
        } else {
            Err(format!("not asked: {title}"))
        }
    });
    t.check("Permission: the same button by position", coordinate);
}

/// A PDF of one page with these lines, written by hand.
fn small_pdf(lines: &[&str]) -> Vec<u8> {
    let words: String = lines.iter().map(|l| format!("({l}) Tj 0 -40 Td ")).collect();
    let content = format!("BT /F1 24 Tf 60 700 Td {words}ET");
    let parts = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    ];
    let mut out = "%PDF-1.4\n".to_string();
    let mut places = vec![];
    for (n, part) in parts.iter().enumerate() {
        places.push(out.len());
        out += &format!("{} 0 obj\n{part}\nendobj\n", n + 1);
    }
    let table = out.len();
    out += &format!("xref\n0 {}\n0000000000 65535 f \n", parts.len() + 1);
    places.iter().for_each(|at| out += &format!("{at:010} 00000 n \n"));
    out += &format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n", parts.len() + 1);
    out.into_bytes()
}

/// Typing quickly, reading a document, and filling a field from it.
fn documents(t: &mut Trial, s: &Arc<Session>) {
    let Ok((id, _)) = window(s) else { return };
    let field = || {
        let ui = said(s.call("read_ui", json!({"window": id})))?;
        ui.lines()
            .find(|l| l.starts_with('[') && l.contains("] Edit") && !l.contains("password"))
            .and_then(|l| l[1..].split(']').next()?.parse::<i64>().ok())
            .ok_or("no field".to_string())
    };
    let long = "the quick brown fox jumps over the lazy dog and back again";
    t.check(
        "Keyboard: letters stay in order",
        field()
            .and_then(|n| {
                said(s.call("set_text", json!({"element": n, "text": ""}))).and(said(s.call("click_element", json!({"element": n}))))
            })
            .and_then(|_| said(s.call("type_text", json!({"text": long}))))
            .and_then(|told| if told.contains("BUT THE FIELD") { Err(told) } else { shows(s, long) }),
    );
    let file = std::env::temp_dir().join("kovan-self-test.pdf");
    if let Err(e) = std::fs::write(&file, small_pdf(&["Aurora Energy", "Invoice AUR 187", "Total 1,314.60"])) {
        t.check("Reading a PDF", Err(e.to_string()));
        return;
    }
    let read = said(s.call("read_document", json!({"path": file})));
    t.check("Reading a PDF", read.and_then(|text| if text.contains("1:3 Total 1,314.60") { Ok(String::new()) } else { Err(text) }));
    let seen = desktop::pages::picture(&file, 1).and_then(|page| desktop::pages::recognise(&page)).map(|lines| lines.join(" | "));
    t.check("Reading a scan (Windows' text recognition)", seen.and_then(|text| if text.contains("Aurora") { Ok(text) } else { Err(text) }));
    let fill = field().and_then(|n| {
        let fields = json!([{"element": n, "label": "Total", "value": "1314.60", "source": "1:3"}]);
        said(s.call("fill_form", json!({"document": file, "where": "window", "fields": fields})))
    });
    t.check("Filling a field from the document", fill.and_then(|_| shows(s, "[1314.60]")));
    let _ = std::fs::remove_file(file);
}

/// Working behind: the mouse, the keyboard and the front window must stay with the user.
fn behind(t: &mut Trial, s: &Arc<Session>, front: isize) {
    let Ok((id, _)) = window(s) else { return };
    desktop::back_to(front);
    std::thread::sleep(Duration::from_millis(400));
    let (front, mouse) = (desktop::remember_foreground(), desktop::mouse_at());
    desktop::BEHIND.store(true, Ordering::Relaxed);
    let same = |what: String| {
        let (now, at) = (desktop::remember_foreground(), desktop::mouse_at());
        if now != front {
            Err(format!("{what}, but the front window changed"))
        } else if at != mouse {
            Err(format!("{what}, but the mouse moved from {mouse:?} to {at:?}"))
        } else {
            Ok(what)
        }
    };
    let ui = || said(s.call("read_ui", json!({"window": id})));
    let count = |title: &str| title.split(" K").nth(1).and_then(|r| r.split(' ').next()?.parse::<i32>().ok()).unwrap_or(-1);
    t.check(
        "Behind: pressing a button",
        ui().and_then(|ui| element(&ui, &["Button", "\"Save\""])).and_then(|n| {
            let before = count(&window(s)?.1);
            let told = said(s.call("click_element", json!({"element": n})))?;
            std::thread::sleep(Duration::from_millis(200));
            if count(&window(s)?.1) == before + 1 {
                same(told)
            } else {
                Err(format!("not pressed: {told}"))
            }
        }),
    );
    t.check(
        "Behind: writing in a field",
        ui().and_then(|ui| {
            let edit = ui
                .lines()
                .find(|l| l.starts_with('[') && l.contains("] Edit") && !l.contains("password"))
                .and_then(|l| l[1..].split(']').next()?.parse::<i64>().ok())
                .ok_or("no field")?;
            said(s.call("set_text", json!({"element": edit, "text": "behind ş"})))?;
            shows(s, "[behind ş]").and_then(|_| same(String::new()))
        }),
    );
    let place = desktop::Place { window: Some(id), part: [0, 0, 300, 120] };
    let looked = desktop::look_at(&place).map(|p| format!("{}x{}", p.width(), p.height())).map_err(|(why, _)| why);
    t.check("Lookout: seeing its place", looked);
    let shot = s.call("screenshot", json!({"window": id}));
    t.check(
        "Behind: picture of the window",
        shot.picture.as_ref().ok_or(shot.text.clone()).and_then(|p| middle_of(&p.jpeg, pink).map(|_| format!("{}x{}", p.width, p.height))),
    );
    t.check(
        "Behind: typing in a borrowed moment",
        said(s.call("window", json!({"window": id, "action": "activate"})))
            .and_then(|_| said(s.call("press_keys", json!({"keys": "end"}))))
            .and_then(|_| said(s.call("type_text", json!({"text": "2"}))))
            .and_then(|_| shows(s, "ş2]"))
            .and_then(|_| same(String::new())),
    );
    desktop::BEHIND.store(false, Ordering::Relaxed);
    let _ = s.call("window", json!({"window": id, "action": "activate"}));
}

/// "Show it how": Kovan's own test clicks are watched as if they were the user's.
fn watching(t: &mut Trial, s: &Arc<Session>) {
    let Ok((id, _)) = window(s) else { return };
    let seen: Arc<std::sync::Mutex<Vec<desktop::Seen>>> = Arc::default();
    let kept = seen.clone();
    let watch = desktop::Watch::start(move |one| kept.lock().unwrap().push(one));
    std::thread::sleep(Duration::from_millis(500));
    let ui = said(s.call("read_ui", json!({"window": id}))).unwrap_or_default();
    let line = |test: &dyn Fn(&str) -> bool| {
        ui.lines().find(|l| l.starts_with('[') && test(l)).and_then(|l| l[1..].split(']').next()?.parse::<i64>().ok()).unwrap_or(0)
    };
    let press = |n: i64| drop(s.call("click_element", json!({"element": n})));
    let keys = |k: &str| drop(s.call("press_keys", json!({"keys": k})));
    press(line(&|l| l.contains("] Edit") && !l.contains("password")));
    keys("end");
    ["q", "w"].iter().for_each(|k| keys(k));
    press(line(&|l| l.contains("password field")));
    ["z", "z"].iter().for_each(|k| keys(k));
    press(line(&|l| l.contains("\"Save\"")));
    std::thread::sleep(Duration::from_millis(500));
    drop(watch);
    let all: Vec<String> = seen.lock().unwrap().iter().map(desktop::Seen::line).collect();
    let text = all.join(" | ");
    let steps = seen.lock().unwrap();
    let button = steps.iter().any(|o| matches!(o, desktop::Seen::Click { what, .. } if what.contains("Save")));
    let typed = steps.iter().any(|o| matches!(o, desktop::Seen::Typed { text: Some(text), .. } if text.contains("qw")));
    let secret = steps.iter().any(|o| matches!(o, desktop::Seen::Typed { text: None, .. }));
    t.check("Watching: the button's name", if button { Ok(String::new()) } else { Err(text.clone()) });
    t.check("Watching: what was written", if typed { Ok(String::new()) } else { Err(text.clone()) });
    t.check(
        "Watching: a password is not kept",
        if text.contains("secret-test") {
            Err("the password was read".into())
        } else if secret {
            Ok(String::new())
        } else {
            Err(text)
        },
    );
}

fn light(t: &mut Trial) {
    desktop::glow(desktop::Glow::Work);
    std::thread::sleep(Duration::from_secs(2));
    let shown = desktop::glow_shown();
    desktop::glow(desktop::Glow::Off);
    t.check(
        "Light on the edges of the screen",
        if shown > 0 { Ok(format!("{shown} strips; did you see it?")) } else { Err("nothing was drawn".into()) },
    );
}

/// Only reads a program of the newer kind: File Explorer, in an empty folder of Kovan's own.
/// Many files at once and the way back, and looking at a window for a lookout.
fn many_files(t: &mut Trial, s: &Arc<Session>) {
    let folder = std::env::temp_dir().join(format!("kovan-many-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&folder);
    for name in ["a.txt", "b.txt", "old.log"] {
        let _ = std::fs::write(folder.join(name), name);
    }
    let at = |name: &str| folder.join(name).display().to_string();
    let actions = json!([{"do": "move", "from": at("*.txt"), "to": at("texts")}, {"do": "delete", "from": at("old.log")}]);
    let done = said(s.call("plan_files", json!({"title": "self-test", "actions": actions})));
    let moved = folder.join("texts").join("b.txt").exists() && !folder.join("old.log").exists();
    t.check("Many files: moved, deleted to the Recycle Bin", done.and_then(|told| if moved { Ok(String::new()) } else { Err(told) }));
    let back = said(s.call("undo_files", json!({})));
    let there = folder.join("a.txt").exists() && !folder.join("texts").exists();
    t.check("Many files: undone", back.and_then(|told| if there { Ok(String::new()) } else { Err(told) }));
    let _ = std::fs::remove_dir_all(folder);
}

/// Opens a Store app by its name in the Start menu, reads it and closes it again if it was not open before.
fn store_app(t: &mut Trial, s: &Arc<Session>, what: &str, id: &str, least: usize) {
    let command = format!("(Get-StartApps | Where-Object {{ $_.AppID -like '{id}*' }} | Select-Object -First 1).Name");
    let name = said(s.call("run_powershell", json!({"command": command}))).unwrap_or_default().trim().to_string();
    if name.is_empty() || name.contains("no output") {
        t.say(format!("[ -- ] {what}: not installed"));
        return;
    }
    let ids = || -> Vec<i64> {
        let list = said(s.call("list_windows", json!({}))).unwrap_or_default();
        list.lines().filter_map(|l| l.split_whitespace().nth(1)?.parse().ok()).collect()
    };
    let before = ids();
    let result = said(s.call("open", json!({"target": name}))).and_then(|_| {
        let until = Instant::now() + Duration::from_secs(12);
        let new = loop {
            if let Some(new) = ids().into_iter().find(|i| !before.contains(i)) {
                break new;
            }
            if Instant::now() > until {
                return Err("no new window came (was it open already?)".into());
            }
            std::thread::sleep(Duration::from_millis(400));
        };
        std::thread::sleep(Duration::from_secs(5));
        let ui = said(s.call("read_ui", json!({"window": new})));
        let _ = s.call("window", json!({"window": new, "action": "close"}));
        // (Mail is private: only counts go into the report.)
        let ui = ui?;
        let count = |kind: &str| ui.lines().filter(|l| l.starts_with('[') && l.contains(kind)).count();
        let told = format!("{} elements, {} buttons, {} fields", count("]"), count("] Button"), count("] Edit"));
        if count("]") >= least {
            Ok(told)
        } else {
            Err(format!("too little was read: {told}"))
        }
    });
    t.check(what, result);
}

fn another_program(t: &mut Trial, s: &Arc<Session>) {
    let name = format!("kovan-test-{}", std::process::id());
    let folder = std::env::temp_dir().join(&name);
    if std::fs::create_dir_all(&folder).is_err() {
        return;
    }
    let result = said(s.call("open", json!({"target": folder.to_string_lossy()}))).and_then(|_| {
        let until = Instant::now() + Duration::from_secs(8);
        let id = loop {
            let list = said(s.call("list_windows", json!({})))?;
            if let Some(id) = list.lines().find(|l| l.contains(&name)).and_then(|l| l.split_whitespace().nth(1)?.parse::<i64>().ok()) {
                break id;
            }
            if Instant::now() > until {
                return Err("the folder window did not open".into());
            }
            std::thread::sleep(Duration::from_millis(300));
        };
        std::thread::sleep(Duration::from_secs(1));
        let began = Instant::now();
        let ui = said(s.call("read_ui", json!({"window": id})));
        let took = began.elapsed().as_secs_f32();
        let _ = s.call("window", json!({"window": id, "action": "close"}));
        // (It may contain names of personal folders: only counts go into the report.)
        let ui = ui?;
        let (all, buttons) = (ui.lines().filter(|l| l.starts_with('[')).count(), ui.lines().filter(|l| l.contains("] Button")).count());
        if all > 5 {
            Ok(format!("{all} elements, {buttons} buttons, {took:.1} s"))
        } else {
            Err(format!("only {all} elements were read"))
        }
    });
    t.check("Reading File Explorer", result);
    let file = folder.join("show me ğ.txt");
    let _ = std::fs::write(&file, "x");
    t.check("Showing a file in Explorer", said(s.call("show_files", json!({"paths": [file.to_string_lossy()]}))).map(|_| String::new()));
    if let Ok(list) = said(s.call("list_windows", json!({}))) {
        for id in list.lines().filter(|l| l.contains(&name)).filter_map(|l| l.split_whitespace().nth(1)?.parse::<i64>().ok()) {
            let _ = s.call("window", json!({"window": id, "action": "close"}));
        }
    }
    let _ = std::fs::remove_file(&file);
    let _ = std::fs::remove_dir(&folder);
}

/// Kovan's browser: with a small test page on this computer; the internet is not used.
fn web(t: &mut Trial, stop: &Stop) {
    use std::io::{Read, Write};
    const PAGE: &str = "<!doctype html><meta charset=utf-8><title>Kovan test page</title><h1>Kovan</h1><input placeholder='Your name'><input type=password placeholder=Password><button onclick=\"document.title='pressed '+document.querySelector('input').value\">Say hello</button>";
    let Some(program) = crate::web::browser() else {
        return t.say("[ -- ] Browser: no Chrome, Edge or Brave was found".into());
    };
    let kind = program.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let result = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string()).and_then(|door| {
        let port = door.local_addr().map_err(|e| e.to_string())?.port();
        std::thread::spawn(move || {
            for guest in door.incoming().flatten() {
                let mut guest = guest;
                let _ = guest.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = guest.read(&mut [0u8; 4096]);
                let _ = write!(
                    guest,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PAGE}",
                    PAGE.len()
                );
            }
        });
        let began = Instant::now();
        let page = crate::web::open(&format!("http://127.0.0.1:{port}/"), true, stop)?;
        let opened = began.elapsed().as_secs_f32();
        let number = |page: &str, name: &str| element(page, &[name]).map(|n| n as usize);
        crate::web::write(number(&page, "Your name")?, "Name ğ", false, stop)?;
        if crate::web::about(number(&page, "\"Password\"")?, stop).is_ok() {
            return Err("the password field was not protected".into());
        }
        let began = Instant::now();
        let after = crate::web::click(number(&page, "Say hello")?, false, stop)?;
        let clicked = began.elapsed().as_secs_f32();
        let tabs = crate::web::go("tabs", None, stop)?;
        if let Some(n) = tabs.lines().position(|l| l.contains("(this one)")) {
            let _ = crate::web::go("close", Some(n + 1), stop);
        }
        if after.contains("pressed Name ğ") {
            Ok(format!("{kind}, opened in {opened:.1} s, clicked in {clicked:.1} s"))
        } else {
            Err(after)
        }
    });
    t.check("Browser: read, write, click", result);
}

/// The installed CLIs: only their version is asked, no model is contacted.
fn programs(t: &mut Trial) {
    let settings = store::load();
    voice(t);
    for (id, name) in engines::ENGINES.iter().take(4) {
        match engines::program(&settings, id) {
            None => t.say(format!("[ -- ] {name}: not installed or not found")),
            Some(path) => {
                let kind = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                let version = proc::output(&path, &["--version"], Duration::from_secs(30));
                t.check(name, version.map(|v| format!("{} (.{kind})", v.lines().next().unwrap_or("").trim())));
                match crate::models::list(&settings, id) {
                    Ok(list) if list.is_empty() => t.say(format!("[ -- ] {name}: gives no list of its models")),
                    found => {
                        t.check(
                            &format!("{name}: its models"),
                            found.map(|all| all.iter().map(|m| m.id.as_str()).collect::<Vec<_>>().join(", ")),
                        );
                    }
                }
            }
        }
    }
}

/// Does the voice program start, are a microphone and a speaker found; it says a short sentence.
fn voice(t: &mut Trial) {
    use crate::voice::{Heard, Talker};
    let (send, heard) = std::sync::mpsc::channel();
    let send = std::sync::Mutex::new(send);
    let mut woke = false;
    let result = Talker::start(&store::load().voice, false, Arc::new(move |one| drop(send.lock().unwrap().send(one)))).and_then(|talker| {
        let (began, mut level, mut ready, mut microphones) = (Instant::now(), 0f32, None, 0);
        let (mut switched, mut words) = (String::new(), None);
        let woke = &mut woke;
        while began.elapsed() < Duration::from_secs(60)
            && words.is_none()
            && ready.is_none_or(|at: Instant| at.elapsed() < Duration::from_secs(20))
        {
            match heard.recv_timeout(Duration::from_millis(200)) {
                // (A warning after it has started is not final: it may switch to another microphone.)
                Ok(Heard::State { text, bad: true, .. }) if ready.is_none() => return Err(text),
                Ok(Heard::State { text, bad: true, .. }) => println!("    {text}"),
                Ok(Heard::State { text, .. }) if text.is_empty() && ready.is_none() => {
                    ready = Some(Instant::now());
                    talker.say("Say a sentence now, I am listening.");
                    println!("\n>>> Say a sentence into the microphone now, in Turkish or English (20 seconds) <<<\n");
                }
                Ok(Heard::Level(one)) => level = level.max(one),
                Ok(Heard::Microphones(all)) => microphones = all.len(),
                Ok(Heard::Switched { to, .. }) => {
                    switched = format!(", switched to the microphone “{to}”");
                    ready = Some(Instant::now());
                    talker.say("I found your microphone. Can you say that again?");
                    println!(">>> Microphone found: say your sentence once more <<<");
                }
                Ok(Heard::Said(text)) => words = Some(text),
                Ok(Heard::Closed) => return Err("the voice program closed".into()),
                _ => {}
            }
        }
        let ready = ready.ok_or("it did not open within 60 seconds")?;
        let about =
            format!("ready in {:.1} s, {microphones} microphones, loudest sound {level:.3}{switched}", (ready - began).as_secs_f32());
        if words.is_some() {
            // Then it is put to sleep and must wake only on hearing its name.
            talker.sleep(true);
            println!("\n>>> Now say: Hey Kovan (15 seconds) <<<\n");
            let until = Instant::now() + Duration::from_secs(15);
            while Instant::now() < until && !*woke {
                *woke = matches!(heard.recv_timeout(Duration::from_millis(200)), Ok(Heard::Woke));
            }
        }
        match words {
            Some(words) => Ok(format!("{about}, heard: “{words}”")),
            None => Err(format!("{about}, but no sentence was heard")),
        }
    });
    let heard = result.is_ok();
    t.check("Voice", result);
    if heard {
        t.check("Hey Kovan", if woke { Ok("woke up".into()) } else { Err("it did not wake up".into()) });
    }
}

// --- the test window -----------------------------------------------------------------------------

#[cfg(not(windows))]
pub fn form() -> i32 {
    1
}

#[cfg(windows)]
pub fn form() -> i32 {
    form::show()
}

#[cfg(windows)]
mod form {
    use super::TITLE;
    use std::cell::RefCell;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::UI::WindowsAndMessaging::*;

    #[derive(Default)]
    struct State {
        saved: i32,
        deleted: i32,
        pressed: i32,
        dragged: i32,
        wheel: i32,
        held: bool,
        edit: HWND,
    }
    thread_local!(static STATE: RefCell<State> = RefCell::default());

    const PINK: RECT = RECT { left: 20, top: 170, right: 140, bottom: 250 };
    const CYAN: RECT = RECT { left: 340, top: 170, right: 460, bottom: 250 };
    const YELLOW: RECT = RECT { left: 180, top: 105, right: 210, bottom: 135 };

    fn inside(rect: &RECT, at: LPARAM) -> bool {
        let (x, y) = ((at.0 & 0xffff) as i16 as i32, (at.0 >> 16 & 0xffff) as i16 as i32);
        x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
    }

    unsafe extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        let (mut changed, mut focus) = (true, None);
        STATE.with_borrow_mut(|s| match message {
            WM_COMMAND if w.0 == 10 => s.saved += 1,
            WM_COMMAND if w.0 == 11 => s.deleted += 1,
            WM_COMMAND if w.0 & 0xffff == 20 && (w.0 >> 16) as u32 == EN_CHANGE => {}
            WM_LBUTTONDOWN if inside(&PINK, l) => {
                s.pressed += 1;
                s.held = true;
            }
            WM_LBUTTONUP => {
                if s.held && inside(&CYAN, l) {
                    s.dragged += 1;
                }
                s.held = false;
            }
            WM_MOUSEWHEEL => s.wheel += (w.0 >> 16) as u16 as i16 as i32 / 120,
            WM_SETFOCUS => {
                focus = Some(s.edit);
                changed = false;
            }
            _ => changed = false,
        });
        if let Some(edit) = focus {
            let _ = SetFocus(Some(edit));
        }
        if changed {
            title(window);
            return LRESULT(0);
        }
        match message {
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                for (rect, color) in [(PINK, 0x00ff00ff), (CYAN, 0x00ffff00), (YELLOW, 0x0000ffff)] {
                    let brush = CreateSolidBrush(COLORREF(color));
                    FillRect(dc, &rect, brush);
                    let _ = DeleteObject(brush.into());
                }
                let _ = EndPaint(window, &paint);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(window, message, w, l),
        }
    }

    unsafe fn title(window: HWND) {
        // (No question is put to another window before the borrowed state is released.)
        let edit = STATE.with_borrow(|s| s.edit);
        let mut text = [0u16; 200];
        let count = GetWindowTextW(edit, &mut text);
        let text = crate::desktop::text_in(&text, count);
        let title =
            STATE.with_borrow(|s| format!("{TITLE} K{} D{} R{} T{} S{} [{text}]\0", s.saved, s.deleted, s.pressed, s.dragged, s.wheel));
        let title: Vec<u16> = title.encode_utf16().collect();
        let _ = SetWindowTextW(window, PCWSTR(title.as_ptr()));
    }

    pub fn show() -> i32 {
        crate::desktop::prepare_process();
        unsafe {
            let us: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(hear),
                hInstance: us,
                lpszClassName: w!("KovanSinama"),
                hbrBackground: HBRUSH((COLOR_BTNFACE.0 + 1) as usize as *mut _),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&class);
            let Ok(window) = CreateWindowExW(
                WS_EX_TOPMOST,
                w!("KovanSinama"),
                w!("Kovan self-test"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                100,
                80,
                520,
                330,
                None,
                None,
                Some(us),
                None,
            ) else {
                return 1;
            };
            let part = |class: PCWSTR, text: PCWSTR, style: u32, [x, y, wide, high]: [i32; 4], id: usize| {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    text,
                    WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                    x,
                    y,
                    wide,
                    high,
                    Some(window),
                    Some(HMENU(id as *mut _)),
                    Some(us),
                    None,
                )
                .unwrap_or_default()
            };
            part(w!("STATIC"), w!("Full name"), 0, [20, 22, 90, 22], 1);
            let edit = part(w!("EDIT"), w!(""), WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32, [120, 20, 340, 26], 20);
            part(w!("STATIC"), w!("Password"), 0, [20, 62, 90, 22], 2);
            part(w!("EDIT"), w!("secret-test"), WS_BORDER.0 | WS_TABSTOP.0 | (ES_PASSWORD | ES_AUTOHSCROLL) as u32, [120, 60, 340, 26], 21);
            part(w!("BUTTON"), w!("Save"), WS_TABSTOP.0, [20, 104, 130, 32], 10);
            part(w!("BUTTON"), w!("Delete account"), WS_TABSTOP.0, [220, 104, 150, 32], 11);
            STATE.with_borrow_mut(|s| s.edit = edit);
            title(window);
            let _ = SetForegroundWindow(window);
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        0
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_small_pdf_can_be_read() {
        let file = std::env::temp_dir().join(format!("kovan-small-{}.pdf", std::process::id()));
        std::fs::write(&file, super::small_pdf(&["Aurora Energy", "Total 1,314.60"])).unwrap();
        let text = crate::document::open(&file.display().to_string()).map(|d| d.told(1));
        let _ = std::fs::remove_file(file);
        assert_eq!(text.unwrap(), "1:1 Aurora Energy\n1:2 Total 1,314.60\n");
    }
}
