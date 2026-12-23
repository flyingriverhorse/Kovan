//! "Show it how": records by name what the user presses while doing the job once.
//! Keystrokes are not recorded: what is written is read from the field itself, and password fields are never read.

use super::Seen;
use crate::secrets::Card;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Watch {
    over: Arc<AtomicBool>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
    }
}

impl Watch {
    pub fn start(on: impl Fn(Seen) + Send + 'static) -> Watch {
        let over = Arc::new(AtomicBool::new(false));
        let until = over.clone();
        std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(automation) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) else { return };
            let mut eyes = Eyes { automation, on: Box::new(on), typing: None, address: Default::default() };
            eyes.look(&until);
        });
        Watch { over }
    }
}

struct Typing {
    item: Option<IUIAutomationElement>,
    field: String,
    place: String,
    secret: bool,
    text: String,
    keys: usize,
    read: Instant,
}

struct Eyes {
    automation: IUIAutomation,
    on: Box<dyn Fn(Seen)>,
    typing: Option<Typing>,
    /// The title and address of the browser window looked at last.
    address: (String, String),
}

unsafe fn down(code: VIRTUAL_KEY) -> bool {
    GetAsyncKeyState(code.0 as i32) < 0
}

impl Eyes {
    unsafe fn look(&mut self, over: &AtomicBool) {
        let special: Vec<(VIRTUAL_KEY, String)> = [(VK_RETURN, "enter"), (VK_ESCAPE, "esc"), (VK_DELETE, "delete"), (VK_TAB, "tab")]
            .into_iter()
            .map(|(k, n)| (k, n.to_string()))
            .chain((1..=12u16).map(|n| (VIRTUAL_KEY(VK_F1.0 + n - 1), format!("f{n}"))))
            .collect();
        let letters: Vec<VIRTUAL_KEY> = (0x30..=0x39)
            .chain(0x41..=0x5a)
            .chain(0x60..=0x6f)
            .chain(0xba..=0xc0)
            .chain(0xdb..=0xdf)
            .chain([0xe2, 0x20, 0x08])
            .map(VIRTUAL_KEY)
            .collect();
        let mut held: std::collections::HashSet<u16> = Default::default();
        // What was held down at the start (the button in Kovan) does not count.
        let mut button = [down(VK_LBUTTON), down(VK_RBUTTON)];
        let mut pressed: Option<(POINT, String, String)> = None;
        let mut last: Option<(Instant, POINT)> = None;
        while !over.load(Ordering::SeqCst) {
            for (n, code) in [VK_LBUTTON, VK_RBUTTON].into_iter().enumerate() {
                let now = down(code);
                if now == button[n] {
                    continue;
                }
                button[n] = now;
                let mut at = POINT::default();
                let _ = GetCursorPos(&mut at);
                if now {
                    self.end_typing();
                    let Some((what, place)) = self.under(at) else {
                        pressed = None;
                        continue;
                    };
                    let twice = n == 0
                        && last.is_some_and(|(when, p)| {
                            when.elapsed() < Duration::from_millis(GetDoubleClickTime() as u64)
                                && (p.x - at.x).abs() < 5
                                && (p.y - at.y).abs() < 5
                        });
                    last = (n == 0 && !twice).then(|| (Instant::now(), at));
                    pressed = Some((at, what.clone(), place.clone()));
                    (self.on)(if twice {
                        Seen::Double { what, place }
                    } else if n == 1 {
                        Seen::Right { what, place }
                    } else {
                        Seen::Click { what, place }
                    });
                } else if let Some((from, what, _)) = pressed.take() {
                    if n == 0 && ((from.x - at.x).abs() > 14 || (from.y - at.y).abs() > 14) {
                        if let Some((to, place)) = self.under(at) {
                            (self.on)(Seen::Drag { what, to, place });
                        }
                    }
                }
            }
            let (ctrl, alt, shift) = (down(VK_CONTROL), down(VK_MENU), down(VK_SHIFT));
            let win = down(VK_LWIN) || down(VK_RWIN);
            let mut fresh = |code: VIRTUAL_KEY| {
                if down(code) {
                    held.insert(code.0)
                } else {
                    held.remove(&code.0);
                    false
                }
            };
            let struck: Vec<VIRTUAL_KEY> = letters.iter().copied().filter(|k| fresh(*k)).collect();
            let named: Vec<&str> = special.iter().filter(|(k, _)| fresh(*k)).map(|(_, n)| n.as_str()).collect();
            if !struck.is_empty() || !named.is_empty() {
                if self.ours() {
                    self.typing = None;
                } else {
                    // (AltGr = Ctrl+Alt: writing "@" is not a shortcut.)
                    let command = (ctrl != alt) || win;
                    for code in struck {
                        if command {
                            self.end_typing();
                            let c =
                                char::from_u32(code.0 as u32).filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_lowercase().to_string());
                            if let Some(c) = c.or((code.0 == 0x20).then(|| "space".into())) {
                                self.key(&c, ctrl, alt, shift, win);
                            }
                        } else {
                            self.typed();
                        }
                    }
                    for name in named {
                        self.end_typing();
                        self.key(name, ctrl, alt, shift, win);
                    }
                }
            }
            if self.typing.as_ref().is_some_and(|t| t.read.elapsed() > Duration::from_millis(200)) {
                self.read();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.end_typing();
    }

    unsafe fn ours(&self) -> bool {
        super::is_ours(GetForegroundWindow())
    }

    fn key(&self, name: &str, ctrl: bool, alt: bool, shift: bool, win: bool) {
        let mut keys = String::new();
        for (on, part) in [(ctrl, "ctrl+"), (alt, "alt+"), (shift, "shift+"), (win, "win+")] {
            if on {
                keys += part;
            }
        }
        let place = unsafe { self.place(GetForegroundWindow()) };
        (self.on)(Seen::Key { keys: keys + name, place });
    }

    /// The program and title of the window.
    unsafe fn place(&self, window: HWND) -> String {
        let program = super::program_of(window).0;
        format!("{program} “{}”", super::short(&super::title(window), 80))
    }

    /// The element at the point; none if it is Kovan's own window.
    unsafe fn under(&mut self, at: POINT) -> Option<(String, String)> {
        let window = GetAncestor(WindowFromPoint(at), GA_ROOT);
        if super::is_ours(window) {
            return None;
        }
        let mut item = self.automation.ElementFromPoint(at).ok();
        let mut what = String::new();
        if let Ok(walker) = self.automation.ControlViewWalker() {
            for _ in 0..4 {
                let Some(one) = &item else { break };
                let name = one.CurrentName().map(|n| n.to_string()).unwrap_or_default();
                let kind = one.CurrentControlType().map(super::kind_name).unwrap_or("Item");
                if !name.trim().is_empty() {
                    what = format!("“{}” ({kind})", super::short(name.trim(), 100));
                    break;
                }
                item = walker.GetParentElement(one).ok();
            }
        }
        if what.is_empty() {
            let part = super::title(WindowFromPoint(at));
            what = if part.trim().is_empty() { "?".into() } else { format!("“{}”", super::short(&part, 100)) };
        }
        let place = self.place(window);
        self.browser(window);
        Some((what, place))
    }

    /// If another page was opened in the browser its address is recorded (without the part after the question mark).
    unsafe fn browser(&mut self, window: HWND) {
        let program = super::program_of(window).0.to_lowercase();
        if !["chrome.exe", "msedge.exe", "brave.exe", "firefox.exe", "opera.exe"].contains(&program.as_str()) {
            return;
        }
        let title = super::title(window);
        if title == self.address.0 {
            return;
        }
        self.address.0 = title;
        let found = || -> windows::core::Result<String> {
            let root = self.automation.ElementFromHandle(window)?;
            let edits = self.automation.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &windows::Win32::System::Variant::VARIANT::from(UIA_EditControlTypeId.0),
            )?;
            let bar = root.FindFirst(TreeScope_Descendants, &edits)?;
            Ok(bar.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)?.CurrentValue()?.to_string())
        };
        let address = found().unwrap_or_default();
        let address = address.split(['?', '#']).next().unwrap_or("").trim().to_string();
        if address.contains('.') && !address.contains(' ') && address != self.address.1 {
            self.address.1 = address.clone();
            (self.on)(Seen::Page { address });
        }
    }

    unsafe fn typed(&mut self) {
        if self.typing.is_none() {
            let item = self.automation.GetFocusedElement().ok();
            let (field, secret) = match &item {
                Some(one) => (
                    one.CurrentName().map(|n| super::short(&n.to_string(), 80)).unwrap_or_default(),
                    one.CurrentIsPassword().is_ok_and(|p| p.as_bool()),
                ),
                None => Default::default(),
            };
            self.typing = Some(Typing {
                item,
                field,
                place: self.place(GetForegroundWindow()),
                secret,
                text: String::new(),
                keys: 0,
                read: Instant::now(),
            });
        }
        if let Some(typing) = &mut self.typing {
            typing.keys += 1;
        }
    }

    /// The field's text at that moment: read while writing, because Enter may clear it.
    unsafe fn read(&mut self) {
        let Some(typing) = &mut self.typing else { return };
        typing.read = Instant::now();
        if typing.secret {
            return;
        }
        let Some(item) = &typing.item else { return };
        let text = item
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .and_then(|v| v.CurrentValue())
            .map(|t| t.to_string())
            .ok()
            .filter(|t| !t.is_empty())
            .or_else(|| {
                let pattern = item.GetCurrentPattern(UIA_TextPatternId).ok()?.cast::<IUIAutomationTextPattern>().ok()?;
                pattern.DocumentRange().ok()?.GetText(400).ok().map(|t| t.to_string())
            });
        if let Some(text) = text.filter(|t| !t.trim().is_empty()) {
            typing.text = text;
        }
    }

    unsafe fn end_typing(&mut self) {
        self.read();
        let Some(typing) = self.typing.take() else { return };
        let digits: String = typing.text.chars().filter(|c| c.is_ascii_digit()).collect();
        let secret = typing.secret || Card::read("", &digits, "12/40").is_some();
        let text = if secret { None } else { Some(super::short(typing.text.trim(), 300)) };
        (self.on)(Seen::Typed { field: typing.field, text, keys: typing.keys, place: typing.place });
    }
}
