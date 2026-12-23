//! Decides whether a tool call is allowed.
//! The decision is always made here, in Kovan's own process, never on the model's side.

use crate::lang::t;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
pub enum Mode {
    /// Every step except looking is asked.
    AskAll,
    /// Only risky steps are asked.
    #[default]
    Balanced,
    /// Nothing is asked except destructive commands.
    FullAuto,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::AskAll, Mode::Balanced, Mode::FullAuto];
    pub fn label(self) -> &'static str {
        match self {
            Mode::AskAll => t("Her adımı sor", "Ask every step"),
            Mode::Balanced => t("Dengeli", "Balanced"),
            Mode::FullAuto => t("Tam otomatik", "Full auto"),
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Mode::AskAll => t("Ekrana bakmak dışında her adım senden onay ister.", "Every step but looking at the screen asks you first."),
            Mode::Balanced => t(
                "Tıklama ve yazma serbest; komut, dosya yazma, silme, gönderme ve satın alma sorulur.",
                "Clicking and typing are free; commands, writing files, deleting, sending and buying are asked.",
            ),
            Mode::FullAuto => t(
                "Hiçbir şey sormaz. Yalnız disk silme gibi yıkıcı komutlar sorulur.",
                "Asks nothing. Only destructive commands, such as wiping a disk, are asked.",
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Allow,
    /// Why it is asked; `always`: asked in full automatic too, "always allow" is not offered.
    Ask {
        why: String,
        always: bool,
    },
}

/// What is learned from Windows, before deciding, about the place a call touches.
#[derive(Clone, Debug, Default)]
pub struct Target {
    /// The program of the window to be clicked or typed in, lower case ("notepad.exe").
    pub process: String,
    pub class: String,
    /// The name of the element to be clicked, if known ("Send").
    pub element: String,
}

/// Programs where typed text can run as a command.
const COMMAND_APPS: &[&str] = &[
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "powershell_ise.exe",
    "windowsterminal.exe",
    "openconsole.exe",
    "conhost.exe",
    "wsl.exe",
    "bash.exe",
    "mintty.exe",
    "wezterm-gui.exe",
    "alacritty.exe",
    "regedit.exe",
    "mmc.exe",
    "taskmgr.exe",
    "consent.exe",
    "credentialuibroker.exe",
];

const SCRIPTS: &[&str] = &[
    ".bat", ".cmd", ".ps1", ".psm1", ".vbs", ".vbe", ".js", ".jse", ".wsf", ".hta", ".reg", ".msi", ".msix", ".appx", ".scr", ".com",
    ".cpl", ".msc", ".jar", ".py", ".lnk", ".inf",
];

/// Words on the buttons of things that are hard to undo (matched from the start of a word).
const WEIGHTY: &[&str] = &[
    "sil",
    "kaldır",
    "gönder",
    "yayınla",
    "paylaş",
    "satın al",
    "sipariş",
    "öde",
    "havale",
    "transfer",
    "biçimlendir",
    "sıfırla",
    "abone",
    "delete",
    "remove",
    "uninstall",
    "send",
    "publish",
    "post",
    "share",
    "buy",
    "purchase",
    "order",
    "pay",
    "checkout",
    "format",
    "reset",
    "erase",
    "subscribe",
    "submit",
];

/// Places that hold passwords or keys.
const SECRET_PLACES: &[&str] = &[
    "\\.ssh",
    "/.ssh",
    "\\.aws",
    "\\.azure",
    "\\.gnupg",
    "id_rsa",
    "id_ed25519",
    ".env",
    ".pem",
    ".pfx",
    ".key",
    ".kdbx",
    "login data",
    "cookies",
    "web data",
    "key4.db",
    "logins.json",
    "credential",
    "koloni-keys",
    "secret",
    "auth.json",
    "token",
    "\\microsoft\\protect",
    "\\microsoft\\vault",
    "wallet",
    "password",
    "parola",
    "sifre",
    "şifre",
    ".netrc",
    ".npmrc",
    ".git-credentials",
];

/// Parts of commands that never run without approval; searched in lower case with single spaces.
/// This list is a net, not a wall: it can miss a command that does the same thing another way.
const DESTRUCTIVE: &[&str] = &[
    "format-volume",
    "clear-disk",
    "initialize-disk",
    "remove-partition",
    "diskpart",
    "format c:",
    "format d:",
    "format e:",
    "vssadmin delete",
    "delete shadows",
    "remove-computerrestorepoint",
    "disable-computerrestore",
    "bcdedit",
    "cipher /w",
    "bootrec",
    "reg delete hklm",
    "takeown /f c:\\",
    "set-mppreference",
    "add-mppreference",
    "disable-bitlocker",
    "manage-bde",
    "disable-localuser",
    "remove-localuser",
    "net user ",
    "new-localuser",
    "clear-eventlog",
    "wevtutil cl",
    "netsh advfirewall set",
    "set-netfirewallprofile",
    "-encodedcommand",
    " -enc ",
    "frombase64string",
    "sdelete",
    "clear-recyclebin",
];

pub fn risk_of(tool: &str) -> &'static str {
    match tool {
        "screenshot" | "zoom" | "list_windows" | "read_ui" | "list_processes" | "list_dir" | "read_file" | "read_document" | "wait"
        | "web_read" | "web_human" | "notify" | "read_recipe" | "ask_user" | "clipboard_get" => "looks",
        "run_powershell" | "write_file" | "end_process" | "plan_files" | "undo_files" => "risky",
        _ => "uses",
    }
}

fn text<'a>(args: &'a Value, key: &str) -> &'a str {
    args.get(key).and_then(Value::as_str).unwrap_or("")
}

/// An app of the Start menu in which commands can be run.
pub fn opens_a_console(name: &str, id: &str) -> bool {
    let both = format!("{name} {id}").to_lowercase();
    COMMAND_APPS.iter().any(|app| both.contains(app))
        || ["powershell", "terminal", "command prompt", "komut istemi", "registry", "kayıt defteri", "ubuntu", "debian", "wsl"]
            .iter()
            .any(|word| both.contains(word))
}

/// In mail and chat programs these send what was written.
fn sends_a_message(keys: &str, process: &str) -> bool {
    let keys = keys.to_lowercase().replace(' ', "");
    ["ctrl+enter", "ctrl+return", "control+enter"].contains(&keys.as_str())
        || (keys == "alt+s" && ["outlook.exe", "olk.exe"].contains(&process))
}

const BROWSERS: &[&str] = &["chrome.exe", "msedge.exe", "brave.exe", "firefox.exe", "opera.exe", "vivaldi.exe"];

pub fn is_browser(process: &str) -> bool {
    BROWSERS.contains(&process.to_lowercase().as_str())
}

/// The name of a field where Enter sends what was written to someone.
pub fn message_box(name: &str) -> bool {
    let words = ["mesaj", "message", "yanıt", "reply", "yorum", "comment", "gönderi", "tweet", "sohbet", "chat"];
    lowered(name).iter().any(|name| words.iter().any(|w| name.contains(w)))
}

/// Lowers Turkish letters correctly too ("SİL" -> "sil", "KALDIR" -> "kaldır").
/// A second reading is returned for English "SUBMIT".
fn lowered(text: &str) -> [String; 2] {
    let turkish: String = text
        .chars()
        .flat_map(|c| match c {
            'I' => vec!['ı'],
            'İ' => vec!['i'],
            other => other.to_lowercase().collect(),
        })
        .collect();
    [turkish, text.replace('İ', "i").to_lowercase()]
}

pub fn weighty(name: &str) -> bool {
    lowered(name).iter().any(|name| {
        WEIGHTY.iter().any(|word| {
            name.match_indices(word).any(|(at, _)| {
                let starts = !name[..at].chars().next_back().is_some_and(char::is_alphanumeric);
                // Short stems are risky only as whole words: "sil" (delete), but not "silver".
                let after = name[at + word.len()..].chars().next();
                let ends = !after.is_some_and(char::is_alphanumeric);
                starts && (ends || word.chars().count() > 5)
            })
        })
    })
}

pub fn secret_place(path: &str) -> bool {
    let path = path.to_lowercase();
    SECRET_PLACES.iter().any(|part| path.contains(part))
}

pub fn destructive(command: &str) -> bool {
    let line = command.to_lowercase().replace(['`', '^'], "");
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if DESTRUCTIVE.iter().any(|part| line.contains(part)) {
        return true;
    }
    // Wiping the root of a drive, Windows or the user's folder.
    let deletes = ["remove-item", "rmdir", "rd ", "del ", "erase ", "rm ", "ri "].iter().any(|verb| line.contains(verb));
    let wide = line.contains("-recurse") || line.contains("/s") || line.contains(" -r");
    let roots = ["c:\\windows", "c:\\users", "c:\\program", "$env:userprofile", "$home", "~", "$env:systemroot"];
    let bare_root = line.split([' ', '"', '\'', ';', '|', '&', '(', ')']).any(|word| {
        let word = word.trim_end_matches(['*', '\\', '/', '.']);
        word.len() == 2 && word.ends_with(':')
    });
    deletes && wide && (bare_root || roots.iter().any(|root| line.contains(root)))
}

/// Key combinations that open a command window.
fn opens_commands(keys: &str) -> bool {
    let keys = keys.to_lowercase().replace(' ', "");
    ["win+r", "win+x", "ctrl+shift+esc"].iter().any(|one| keys == *one)
}

pub fn runs_what_is_typed(target: &Target) -> bool {
    COMMAND_APPS.contains(&target.process.as_str())
        // The "Run" box: a dialog of Explorer.
        || (target.process == "explorer.exe" && target.class == "#32770")
}

/// What a call would run as a command, by whichever way; empty if it runs none.
fn command_of(tool: &str, args: &Value, target: &Target) -> String {
    let web = text(args, "target").trim().to_lowercase().starts_with("http");
    match tool {
        "run_powershell" => text(args, "command").into(),
        "open" if !web => format!("{} {}", text(args, "target"), text(args, "arguments")),
        "type_text" | "set_text" | "press_keys" if runs_what_is_typed(target) || opens_commands(text(args, "keys")) => {
            format!("{} {}", text(args, "text"), text(args, "then_type"))
        }
        _ => String::new(),
    }
}

pub fn judge(mode: Mode, tool: &str, args: &Value, target: &Target) -> Verdict {
    let ask = |why: &str| Verdict::Ask { why: why.into(), always: false };
    let always = |why: &str| Verdict::Ask { why: why.into(), always: true };

    if destructive(&command_of(tool, args, target)) {
        return always(t(
            "Bu komut geri alınamayacak bir şey silebilir ya da güvenliği kapatabilir.",
            "This command may delete something for good or switch off security.",
        ));
    }
    // Setting up something that runs by itself is always asked: a page's trick must not become permanent.
    if tool == "save_recipe" {
        return always(t("Sonradan yeniden çalışacak bir tarif kaydedecek.", "It will save a recipe that can run again later."));
    }
    if tool == "lookout" && text(args, "then") != "tell" {
        return always(t("Sen yokken kendiliğinden bir şey yapacak.", "It will do something by itself while you are away."));
    }
    if tool == "wait" && mode != Mode::FullAuto && secret_place(text(args, "follow")) {
        return ask(t(
            "Bu yolda parola ya da anahtar olabilir; okunan her şey modele gider.",
            "There may be passwords or keys in this place; what is read goes to the model.",
        ));
    }
    // (web_fill, fill_form and plan_files ask with a card of their own.)
    if mode == Mode::FullAuto
        || tool == "web_fill"
        || tool == "fill_form"
        || tool == "plan_files"
        || tool == "web_human"
        || tool == "ask_user"
        || tool == "wait"
    {
        return Verdict::Allow;
    }
    let looks = risk_of(tool) == "looks";
    match tool {
        "read_file" | "read_document" | "list_dir" if secret_place(text(args, "path")) => {
            return ask(t(
                "Bu yolda parola ya da anahtar olabilir; okunan her şey modele gider.",
                "There may be passwords or keys in this place; what is read goes to the model.",
            ));
        }
        "clipboard_get" => {
            return ask(t(
                "Panoda parola olabilir; okunan her şey modele gider.",
                "The clipboard may hold a password; what is read goes to the model.",
            ))
        }
        _ if looks => return Verdict::Allow,
        "run_powershell" => return ask(t("Bilgisayarında komut çalıştıracak.", "It will run a command on your computer.")),
        "undo_files" => return ask(t("Son dosya işini geri alacak.", "It will undo the last work on files.")),
        "write_file" => return ask(t("Bir dosyayı yazacak ya da değiştirecek.", "It will write or change a file.")),
        "end_process" => {
            return ask(t(
                "Bir programı zorla kapatacak; kaydedilmemiş iş gider.",
                "It will force a program to close; unsaved work is lost.",
            ))
        }
        _ => {}
    }
    if mode == Mode::AskAll {
        return ask(t("Her adımı sormamı istedin.", "You asked me to ask at every step."));
    }
    match tool {
        "window" if text(args, "action") == "close" => ask(t("Bir pencereyi kapatacak.", "It will close a window.")),
        "open" => {
            let what = text(args, "target").trim().to_lowercase();
            let web = what.starts_with("http://") || what.starts_with("https://");
            let program = what.rsplit(['\\', '/']).next().unwrap_or("").to_string();
            let named = if program.contains('.') { program.clone() } else { format!("{program}.exe") };
            if !text(args, "arguments").is_empty() {
                ask(t("Bir programı özel parametrelerle açacak.", "It will open a program with special parameters."))
            } else if !web && (COMMAND_APPS.contains(&named.as_str()) || SCRIPTS.iter().any(|end| what.ends_with(end))) {
                ask(t("Komut çalıştırabilen bir şey açacak.", "It will open something that can run commands."))
            } else if !web && what.contains(':') && what.as_bytes().get(1) != Some(&b':') {
                // Addresses that go to another application, such as file:, ms-settings:, search-ms:.
                ask(t("Başka bir uygulamaya özel bir adres açacak.", "It will open an address that belongs to another app."))
            } else if what.starts_with("\\\\") {
                ask(t("Ağdaki bir yeri açacak.", "It will open a place on the network."))
            } else {
                Verdict::Allow
            }
        }
        "web_click" if args["accept_box"] == true => ask(t(
            "Bir düğmeye basacak ve sayfanın onay kutusunu da kabul edecek.",
            "It will press a button and accept the page's confirmation box too.",
        )),
        "web_upload" => ask(t("Bilgisayarındaki bir dosyayı bir web sayfasına verecek.", "It will give a file of yours to a web page.")),
        "web_type" if args["enter"] == true && target.element == "(message)" => {
            ask(t("Bir web sayfasında mesaj gönderecek.", "It will send a message on a web page."))
        }
        "press_keys" | "type_text" if target.element == "(message)" => {
            ask(t("Bir web sayfasında mesaj gönderecek.", "It will send a message on a web page."))
        }
        "press_keys" if sends_a_message(text(args, "keys"), &target.process) => {
            ask(t("Bu tuş yazılanı gönderebilir.", "This key may send what was written."))
        }
        "press_keys" if opens_commands(text(args, "keys")) => {
            ask(t("Komut çalıştırılabilen bir pencere açacak.", "It will open a window where commands can be run."))
        }
        _ if runs_what_is_typed(target) => {
            ask(t("Komut çalıştırılabilen bir pencereyi kullanacak.", "It will use a window where commands can be run."))
        }
        _ if weighty(&target.element) => Verdict::Ask {
            why: crate::tr!("“{}” düğmesine basacak.", "It will press the button “{}”.", target.element),
            always: false,
        },
        _ => Verdict::Allow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(process: &str, element: &str) -> Target {
        Target { process: process.into(), class: String::new(), element: element.into() }
    }
    fn asks(mode: Mode, tool: &str, args: Value, target: Target) -> bool {
        judge(mode, tool, &args, &target) != Verdict::Allow
    }

    #[test]
    fn balanced_lets_ordinary_use_through() {
        for (tool, args) in [
            ("screenshot", json!({})),
            ("click", json!({"x": 1, "y": 2})),
            ("type_text", json!({"text": "merhaba"})),
            ("open", json!({"target": "notepad"})),
            ("open", json!({"target": "https://example.com/a?b=c:d"})),
            ("open", json!({"target": "C:\\Users\\a\\rapor.docx"})),
            ("read_file", json!({"path": "C:\\a\\not.txt"})),
        ] {
            assert!(!asks(Mode::Balanced, tool, args.clone(), at("notepad.exe", "Yeni")), "{tool} {args}");
        }
    }

    #[test]
    fn balanced_asks_for_what_can_hurt() {
        let plain = || at("notepad.exe", "");
        assert!(asks(Mode::Balanced, "run_powershell", json!({"command": "Get-Date"}), plain()));
        assert!(asks(Mode::Balanced, "write_file", json!({"path": "a"}), plain()));
        assert!(asks(Mode::Balanced, "open", json!({"target": "cmd"}), plain()));
        assert!(asks(Mode::Balanced, "open", json!({"target": "C:\\x\\PowerShell.exe"}), plain()));
        assert!(asks(Mode::Balanced, "open", json!({"target": "a.bat"}), plain()));
        assert!(asks(Mode::Balanced, "open", json!({"target": "search-ms:x"}), plain()));
        assert!(asks(Mode::Balanced, "press_keys", json!({"keys": "Win + R"}), plain()));
        assert!(asks(Mode::Balanced, "web_click", json!({"element": 1}), at("", "Satın al")));
        assert!(asks(Mode::Balanced, "web_type", json!({"element": 1, "text": "a", "enter": true}), at("", "(message)")));
        assert!(!asks(Mode::Balanced, "web_type", json!({"element": 1, "text": "a", "enter": true}), at("", "Ara")));
        assert!(asks(Mode::Balanced, "web_upload", json!({"element": 1, "path": "a"}), plain()));
        assert!(asks(Mode::Balanced, "type_text", json!({"text": "dir"}), at("windowsterminal.exe", "")));
        assert!(asks(Mode::Balanced, "read_file", json!({"path": "C:\\p\\.env"}), plain()));
        assert!(asks(Mode::Balanced, "clipboard_get", json!({}), plain()));
        let run = Target { process: "explorer.exe".into(), class: "#32770".into(), element: String::new() };
        assert!(asks(Mode::Balanced, "type_text", json!({"text": "cmd"}), run));
    }

    #[test]
    fn weighty_buttons_in_both_languages() {
        for name in
            ["Sil", "SİL", "Kaldır", "KALDIR", "Gönder (Ctrl+Enter)", "Satın al", "Send", "SUBMIT", "Delete file", "Siparişi tamamla"]
        {
            assert!(weighty(name), "{name}");
        }
        for name in ["Silver", "Yeni", "Kaydet", "Ödev", "Postane", "Paylı", "Aç", "Senden", "Orderly", "Tasilat"] {
            assert!(!weighty(name), "{name}");
        }
    }

    #[test]
    fn enter_in_a_message_box_is_asked() {
        assert!(message_box("Bir mesaj yazın") && message_box("Add a comment…") && !message_box("Ara") && is_browser("chrome.exe"));
        assert!(asks(Mode::Balanced, "press_keys", json!({"keys": "enter"}), at("chrome.exe", "(message)")));
        assert!(!asks(Mode::Balanced, "press_keys", json!({"keys": "enter"}), at("chrome.exe", "")));
        assert!(asks(Mode::Balanced, "press_keys", json!({"keys": "Ctrl + Enter"}), at("olk.exe", "")));
        assert!(asks(Mode::Balanced, "press_keys", json!({"keys": "alt+s"}), at("olk.exe", "")));
        assert!(!asks(Mode::Balanced, "press_keys", json!({"keys": "alt+s"}), at("notepad.exe", "")));
    }

    #[test]
    fn destructive_is_asked_even_in_full_auto() {
        for command in [
            "Remove-Item C:\\ -Recurse -Force",
            "rm -r C:\\*",
            "Remove-Item  \"$env:USERPROFILE\"  -Recurse",
            "Format-Volume -DriveLetter D",
            "vssadmin  delete shadows /all",
            "F`ormat-Volume",
            "cmd /c rd /s /q C:\\Windows",
        ] {
            assert!(asks(Mode::FullAuto, "run_powershell", json!({"command": command}), Target::default()), "{command}");
        }
        for command in ["Get-ChildItem C:\\ -Recurse", "Remove-Item .\\eski.txt", "Remove-Item D:\\proje\\build -Recurse"] {
            assert!(!asks(Mode::FullAuto, "run_powershell", json!({"command": command}), Target::default()), "{command}");
        }
    }

    #[test]
    fn a_destructive_command_is_asked_whichever_way_it_is_run() {
        let wipe = "cmd /c rd /s /q C:\\Windows";
        let run = || Target { process: "explorer.exe".into(), class: "#32770".into(), element: String::new() };
        for (tool, args, target) in [
            ("type_text", json!({"text": wipe}), at("cmd.exe", "")),
            ("type_text", json!({"text": "Format-Volume -DriveLetter D\n"}), at("windowsterminal.exe", "")),
            ("set_text", json!({"element": 1, "text": wipe}), run()),
            ("press_keys", json!({"keys": "ctrl+a", "then_type": wipe}), at("powershell.exe", "")),
            ("press_keys", json!({"keys": "win+r", "then_type": wipe}), at("notepad.exe", "")),
            ("open", json!({"target": "cmd.exe", "arguments": "/c rd /s /q C:\\Windows"}), Target::default()),
            ("open", json!({"target": "diskpart"}), Target::default()),
        ] {
            for mode in Mode::ALL {
                assert!(matches!(judge(mode, tool, &args, &target), Verdict::Ask { always: true, .. }), "{tool} {args}");
            }
        }
        for (tool, args, target) in [
            ("type_text", json!({"text": "git status\n"}), at("cmd.exe", "")),
            ("type_text", json!({"text": wipe}), at("notepad.exe", "")),
            ("open", json!({"target": "cmd.exe"}), Target::default()),
            ("open", json!({"target": "https://example.com/diskpart"}), Target::default()),
        ] {
            assert!(!asks(Mode::FullAuto, tool, args.clone(), target), "{tool} {args}");
        }
    }

    #[test]
    fn ask_all_asks_for_a_click() {
        assert!(asks(Mode::AskAll, "click", json!({"x": 1, "y": 1}), at("notepad.exe", "")));
        assert!(!asks(Mode::AskAll, "screenshot", json!({}), Target::default()));
    }
}
