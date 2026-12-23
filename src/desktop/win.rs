//! Using the computer through Win32 and UI Automation.
//! `Desktop` lives in a single thread: the UI Automation elements and the last screenshot belong to it.

#![allow(non_upper_case_globals)] // (the constant names of UI Automation)

use super::{make_shot, Frame, Shot};
use crate::lang::t;
use crate::policy::Target;
use crate::proc::Stop;
use std::ffi::c_void;
use std::mem::size_of;
use std::time::Duration;
use windows::core::{BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::Credentials::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VT_BSTR;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ILCreateFromPathW, ILFindLastID, ILFree, SHAppBarMessage, SHFileOperationW, SHOpenFolderAndSelectItems, ShellExecuteW, ABE_RIGHT,
    ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE,
    SHFILEOPSTRUCTW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Notepad on Windows 11 mixes up letters that come every 4 ms; every 15 ms they arrive in order (measured).
const BETWEEN_LETTERS: u64 = 15;

fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn failed(what: &str) -> impl FnOnce(windows::core::Error) -> String + '_ {
    move |e| format!("{what}: {}", e.message())
}

struct Element {
    item: IUIAutomationElement,
    name: String,
    window: HWND,
}

#[derive(Default)]
pub struct Desktop {
    pub frame: Option<Frame>,
    automation: Option<IUIAutomation>,
    elements: Vec<Element>,
    /// The window of the last screenshot; when working behind, clicks go to it.
    pictured: Option<HWND>,
    /// When working behind, the window that receives the typing: not the one in front of the user.
    chosen: Option<HWND>,
}

const OURS: &str = "that is Kovan's own window, which you may not use. Activate the window you want first";

impl Desktop {
    pub fn new() -> Self {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let automation = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok();
        Desktop { frame: None, automation, elements: vec![], pictured: None, chosen: None }
    }

    // --- looking ---------------------------------------------------------------------------------

    pub fn screenshot(&mut self, window: Option<i64>) -> Result<Shot, String> {
        let (left, top, width, height) = match window {
            Some(id) => {
                let window = find(id)?;
                if unsafe { IsIconic(window) }.as_bool() {
                    return Err("that window is minimized: restore or activate it first".into());
                }
                let rect = bounds(window);
                let (vx, vy, vw, vh) = virtual_screen();
                let (l, t) = (rect.left.max(vx), rect.top.max(vy));
                let (r, b) = (rect.right.min(vx + vw), rect.bottom.min(vy + vh));
                (l, t, r - l, b - t)
            }
            None => virtual_screen(),
        };
        if width <= 0 || height <= 0 {
            return Err("there is nothing of it on the screen".into());
        }
        // A window behind may be covered: it is asked for its own picture.
        let own = window.filter(|_| super::behind()).and_then(|id| draw_window(find(id).ok()?, left, top, width, height));
        let picture = match own {
            Some(picture) => picture,
            None => grab(left, top, width, height)?,
        };
        self.pictured = window.and_then(|id| find(id).ok());
        let (shot, scale) = make_shot(picture)?;
        self.frame = Some(Frame { left, top, width: shot.width, height: shot.height, scale });
        Ok(shot)
    }

    /// A part of the last screenshot at the screen's own resolution. `frame` does not change.
    pub fn zoom(&mut self, from: (i32, i32), to: (i32, i32)) -> Result<Shot, String> {
        let (left, top) = (from.0.min(to.0), from.1.min(to.1));
        let (width, height) = ((from.0 - to.0).abs(), (from.1 - to.1).abs());
        if width < 8 || height < 8 {
            return Err("that part is too small: give two opposite corners".into());
        }
        make_shot(grab(left, top, width, height)?).map(|(shot, _)| shot)
    }

    pub fn list_windows(&self) -> Result<String, String> {
        let active = unsafe { GetForegroundWindow() };
        let mut lines = vec![];
        for window in windows() {
            let rect = bounds(window);
            let state = if unsafe { IsIconic(window) }.as_bool() {
                "minimized".to_string()
            } else {
                format!("{},{} {}x{}", rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top)
            };
            lines.push(format!(
                "id {}  {}  \"{}\"  {}{}",
                window.0 as isize,
                app_of(window),
                title(window),
                state,
                if window == active { "  active" } else { "" }
            ));
        }
        Ok(if lines.is_empty() { "no window is open".into() } else { lines.join("\n") })
    }

    pub fn read_ui(&mut self, window: Option<i64>, stop: &Stop) -> Result<String, String> {
        let told = self.read_ui_once(window, stop)?;
        let window = self.elements.first().map(|e| e.window);
        if self.elements.len() < 60 && window.is_some_and(shows_a_page) {
            nap(1200);
            return self.read_ui_once(window.map(|w| w.0 as i64), stop);
        }
        Ok(told)
    }

    fn read_ui_once(&mut self, window: Option<i64>, stop: &Stop) -> Result<String, String> {
        let window = match window {
            Some(id) => find(id)?,
            None => unsafe { GetForegroundWindow() },
        };
        if window.is_invalid() {
            return Err("no window is active: name one from list_windows".into());
        }
        if is_ours(window) {
            return Err(OURS.into());
        }
        if unsafe { IsIconic(window) }.as_bool() {
            return Err("that window is minimized, and Store apps sleep then: restore it with the window tool first".into());
        }
        let automation = self.automation.as_ref().ok_or("UI Automation could not be started")?;
        self.elements.clear();
        let most = if shows_a_page(window) { 700 } else { 350 };
        let mut lines = vec![format!("{} \"{}\"", program_of(window).0, title(window))];
        let mut more = 0;
        unsafe {
            let cache = automation.CreateCacheRequest().map_err(failed("UI Automation (cache)"))?;
            for property in [
                UIA_NamePropertyId,
                UIA_LocalizedControlTypePropertyId,
                UIA_ControlTypePropertyId,
                UIA_BoundingRectanglePropertyId,
                UIA_IsEnabledPropertyId,
                UIA_IsPasswordPropertyId,
                UIA_ValueValuePropertyId,
                UIA_IsOffscreenPropertyId,
                UIA_HasKeyboardFocusPropertyId,
            ] {
                let _ = cache.AddProperty(property);
            }
            let root = automation.ElementFromHandle(window).map_err(failed("that window cannot be read"))?;
            let shown = automation.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &false.into()).map_err(failed("UI Automation"))?;
            let control =
                automation.CreatePropertyCondition(UIA_IsControlElementPropertyId, &true.into()).map_err(failed("UI Automation"))?;
            // (If the combined condition cannot be built, invisible ones are dropped below.)
            let both = automation.CreateAndCondition(&shown, &control).unwrap_or(control);
            let found = match root.FindAllBuildCache(TreeScope_Descendants, &both, &cache) {
                Ok(found) => Some(found),
                Err(e) if e.code().is_ok() => None, // no elements at all
                Err(e) => return Err(failed("that window cannot be read")(e)),
            };
            for index in 0..found.as_ref().and_then(|f| f.Length().ok()).unwrap_or(0) {
                if stop.is_set() {
                    return Err("stopped".into());
                }
                let Some(Ok(item)) = found.as_ref().map(|f| f.GetElement(index)) else { continue };
                if item.CachedIsOffscreen().is_ok_and(|o| o.as_bool()) {
                    continue;
                }
                let name = item.CachedName().map(|n| n.to_string()).unwrap_or_default();
                let kind = item.CachedControlType().unwrap_or_default();
                let secret = item.CachedIsPassword().is_ok_and(|p| p.as_bool());
                let value = if secret {
                    String::new()
                } else {
                    item.GetCachedPropertyValue(UIA_ValueValuePropertyId)
                        .ok()
                        .filter(|v| v.vt() == VT_BSTR)
                        .map(|v| v.Anonymous.Anonymous.Anonymous.bstrVal.to_string())
                        .unwrap_or_default()
                };
                let plain = [
                    UIA_PaneControlTypeId,
                    UIA_GroupControlTypeId,
                    UIA_CustomControlTypeId,
                    UIA_ImageControlTypeId,
                    UIA_SeparatorControlTypeId,
                    UIA_ThumbControlTypeId,
                ]
                .contains(&kind);
                if name.trim().is_empty() && value.trim().is_empty() && (plain || kind == UIA_TextControlTypeId) {
                    continue; // only there for layout
                }
                if self.elements.len() >= most {
                    more += 1;
                    continue;
                }
                let place = item.CachedBoundingRectangle().unwrap_or_default();
                let mut line = format!("[{}] {} \"{}\"", self.elements.len() + 1, kind_name(kind), short(&name, 160));
                if !value.trim().is_empty() && value != name {
                    line += &format!(" value=\"{}\"", short(&value, 300));
                }
                if secret {
                    line += " password field";
                }
                if !item.CachedIsEnabled().is_ok_and(|e| e.as_bool()) {
                    line += " disabled";
                }
                if item.CachedHasKeyboardFocus().is_ok_and(|e| e.as_bool()) {
                    line += " focused";
                }
                if kind == UIA_TextControlTypeId {
                    // (nobody needs the position of a text)
                } else {
                    line += &format!(" {}x{}", place.right - place.left, place.bottom - place.top);
                }
                lines.push(line);
                self.elements.push(Element { item, name, window });
            }
        }
        if self.elements.is_empty() {
            lines.push("nothing readable in it: use a screenshot".into());
        }
        if more > 0 {
            lines.push(format!("… and {more} more, not listed"));
        }
        Ok(lines.join("\n"))
    }

    // --- what is about to be touched (for the permission decision) -------------------------------

    pub fn element_name(&self, number: usize) -> Option<String> {
        self.elements.get(number.checked_sub(1)?).map(|e| e.name.clone())
    }

    /// The window and element at the point; without a point the active window.
    pub fn target_at(&self, point: Option<(i32, i32)>) -> Target {
        if super::behind() {
            // The window being worked on, not the one in front.
            let window = if point.is_some() { self.pictured } else { self.chosen };
            if let Some(window) = window {
                let element = point.and_then(|(x, y)| self.element_in(window, x, y)).unwrap_or_default();
                return Target { element, ..target_of(window) };
            }
        }
        let window = match point {
            Some((x, y)) => unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) },
            None => unsafe { GetForegroundWindow() },
        };
        let mut target = target_of(window);
        if let (None, Some(automation)) = (point, &self.automation) {
            // Enter or space presses the focused button.
            if !is_ours(window) {
                if let Ok(item) = unsafe { automation.GetFocusedElement() } {
                    let name = unsafe { item.CurrentName() }.map(|n| short(&n.to_string(), 120)).unwrap_or_default();
                    if unsafe { item.CurrentControlType() }.is_ok_and(|k| k == UIA_ButtonControlTypeId) {
                        target.element = name;
                    } else if crate::policy::is_browser(&target.process) && crate::policy::message_box(&name) {
                        target.element = "(message)".into();
                    }
                }
            }
        }
        if let (Some((x, y)), Some(automation)) = (point, &self.automation) {
            if !is_ours(window) {
                target.element = unsafe { automation.ElementFromPoint(POINT { x, y }) }
                    .and_then(|item| unsafe { item.CurrentName() })
                    .map(|n| short(&n.to_string(), 120))
                    .unwrap_or_default();
            }
        }
        if let (Some((x, y)), true) = (point, target.element.trim().is_empty()) {
            // If UI Automation is silent: the label of a classic button is its own window title.
            let part = unsafe { WindowFromPoint(POINT { x, y }) };
            if part != window && !is_ours(part) {
                target.element = short(&title(part), 120);
            }
        }
        target
    }

    /// The innermost named element of a window at the point, even if the window is covered.
    fn element_in(&self, window: HWND, x: i32, y: i32) -> Option<String> {
        let automation = self.automation.as_ref()?;
        unsafe {
            let every = automation.CreateTrueCondition().ok()?;
            let mut item = automation.ElementFromHandle(window).ok()?;
            let mut name = None;
            for _ in 0..40 {
                let parts = item.FindAll(TreeScope_Children, &every).ok()?;
                let inside = (0..parts.Length().unwrap_or(0))
                    .filter_map(|n| parts.GetElement(n).ok())
                    .find(|one| one.CurrentBoundingRectangle().is_ok_and(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom));
                let Some(one) = inside else { break };
                if let Ok(text) = one.CurrentName() {
                    let text = short(&text.to_string(), 120);
                    if !text.trim().is_empty() {
                        name = Some(text);
                    }
                }
                item = one;
            }
            name
        }
    }

    // --- working behind --------------------------------------------------------------------------

    /// The mouse and keyboard are borrowed for a moment, when the user pauses, with the wanted window.
    /// When the returned value is dropped the user's window and mouse go back to their place.
    fn borrow(&self, window: Option<HWND>, stop: &Stop) -> Result<Option<Borrowed>, String> {
        if !super::behind() {
            return Ok(None);
        }
        let window = window.ok_or(
            "you work behind the user's window: say which window first, with the window tool (activate) or a screenshot of that window",
        )?;
        wait_for_pause(stop)?;
        let mut mouse = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut mouse);
            let held = Borrowed { front: GetForegroundWindow(), mouse };
            if GetForegroundWindow() != window && !activate(window) {
                drop(held);
                return Err("Windows did not let that window take the input: use read_ui with click_element and set_text".into());
            }
            Ok(Some(held))
        }
    }

    pub fn target_of_element(&self, number: usize) -> Target {
        match number.checked_sub(1).and_then(|n| self.elements.get(n)) {
            Some(one) => Target { element: short(&one.name, 120), ..target_of(one.window) },
            None => Target::default(),
        }
    }

    pub fn target_of_window(&self, id: i64) -> Target {
        find(id).map(target_of).unwrap_or_default()
    }

    // --- mouse -----------------------------------------------------------------------------------

    pub fn click_element(&mut self, number: usize, right: bool, double: bool, stop: &Stop) -> Result<String, String> {
        let one = number.checked_sub(1).and_then(|n| self.elements.get(n)).ok_or("there is no such element: call read_ui again")?;
        let (item, name, window) = (one.item.clone(), one.name.clone(), one.window);
        let place = unsafe { item.CurrentBoundingRectangle() }.map_err(|_| "that element is gone: call read_ui again".to_string())?;
        if super::behind() {
            let front = unsafe { GetForegroundWindow() };
            if !right && !double {
                if let Some(result) = self.press_quietly(&item) {
                    result?;
                    nap(150);
                    give_back(front, window);
                    return Ok(format!("pressed [{number}] \"{}\" without the mouse", short(&name, 80)));
                }
            }
            let _held = self.borrow(Some(window), stop)?;
            let (x, y) = ((place.left + place.right) / 2, (place.top + place.bottom) / 2);
            self.click_now(x, y, if right { "right" } else { "left" }, double)?;
            return Ok(format!("clicked [{number}] \"{}\"", short(&name, 80)));
        }
        if unsafe { GetForegroundWindow() } != window && !unsafe { GetForegroundWindow() }.is_invalid() {
            activate(window);
        }
        let (x, y) = ((place.left + place.right) / 2, (place.top + place.bottom) / 2);
        let seen = place.right > place.left && place.bottom > place.top && {
            let top = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
            top == window || (is_ours(top) && step_aside())
        };
        if seen {
            self.click_now(x, y, if right { "right" } else { "left" }, double)?;
            return Ok(format!("clicked [{number}] \"{}\"", short(&name, 80)));
        }
        if right || double {
            return Err("that element cannot be reached with the mouse: scroll to it or uncover it".into());
        }
        // Not visible on the screen: run it through the program itself, without a click.
        self.press_quietly(&item).unwrap_or_else(|| Err("that element is not visible and cannot be pressed: scroll to it".into()))?;
        nap(120);
        Ok(format!("pressed [{number}] \"{}\"", short(&name, 80)))
    }

    /// Presses through the program itself, without touching the mouse. `None` if the element cannot do that.
    fn press_quietly(&self, item: &IUIAutomationElement) -> Option<Result<(), String>> {
        // A button that opens a dialog may not answer until the dialog closes: do not wait long.
        let patient = self.automation.as_ref().and_then(|a| windows::core::Interface::cast::<IUIAutomation2>(a).ok());
        let limit = |ms: u32| {
            if let Some(patient) = &patient {
                let _ = unsafe { patient.SetTransactionTimeout(ms) };
            }
        };
        let before = patient.as_ref().and_then(|p| unsafe { p.TransactionTimeout() }.ok()).unwrap_or(20_000);
        limit(3_000);
        let done = unsafe {
            if let Ok(one) = item.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                Some(one.Invoke())
            } else if let Ok(one) = item.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
                Some(one.Toggle())
            } else if let Ok(one) = item.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
                Some(one.Select())
            } else if let Ok(one) = item.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
                let open = one.CurrentExpandCollapseState().is_ok_and(|s| s == ExpandCollapseState_Expanded);
                Some(if open { one.Collapse() } else { one.Expand() })
            } else {
                None
            }
        };
        limit(before);
        const BUSY: i32 = 0x8013_1505u32 as i32; // UIA_E_TIMEOUT
        done.map(|done| match done {
            Err(e) if e.code().0 == BUSY => Ok(()),
            other => other.map_err(failed("it could not be pressed")),
        })
    }

    pub fn set_text(&mut self, number: usize, text: &str, stop: &Stop) -> Result<String, String> {
        let one = number.checked_sub(1).and_then(|n| self.elements.get(n)).ok_or("there is no such element: call read_ui again")?;
        let (item, window) = (one.item.clone(), one.window);
        if is_ours(window) {
            return Err(OURS.into());
        }
        let done = unsafe {
            item.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .and_then(|value| value.SetValue(&windows::core::BSTR::from(text)))
        };
        if done.is_err() {
            let _held = self.borrow(Some(window), stop)?;
            activate(window);
            unsafe { item.SetFocus() }.map_err(failed("that field cannot be written to"))?;
            nap(80);
            // (Old text boxes do not know Ctrl+A.)
            self.press_now("ctrl+home", 1, stop)?;
            self.press_now("ctrl+shift+end", 1, stop)?;
            return self.type_now(text, stop);
        }
        Ok(format!("[{number}] was given {} characters", text.chars().count()))
    }

    pub fn click(&mut self, x: i32, y: i32, button: &str, double: bool, stop: &Stop) -> Result<String, String> {
        let _held = self.borrow(self.pictured, stop)?;
        self.click_now(x, y, button, double)
    }

    fn click_now(&mut self, x: i32, y: i32, button: &str, double: bool) -> Result<String, String> {
        clear_of_ours(x, y)?;
        let (down, up) = match button {
            "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        };
        move_to(x, y)?;
        nap(40);
        for round in 0..if double { 2 } else { 1 } {
            if round > 0 {
                nap(60);
            }
            send(&[mouse(down, 0)])?;
            nap(25);
            send(&[mouse(up, 0)])?;
        }
        nap(120);
        Ok(format!("clicked at {x},{y} of the screen"))
    }

    pub fn hover(&mut self, x: i32, y: i32) -> Result<String, String> {
        if super::behind() {
            return Err("the mouse is the user's while you work behind their window: use read_ui with click_element".into());
        }
        clear_of_ours(x, y)?;
        move_to(x, y)?;
        nap(500); // let whatever opens, open
        Ok("moved".into())
    }

    pub fn drag(&mut self, from: (i32, i32), to: (i32, i32), stop: &Stop) -> Result<String, String> {
        let _held = self.borrow(self.pictured, stop)?;
        clear_of_ours(from.0, from.1)?;
        clear_of_ours(to.0, to.1)?;
        move_to(from.0, from.1)?;
        nap(60);
        send(&[mouse(MOUSEEVENTF_LEFTDOWN, 0)])?;
        let mut result = Ok(());
        for step in 1..=20 {
            nap(12);
            let at = |a: i32, b: i32| a + (b - a) * step / 20;
            result = move_to(at(from.0, to.0), at(from.1, to.1));
            if result.is_err() {
                break;
            }
        }
        nap(60);
        send(&[mouse(MOUSEEVENTF_LEFTUP, 0)])?; // (released whatever happens)
        result?;
        nap(120);
        Ok("dragged".into())
    }

    pub fn scroll(&mut self, x: i32, y: i32, amount: i32, stop: &Stop) -> Result<String, String> {
        let _held = self.borrow(self.pictured, stop)?;
        clear_of_ours(x, y)?;
        move_to(x, y)?;
        nap(30);
        for _ in 0..amount.unsigned_abs().min(100) {
            send(&[mouse(MOUSEEVENTF_WHEEL, if amount > 0 { -120 } else { 120 })])?;
            nap(15);
        }
        nap(150);
        Ok(format!("scrolled {amount}"))
    }

    // --- keyboard --------------------------------------------------------------------------------

    pub fn type_text(&mut self, text: &str, stop: &Stop) -> Result<String, String> {
        if super::behind() && text.chars().count() > 400 {
            return Err("that is long to type while the user waits for their keyboard: use set_text, or put it in with write_file".into());
        }
        let _held = self.borrow(self.chosen, stop)?;
        self.not_on_a_button(text.contains(['\n', ' ']))?;
        self.type_now(text, stop)
    }

    /// When working behind, the focused button cannot be known in advance: if Enter or space would press a
    /// risky button, that button must be clicked by name (and approved if needed).
    fn not_on_a_button(&self, presses: bool) -> Result<(), String> {
        if !presses || !super::behind() {
            return Ok(());
        }
        let Some(automation) = &self.automation else { return Ok(()) };
        let name = unsafe { automation.GetFocusedElement() }
            .ok()
            .filter(|item| unsafe { item.CurrentControlType() }.is_ok_and(|k| k == UIA_ButtonControlTypeId))
            .and_then(|item| unsafe { item.CurrentName() }.ok())
            .map(|n| n.to_string())
            .unwrap_or_default();
        if crate::policy::weighty(&name) {
            return Err(format!("that would press the button \"{name}\": click it with click_element instead"));
        }
        Ok(())
    }

    fn type_now(&mut self, text: &str, stop: &Stop) -> Result<String, String> {
        let mut count = 0;
        for c in text.replace("\r\n", "\n").chars() {
            if count % 16 == 0 {
                if stop.is_set() {
                    return Err(format!("stopped after {count} characters"));
                }
                keyboard_free()?; // (the focus may have moved to Kovan meanwhile)
            }
            match c {
                '\n' => tap(VK_RETURN)?,
                '\t' => tap(VK_TAB)?,
                c => {
                    let mut units = [0u16; 2];
                    // (An emoji is two units; sent together they arrive broken in Notepad.)
                    for (n, unit) in c.encode_utf16(&mut units).iter().enumerate() {
                        if n > 0 {
                            nap(BETWEEN_LETTERS);
                        }
                        let up = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP;
                        send(&[key(VIRTUAL_KEY(0), *unit, KEYEVENTF_UNICODE), key(VIRTUAL_KEY(0), *unit, up)])?;
                    }
                }
            }
            count += 1;
            nap(BETWEEN_LETTERS);
        }
        nap(120);
        let doubt = if self.holds(text) == Some(false) {
            "; BUT THE FIELD DOES NOT HOLD EXACTLY THIS TEXT (letters may be mixed up, or the program changed them): read it and put it right, best with set_text"
        } else {
            ""
        };
        Ok(format!("typed {count} characters into {}{doubt}", active_name()))
    }

    /// Does the focused field hold this text. `None` if it cannot be read, or is a hidden one.
    fn holds(&self, text: &str) -> Option<bool> {
        let item = unsafe { self.automation.as_ref()?.GetFocusedElement() }.ok()?;
        if unsafe { item.CurrentIsPassword() }.map_or(true, |hidden| hidden.as_bool()) {
            return None;
        }
        let value = unsafe { item.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).and_then(|v| v.CurrentValue()) };
        let whole = || unsafe {
            let pattern = item.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)?;
            pattern.DocumentRange()?.GetText(400_000)
        };
        let now = value.ok().filter(|v| !v.is_empty()).or_else(|| whole().ok())?.to_string();
        super::same_text(&now, text)
    }

    /// `then_type`: written right after, before the keyboard goes back to the user.
    pub fn press_keys(&mut self, keys: &str, times: u32, then_type: &str, stop: &Stop) -> Result<String, String> {
        let codes = parse_keys(keys)?;
        if then_type.is_empty() && codes.iter().all(|c| is_media(*c)) {
            return self.press_now(keys, times, stop); // volume keys get in nobody's way
        }
        let _held = self.borrow(self.chosen, stop)?;
        self.not_on_a_button(codes.iter().any(|c| *c == VK_RETURN || *c == VK_SPACE))?;
        let done = self.press_now(keys, times, stop)?;
        if then_type.is_empty() {
            return Ok(done);
        }
        // The keyboard is still held: a box that closes when it loses it (F2 in Explorer) stays open.
        nap(350);
        self.not_on_a_button(then_type.contains(['\n', ' ']))?;
        self.type_now(then_type, stop).map(|typed| format!("{done}, then {typed}"))
    }

    fn press_now(&mut self, keys: &str, times: u32, stop: &Stop) -> Result<String, String> {
        let codes = parse_keys(keys)?;
        for _ in 0..times.clamp(1, 50) {
            if stop.is_set() {
                return Err("stopped".into());
            }
            if !codes.iter().all(|c| is_media(*c)) {
                keyboard_free()?;
            }
            let down: Vec<INPUT> = codes.iter().map(|c| key(*c, 0, extended(*c))).collect();
            let up: Vec<INPUT> = codes.iter().rev().map(|c| key(*c, 0, extended(*c) | KEYEVENTF_KEYUP)).collect();
            let pressed = send(&down);
            nap(25);
            send(&up)?; // (in any case, so that no key stays down)
            pressed?;
            nap(40);
        }
        nap(100);
        Ok(format!("pressed {keys}; the active window is {}", active_name()))
    }

    // --- windows and programs --------------------------------------------------------------------

    pub fn window(&mut self, id: i64, action: &str, rect: [Option<i32>; 4]) -> Result<String, String> {
        let window = find(id)?;
        if super::behind() {
            self.chosen = Some(window);
            if action == "activate" {
                return Ok(format!(
                    "\"{}\" is the window you work in now. It stays behind the user's; typing goes to it",
                    short(&title(window), 80)
                ));
            }
        }
        let front = unsafe { GetForegroundWindow() };
        unsafe {
            match action {
                "activate" => {
                    if !activate(window) {
                        return Err("Windows did not let that window come to the front: click on it instead".into());
                    }
                }
                "minimize" => drop(ShowWindow(window, SW_MINIMIZE)),
                "maximize" => drop(ShowWindow(window, SW_MAXIMIZE)),
                "restore" => drop(ShowWindow(window, if super::behind() { SW_SHOWNOACTIVATE } else { SW_RESTORE })),
                "close" => PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)).map_err(failed("it could not be closed"))?,
                "move" => {
                    if IsZoomed(window).as_bool() || IsIconic(window).as_bool() {
                        let _ = ShowWindow(window, SW_RESTORE);
                    }
                    let now = bounds(window);
                    let [x, y, w, h] = rect;
                    MoveWindow(
                        window,
                        x.unwrap_or(now.left),
                        y.unwrap_or(now.top),
                        w.unwrap_or(now.right - now.left).max(50),
                        h.unwrap_or(now.bottom - now.top).max(50),
                        true,
                    )
                    .map_err(failed("it could not be moved"))?;
                }
                other => return Err(format!("no such action: {other}")),
            }
        }
        nap(250);
        if super::behind() {
            give_back(front, window);
        }
        Ok(format!("done: {action}. The active window is {}", active_name()))
    }

    pub fn open(&self, target: &str, arguments: &str) -> Result<String, String> {
        let (file, args) = (wide(target.trim()), wide(arguments));
        let front = unsafe { GetForegroundWindow() };
        let answer = unsafe {
            ShellExecuteW(
                None,
                PCWSTR::null(),
                PCWSTR(file.as_ptr()),
                if arguments.is_empty() { PCWSTR::null() } else { PCWSTR(args.as_ptr()) },
                PCWSTR::null(),
                if super::behind() { SW_SHOWNOACTIVATE } else { SW_SHOWNORMAL },
            )
        };
        let code = answer.0 as isize;
        if code <= 32 {
            return Err(match code {
                2 | 3 => format!("Windows could not find {target}"),
                5 => "access denied, or the user said no to Windows' own question".into(),
                31 => "no program is set to open that".into(),
                n => format!("Windows could not open it (code {n})"),
            });
        }
        nap(1200);
        if super::behind() {
            // Some programs still come to the front: bring the user's window back.
            back_to_user(front);
            return Ok(format!("opened {target} behind the user's window: find it with list_windows"));
        }
        Ok(format!("opened {target}; the active window is {}", active_name()))
    }

    pub fn show_files(&self, paths: &[String]) -> Result<String, String> {
        // Those in the same folder open in one window, selected together.
        let mut folders: Vec<(String, Vec<String>)> = vec![];
        for path in paths {
            let path = path.replace('/', "\\");
            if !std::path::Path::new(&path).exists() {
                return Err(format!("there is no {path}"));
            }
            let parent = std::path::Path::new(&path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            match folders.iter_mut().find(|(folder, _)| folder.eq_ignore_ascii_case(&parent)) {
                Some((_, all)) => all.push(path),
                None => folders.push((parent, vec![path])),
            }
        }
        if folders.is_empty() {
            return Err("paths is empty".into());
        }
        let front = unsafe { GetForegroundWindow() };
        let more = folders.len().saturating_sub(4);
        for (folder, all) in folders.iter().take(4) {
            unsafe {
                let place = ILCreateFromPathW(PCWSTR(wide(folder).as_ptr()));
                let items: Vec<*mut ITEMIDLIST> =
                    all.iter().map(|p| ILCreateFromPathW(PCWSTR(wide(p).as_ptr()))).filter(|i| !i.is_null()).collect();
                let last: Vec<*const ITEMIDLIST> = items.iter().map(|i| ILFindLastID(*i) as *const _).collect();
                let shown = if place.is_null() {
                    Err("that folder could not be opened".to_string())
                } else {
                    SHOpenFolderAndSelectItems(place, Some(&last), 0).map_err(failed("that folder could not be opened"))
                };
                items.iter().for_each(|i| ILFree(Some(*i)));
                ILFree(Some(place));
                shown?;
            }
        }
        nap(900);
        if super::behind() {
            back_to_user(front);
        }
        Ok(format!(
            "shown in {} Explorer window(s){}; the active window is {}",
            folders.len().min(4),
            if more > 0 { format!(", {more} more folders left out") } else { String::new() },
            active_name()
        ))
    }

    pub fn list_processes(&self, name: &str) -> Result<String, String> {
        let name = name.to_lowercase();
        let mut lines: Vec<String> = processes()?
            .into_iter()
            .filter(|(_, program)| program.to_lowercase().contains(&name))
            .map(|(pid, program)| format!("{pid} {program}"))
            .collect();
        lines.sort_by_key(|line| line.split_once(' ').map(|(_, n)| n.to_lowercase()));
        Ok(if lines.is_empty() { "none".into() } else { lines.join("\n") })
    }

    pub fn end_process(&self, pid: u32) -> Result<String, String> {
        if pid == unsafe { GetCurrentProcessId() } {
            return Err("that is Kovan itself".into());
        }
        unsafe {
            let process = OpenProcess(PROCESS_TERMINATE, false, pid).map_err(failed("it could not be opened"))?;
            let ended = TerminateProcess(process, 1).map_err(failed("it could not be ended"));
            let _ = CloseHandle(process);
            ended?;
        }
        Ok(format!("ended {pid}"))
    }
}

// --- working behind: the user's turn -------------------------------------------------------------

/// The moment of Kovan's own last input: input after it is the user's.
static OUR_TICK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static USER_TICK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Time since the user last touched the mouse or keyboard (ms).
pub fn user_idle() -> u32 {
    use std::sync::atomic::Ordering::Relaxed;
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        let _ = GetLastInputInfo(&mut last);
        let now = windows::Win32::System::SystemInformation::GetTickCount();
        let ours = OUR_TICK.load(Relaxed);
        if ours == 0 || last.dwTime.wrapping_sub(ours) as i32 > 40 {
            USER_TICK.store(last.dwTime, Relaxed);
        }
        now.wrapping_sub(USER_TICK.load(Relaxed))
    }
}

/// Waits until the user pauses for two seconds; half an hour at most.
fn wait_for_pause(stop: &Stop) -> Result<(), String> {
    use std::sync::atomic::Ordering::Relaxed;
    struct Sign;
    impl Drop for Sign {
        fn drop(&mut self) {
            super::WAITING.store(false, Relaxed);
        }
    }
    let _sign = Sign;
    for _ in 0..(30 * 60 * 10) {
        let held = [VK_LBUTTON, VK_RBUTTON, VK_CONTROL, VK_SHIFT, VK_MENU].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0);
        if user_idle() > 2_000 && !held {
            return Ok(());
        }
        super::WAITING.store(true, Relaxed);
        if !stop.sleep(Duration::from_millis(100)) {
            return Err("stopped".into());
        }
    }
    Err("the user kept using the mouse and keyboard for half an hour: do it another way or stop and say so".into())
}

struct Borrowed {
    front: HWND,
    mouse: POINT,
}

impl Drop for Borrowed {
    fn drop(&mut self) {
        back_to_user(self.front);
        // If the user has taken the mouse meanwhile, it is not moved.
        if user_idle() > 500 {
            unsafe {
                let _ = SetCursorPos(self.mouse.x, self.mouse.y);
                note_ours();
            }
        }
    }
}

unsafe fn note_ours() {
    OUR_TICK.store(windows::Win32::System::SystemInformation::GetTickCount().max(1), std::sync::atomic::Ordering::Relaxed);
}

fn back_to_user(front: HWND) {
    unsafe {
        if !front.is_invalid() && IsWindow(Some(front)).as_bool() && GetForegroundWindow() != front {
            activate(front);
        }
    }
}

/// If the pressed button brought its program to the front, return to the user's window.
fn give_back(front: HWND, worked: HWND) {
    let (now, theirs) = (unsafe { GetForegroundWindow() }, program_of(worked).1);
    if now != front && program_of(now).1 == theirs && program_of(front).1 != theirs {
        back_to_user(front);
    }
}

/// A window's own picture, even if it is covered.
fn draw_window(window: HWND, left: i32, top: i32, width: i32, height: i32) -> Option<image::RgbImage> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect) }.ok()?;
    let (wide, high) = (rect.right - rect.left, rect.bottom - rect.top);
    if wide <= 0 || high <= 0 {
        return None;
    }
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, wide, high);
        let before = SelectObject(memory, bitmap.into());
        // 2 = PW_RENDERFULLCONTENT: windows drawn by the graphics card should show too.
        let drawn =
            windows::Win32::Storage::Xps::PrintWindow(window, memory, windows::Win32::Storage::Xps::PRINT_WINDOW_FLAGS(2)).as_bool();
        SelectObject(memory, before);
        let pixels = pixels_of(memory, bitmap, wide, high);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        let picture = pixels.filter(|_| drawn)?;
        // One colour from end to end: the window did not draw itself.
        let first = *picture.get_pixel(0, 0);
        if picture.pixels().step_by(97).all(|p| *p == first) {
            return None;
        }
        let part = image::imageops::crop_imm(
            &picture,
            (left - rect.left).max(0) as u32,
            (top - rect.top).max(0) as u32,
            width as u32,
            height as u32,
        )
        .to_image();
        (part.width() == width as u32 && part.height() == height as u32).then_some(part)
    }
}

// --- window helpers ------------------------------------------------------------------------------

fn virtual_screen() -> (i32, i32, i32, i32) {
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

fn grab(left: i32, top: i32, width: i32, height: i32) -> Result<image::RgbImage, String> {
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return Err("the screen cannot be read now (is it locked?)".into());
        }
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let before = SelectObject(memory, bitmap.into());
        let copied = BitBlt(memory, 0, 0, width, height, Some(screen), left, top, SRCCOPY | CAPTUREBLT);
        SelectObject(memory, before);
        let picture = pixels_of(memory, bitmap, width, height);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        picture
            .filter(|_| copied.is_ok())
            .ok_or_else(|| "the screen cannot be read now (is it locked, or is Windows asking for permission?)".into())
    }
}

fn pixels_of(memory: HDC, bitmap: HBITMAP, width: i32, height: i32) -> Option<image::RgbImage> {
    unsafe {
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top to bottom
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        let rows = GetDIBits(memory, bitmap, 0, height as u32, Some(pixels.as_mut_ptr() as *mut c_void), &mut info, DIB_RGB_COLORS);
        if rows == 0 {
            return None;
        }
        let rgb: Vec<u8> = pixels.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
        image::RgbImage::from_raw(width as u32, height as u32, rgb)
    }
}

fn windows() -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
        let list = &mut *(list.0 as *mut Vec<HWND>);
        list.push(window);
        true.into()
    }
    let mut all: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize));
    }
    all.retain(|window| unsafe {
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(*window, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut c_void, 4);
        let style = GetWindowLongW(*window, GWL_EXSTYLE) as u32;
        IsWindowVisible(*window).as_bool()
            && cloaked == 0
            && style & WS_EX_TOOLWINDOW.0 == 0
            && !title(*window).is_empty()
            && !is_ours(*window)
    });
    all
}

fn find(id: i64) -> Result<HWND, String> {
    let window = HWND(id as isize as *mut c_void);
    if !unsafe { IsWindow(Some(window)) }.as_bool() {
        return Err(format!("no window has the id {id}: call list_windows again"));
    }
    if is_ours(window) {
        return Err(OURS.into());
    }
    Ok(window)
}

pub(super) fn is_ours(window: HWND) -> bool {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}

pub(super) fn title(window: HWND) -> String {
    let mut text = [0u16; 512];
    let count = unsafe { GetWindowTextW(window, &mut text) };
    super::text_in(&text, count)
}

fn bounds(window: HWND) -> RECT {
    let mut rect = RECT::default();
    unsafe {
        // (Without its shadow; the window's own rectangle if unknown.)
        if DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, &mut rect as *mut _ as *mut c_void, size_of::<RECT>() as u32).is_err()
            || rect.right <= rect.left
        {
            let _ = GetWindowRect(window, &mut rect);
        }
    }
    rect
}

/// The window's program and process number.
pub(super) fn program_of(window: HWND) -> (String, u32) {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return ("?".into(), pid);
        };
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        let known = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length);
        let _ = CloseHandle(process);
        if known.is_err() {
            return ("?".into(), pid);
        }
        let path = super::text_in(&path, length as i32);
        (path.rsplit('\\').next().unwrap_or("?").to_string(), pid)
    }
}

/// The windows inside a window, with their class names.
fn inside(window: HWND) -> Vec<(HWND, String)> {
    unsafe extern "system" fn each(window: HWND, all: LPARAM) -> BOOL {
        let all = unsafe { &mut *(all.0 as *mut Vec<(HWND, String)>) };
        all.push((window, class_of(window)));
        (all.len() < 400).into()
    }
    let mut all: Vec<(HWND, String)> = vec![];
    unsafe {
        let _ = EnumChildWindows(Some(window), Some(each), LPARAM(&mut all as *mut _ as isize));
    }
    all
}

fn class_of(window: HWND) -> String {
    let mut class = [0u16; 128];
    let count = unsafe { GetClassNameW(window, &mut class) };
    super::text_in(&class, count)
}

/// The program of a window; the windows of many Store apps belong to a host, the app itself is inside.
fn app_of(window: HWND) -> String {
    let host = program_of(window).0;
    if !host.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
        return host;
    }
    let app = inside(window).into_iter().find(|(_, class)| class == "Windows.UI.Core.CoreWindow");
    app.map(|(one, _)| program_of(one).0).filter(|name| name != "?").unwrap_or(host)
}

/// Does the window show a page: a browser, the new Outlook, Teams and the like. Such a program begins to
/// describe what is in it only once somebody has asked.
fn shows_a_page(window: HWND) -> bool {
    let program = program_of(window).0.to_lowercase();
    crate::policy::is_browser(&program)
        || ["olk.exe", "ms-teams.exe"].contains(&program.as_str())
        || class_of(window).starts_with("Chrome_")
        || inside(window).iter().any(|(_, class)| class.starts_with("Chrome_"))
}

fn target_of(window: HWND) -> Target {
    Target { process: app_of(window).to_lowercase(), class: class_of(window), element: String::new() }
}

fn active_name() -> String {
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return "none".into();
    }
    if is_ours(window) {
        return "Kovan's own (activate another before typing)".into();
    }
    format!("{} \"{}\"", program_of(window).0, short(&title(window), 100))
}

fn activate(window: HWND) -> bool {
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        for attempt in 0..3 {
            let front = GetForegroundWindow();
            if front == window {
                return true;
            }
            let theirs = GetWindowThreadProcessId(front, None);
            let mine = GetCurrentThreadId();
            let joined = theirs != 0 && theirs != mine && AttachThreadInput(mine, theirs, true).as_bool();
            if attempt == 1 {
                // Windows leaves coming to the front to whoever sent the last input; an empty Alt is enough.
                let _ = send(&[key(VK_MENU, 0, KEYBD_EVENT_FLAGS(0)), key(VK_MENU, 0, KEYEVENTF_KEYUP)]);
            }
            let _ = BringWindowToTop(window);
            let _ = SetForegroundWindow(window);
            if joined {
                let _ = AttachThreadInput(mine, theirs, false);
            }
            nap(120);
        }
        GetForegroundWindow() == window
    }
}

fn processes() -> Result<Vec<(u32, String)>, String> {
    let mut all = vec![];
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map_err(failed("the programs could not be listed"))?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut next = Process32FirstW(list, &mut entry);
        while next.is_ok() {
            let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            all.push((entry.th32ProcessID, String::from_utf16_lossy(&entry.szExeFile[..end])));
            next = Process32NextW(list, &mut entry);
        }
        let _ = CloseHandle(list);
    }
    Ok(all)
}

// --- input ---------------------------------------------------------------------------------------

/// Is the keyboard going to Kovan right now? Then nothing is typed: the model could press its own approval button.
fn keyboard_free() -> Result<(), String> {
    let window = unsafe { GetForegroundWindow() };
    if is_ours(window) {
        return Err(OURS.into());
    }
    Ok(())
}

/// If Kovan covers the point to be clicked it minimises itself; if it still does, there is no click.
fn clear_of_ours(x: i32, y: i32) -> Result<(), String> {
    let at = || unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    if is_ours(at()) && (!step_aside() || is_ours(at())) {
        return Err(OURS.into());
    }
    Ok(())
}

fn own_windows() -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
        (*(list.0 as *mut Vec<HWND>)).push(window);
        true.into()
    }
    let mut all: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize));
    }
    all.retain(|w| is_ours(*w) && unsafe { IsWindowVisible(*w) }.as_bool() && title(*w) == "Kovan");
    all
}

fn step_aside() -> bool {
    for window in own_windows() {
        unsafe {
            if on_edge() {
                // Other windows would be resized if it left the edge: it only goes behind them.
                let _ = SetWindowPos(window, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            } else {
                let _ = ShowWindow(window, SW_MINIMIZE);
            }
        }
    }
    nap(350);
    true
}

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, mouseData: data as u32, ..Default::default() } } }
}

fn key(code: VIRTUAL_KEY, unit: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let scan = if unit != 0 { unit } else { unsafe { MapVirtualKeyW(code.0 as u32, MAPVK_VK_TO_VSC) as u16 } };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: code, wScan: scan, dwFlags: flags, ..Default::default() } } }
}

fn send(inputs: &[INPUT]) -> Result<(), String> {
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    unsafe { note_ours() };
    if sent as usize != inputs.len() {
        return Err("Windows blocked the input: the window may belong to a program run as administrator, or the screen is locked".into());
    }
    Ok(())
}

fn tap(code: VIRTUAL_KEY) -> Result<(), String> {
    send(&[key(code, 0, extended(code)), key(code, 0, extended(code) | KEYEVENTF_KEYUP)])
}

fn move_to(x: i32, y: i32) -> Result<(), String> {
    if super::GLIDE.load(std::sync::atomic::Ordering::Relaxed) {
        let mut from = POINT::default();
        if unsafe { GetCursorPos(&mut from) }.is_ok() {
            let far = (((x - from.x).pow(2) + (y - from.y).pow(2)) as f64).sqrt();
            let steps = ((far / 28.0) as i32).clamp(0, 32);
            for step in 1..steps {
                let t = step as f64 / steps as f64;
                let t = t * t * (3.0 - 2.0 * t); // start slowly, stop slowly
                put_mouse(from.x + ((x - from.x) as f64 * t) as i32, from.y + ((y - from.y) as f64 * t) as i32)?;
                nap(11);
            }
        }
    }
    put_mouse(x, y)?;
    let mut now = POINT::default();
    for _ in 0..5 {
        if unsafe { GetCursorPos(&mut now) }.is_ok() && (now.x - x).abs() <= 1 && (now.y - y).abs() <= 1 {
            return Ok(());
        }
        nap(2);
    }
    // (Something held the mouse back, or the screens changed: put it there directly.)
    unsafe { SetCursorPos(x, y) }.map_err(|_| "the mouse cannot be moved now (is the screen locked?)".to_string())?;
    send(&[mouse(MOUSEEVENTF_MOVE, 0)])
}

/// Moves the mouse as a mouse does. Paint and others that follow the pen do not notice SetCursorPos:
/// a line drawn with it stays empty (measured in Windows 11).
fn put_mouse(x: i32, y: i32) -> Result<(), String> {
    let (left, top, width, height) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    let mut to = mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, 0);
    to.Anonymous.mi.dx = super::whole_share(x - left, width);
    to.Anonymous.mi.dy = super::whole_share(y - top, height);
    send(&[to])
}

fn is_media(code: VIRTUAL_KEY) -> bool {
    (VK_VOLUME_MUTE.0..=VK_MEDIA_PLAY_PAUSE.0).contains(&code.0)
}

fn extended(code: VIRTUAL_KEY) -> KEYBD_EVENT_FLAGS {
    let far = [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_INSERT, VK_DELETE, VK_LWIN, VK_APPS, VK_SNAPSHOT];
    if far.contains(&code) || is_media(code) {
        KEYEVENTF_EXTENDEDKEY
    } else {
        KEYBD_EVENT_FLAGS(0)
    }
}

pub(crate) fn parse_keys(keys: &str) -> Result<Vec<VIRTUAL_KEY>, String> {
    let text = keys.trim().to_lowercase();
    // "ctrl++": the plus key itself.
    let text = if text == "+" { "plus".into() } else { text.strip_suffix("++").map(|t| format!("{t}+plus")).unwrap_or(text) };
    let mut codes = vec![];
    for part in text.split('+').map(str::trim) {
        let code = match part {
            "ctrl" | "control" => VK_CONTROL,
            "shift" => VK_SHIFT,
            "alt" => VK_MENU,
            "win" | "windows" | "super" | "meta" | "cmd" => VK_LWIN,
            "enter" | "return" => VK_RETURN,
            "esc" | "escape" => VK_ESCAPE,
            "tab" => VK_TAB,
            "space" => VK_SPACE,
            "backspace" => VK_BACK,
            "delete" | "del" => VK_DELETE,
            "insert" => VK_INSERT,
            "home" => VK_HOME,
            "end" => VK_END,
            "pageup" | "page_up" => VK_PRIOR,
            "pagedown" | "page_down" => VK_NEXT,
            "left" => VK_LEFT,
            "right" => VK_RIGHT,
            "up" => VK_UP,
            "down" => VK_DOWN,
            "menu" | "apps" => VK_APPS,
            "printscreen" | "print_screen" => VK_SNAPSHOT,
            "capslock" | "caps_lock" => VK_CAPITAL,
            "plus" => VK_OEM_PLUS,
            "volume_up" => VK_VOLUME_UP,
            "volume_down" => VK_VOLUME_DOWN,
            "volume_mute" | "mute" => VK_VOLUME_MUTE,
            "play_pause" => VK_MEDIA_PLAY_PAUSE,
            "next_track" => VK_MEDIA_NEXT_TRACK,
            "previous_track" => VK_MEDIA_PREV_TRACK,
            one => {
                let mut chars = one.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) if c.is_ascii_alphanumeric() => VIRTUAL_KEY(c.to_ascii_uppercase() as u16),
                    (Some(c), None) => {
                        let found = unsafe { VkKeyScanW(c as u32 as u16) };
                        if found == -1 {
                            return Err(format!("the keyboard has no key for {c:?}: use type_text"));
                        }
                        VIRTUAL_KEY((found & 0xff) as u16)
                    }
                    (Some('f'), _) => match one[1..].parse::<u16>() {
                        Ok(n @ 1..=24) => VIRTUAL_KEY(VK_F1.0 + n - 1),
                        _ => return Err(format!("no such key: {one}")),
                    },
                    _ => return Err(format!("no such key: {one:?}")),
                }
            }
        };
        codes.push(code);
    }
    Ok(codes)
}

pub(super) fn short(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most {
        line
    } else {
        line.chars().take(most).collect::<String>() + "…"
    }
}

pub(super) fn kind_name(kind: UIA_CONTROLTYPE_ID) -> &'static str {
    match kind {
        UIA_ButtonControlTypeId => "Button",
        UIA_EditControlTypeId => "Edit",
        UIA_TextControlTypeId => "Text",
        UIA_CheckBoxControlTypeId => "CheckBox",
        UIA_RadioButtonControlTypeId => "RadioButton",
        UIA_ComboBoxControlTypeId => "ComboBox",
        UIA_HyperlinkControlTypeId => "Link",
        UIA_ListItemControlTypeId => "ListItem",
        UIA_ListControlTypeId => "List",
        UIA_MenuItemControlTypeId => "MenuItem",
        UIA_MenuBarControlTypeId => "MenuBar",
        UIA_TabItemControlTypeId => "Tab",
        UIA_TreeItemControlTypeId => "TreeItem",
        UIA_DocumentControlTypeId => "Document",
        UIA_SliderControlTypeId => "Slider",
        UIA_DataItemControlTypeId => "Row",
        UIA_SplitButtonControlTypeId => "SplitButton",
        UIA_TitleBarControlTypeId => "TitleBar",
        UIA_ImageControlTypeId => "Image",
        UIA_GroupControlTypeId => "Group",
        UIA_PaneControlTypeId => "Pane",
        _ => "Item",
    }
}

// --- Kovan's own window and process --------------------------------------------------------------

/// The file's identity on disk: stays the same when it is renamed. 0 if it cannot be read (held by another).
pub fn file_id(path: &std::path::Path) -> u64 {
    use std::os::windows::io::AsRawHandle;
    let Ok(file) = std::fs::File::open(path) else { return 0 };
    let mut about = windows::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION::default();
    match unsafe { windows::Win32::Storage::FileSystem::GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut about) } {
        Ok(()) => (about.nFileIndexHigh as u64) << 32 | about.nFileIndexLow as u64,
        Err(_) => 0,
    }
}

/// The position of the mouse (for the self-test).
pub fn mouse_at() -> (i32, i32) {
    let mut at = POINT::default();
    let _ = unsafe { GetCursorPos(&mut at) };
    (at.x, at.y)
}

/// The program (lower case) and title of the open windows: for "when a program opens".
pub fn open_windows() -> Vec<(String, String)> {
    windows().into_iter().map(|w| (program_of(w).0.to_lowercase(), title(w))).collect()
}

/// Make the window visible while it waits for an approval.
pub fn raise_self() {
    if super::is_hidden() {
        super::show_hidden();
    }
    for window in own_windows() {
        unsafe {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            // Windows may not bring a program from behind to the front: going topmost and letting go at once is enough.
            let small = GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0; // (`dock`: stay on top)
            for place in [HWND_TOPMOST, if small { HWND_TOPMOST } else { HWND_NOTOPMOST }] {
                let _ = SetWindowPos(window, Some(place), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            if !super::behind() {
                activate(window); // (when working behind, the user's typing is not interrupted)
            }
            let _ = FlashWindow(window, true);
        }
    }
}

// --- lookouts ------------------------------------------------------------------------------------

pub fn windows_now() -> Vec<(i64, String)> {
    windows().into_iter().map(|w| (w.0 as i64, title(w))).collect()
}

/// A window, even if it is covered, or the whole desktop; and where its upper left corner is.
pub fn picture_of(window: Option<i64>) -> Result<(image::RgbImage, i32, i32), String> {
    let Some(id) = window else {
        let (left, top, width, height) = virtual_screen();
        return grab(left, top, width, height).map(|p| (p, left, top));
    };
    let window = find(id)?;
    if unsafe { IsIconic(window) }.as_bool() {
        return Err("it is minimized".into());
    }
    let rect = bounds(window);
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    let picture = draw_window(window, rect.left, rect.top, width, height);
    picture.map_or_else(|| grab(rect.left, rect.top, width, height), Ok).map(|p| (p, rect.left, rect.top))
}

/// A rectangle of the screen as a part of the window that is there.
pub fn place_at(from: (i32, i32), to: (i32, i32)) -> Result<super::Place, String> {
    let (x, y) = (from.0.min(to.0), from.1.min(to.1));
    let (width, height) = ((from.0 - to.0).abs(), (from.1 - to.1).abs());
    if width < 8 || height < 8 {
        return Err("that place is too small: give two opposite corners".into());
    }
    let window = unsafe { GetAncestor(WindowFromPoint(POINT { x: x + width / 2, y: y + height / 2 }), GA_ROOT) };
    let known =
        windows().contains(&window).then(|| bounds(window)).filter(|r| x >= r.left - 8 && y >= r.top - 8 && x + width <= r.right + 8);
    Ok(match known {
        Some(rect) => super::Place { window: Some(window.0 as i64), part: [x - rect.left, y - rect.top, width, height] },
        None => super::Place { window: None, part: [x, y, width, height] },
    })
}

/// The place as it is now. An error with `true` will not pass: the window is gone.
pub fn look_at(place: &super::Place) -> Result<image::RgbImage, (String, bool)> {
    let no = |why: &str| (why.to_string(), false);
    if locked() {
        return Err(no(t("ekran kilitli", "the screen is locked")));
    }
    let [x, y, width, height] = place.part;
    let Some(id) = place.window else { return grab(x, y, width, height).map_err(|why| (why, false)) };
    let window = find(id).map_err(|_| (t("penceresi kapandı", "its window was closed").to_string(), true))?;
    if unsafe { IsIconic(window) }.as_bool() {
        return Err(no(t("penceresi küçültülmüş", "its window is minimized")));
    }
    let rect = bounds(window);
    let (x, y) = (x.clamp(0, (rect.right - rect.left - 8).max(0)), y.clamp(0, (rect.bottom - rect.top - 8).max(0)));
    let (width, height) = (width.min(rect.right - rect.left - x), height.min(rect.bottom - rect.top - y));
    let (left, top) = (rect.left + x, rect.top + y);
    // What can be seen is taken from the screen: some programs do not draw themselves when asked.
    let (right, bottom) = (left + width - 1, top + height - 1);
    let open = [(left, top), (right, top), (left, bottom), (right, bottom), ((left + right) / 2, (top + bottom) / 2)]
        .into_iter()
        .all(|(x, y)| unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) } == window);
    if open {
        return grab(left, top, width, height).map_err(|why| (why, false));
    }
    let covered = t("penceresi örtülü ve bu program örtülüyken okunamıyor", "its window is covered, and this program cannot be read then");
    draw_window(window, left, top, width, height).ok_or_else(|| no(covered))
}

fn locked() -> bool {
    use windows::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS};
    match unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) } {
        Ok(desk) => {
            let _ = unsafe { CloseDesktop(desk) };
            false
        }
        Err(_) => true,
    }
}

/// Is a program of that name running, or a window with it in the title open.
pub fn is_running(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    processes().is_ok_and(|all| all.iter().any(|(_, one)| one.to_lowercase().contains(&name)))
        || windows().into_iter().any(|w| title(w).to_lowercase().contains(&name))
}

pub fn is_alive(pid: u32) -> bool {
    processes().is_ok_and(|all| all.iter().any(|(one, _)| *one == pid))
}

/// Keeps the computer and its screen on, for the thread that calls it.
pub fn stay_awake(on: bool) {
    use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
    unsafe { SetThreadExecutionState(if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS }) };
}

/// Not forced: a program with unsaved work can still hold it back.
pub fn power_off(sleep: bool) -> Result<(), String> {
    if sleep {
        let slept = unsafe { windows::Win32::System::Power::SetSuspendState(false, false, false) };
        return if slept { Ok(()) } else { Err("Windows did not go to sleep".into()) };
    }
    let mut run = std::process::Command::new("shutdown.exe");
    use std::os::windows::process::CommandExt;
    let done = run.args(["/s", "/t", "0"]).creation_flags(0x0800_0000).status();
    match done {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("Windows did not shut down ({status})")),
        Err(e) => Err(e.to_string()),
    }
}

/// To the Recycle Bin. Where there is none (a network place, a USB stick) nothing is deleted.
pub fn recycle(path: &std::path::Path) -> Result<(), String> {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    let text = path.display().to_string();
    let drive = text.get(..3).filter(|d| d.ends_with(":\\")).ok_or("only files on a drive of this computer can go to the Recycle Bin")?;
    if unsafe { GetDriveTypeW(PCWSTR(wide(drive).as_ptr())) } != 3 {
        return Err("that drive has no Recycle Bin, so it was not deleted".into());
    }
    let mut from = wide(&text);
    from.push(0); // (a list that ends with an empty name)
    let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI;
    let mut job = SHFILEOPSTRUCTW { wFunc: FO_DELETE, pFrom: PCWSTR(from.as_ptr()), fFlags: flags.0 as u16, ..Default::default() };
    let code = unsafe { SHFileOperationW(&mut job) };
    if code != 0 || job.fAnyOperationsAborted.as_bool() || path.exists() {
        return Err(format!("Windows did not delete it (code {code}): it may be in use"));
    }
    Ok(())
}

/// Where Kovan's window was before it became small.
static BEFORE: std::sync::Mutex<Option<(i32, i32, i32, i32)>> = std::sync::Mutex::new(None);
/// Kovan has the right edge of the screen, and Windows keeps other programs out of it.
static EDGE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Small: in the lower right corner of the screen, always on top, so that the work can be seen. Otherwise back to its old place.
pub fn dock(small: bool) {
    let Some(window) = own_windows().into_iter().next() else { return };
    if !small {
        leave_edge(window);
        if let Some((x, y, wide, high)) = BEFORE.lock().unwrap().take() {
            let _ = unsafe { SetWindowPos(window, Some(HWND_NOTOPMOST), x, y, wide, high, SWP_NOACTIVATE) };
        }
        return;
    }
    if BEFORE.lock().unwrap().is_some() {
        return;
    }
    if let Some(about) = keep_place(window) {
        let scale = unsafe { GetDpiForWindow(window) }.max(96) as f64 / 96.0;
        let (wide, high) = ((410.0 * scale) as i32, (390.0 * scale) as i32);
        let area = about.rcWork;
        let (x, y) = (area.right - wide - 12, area.bottom - high - 12);
        let _ = unsafe { SetWindowPos(window, Some(HWND_TOPMOST), x, y, wide, high, SWP_NOACTIVATE) };
    }
}

/// Remembers the window's place once, and gives the screen it is on.
fn keep_place(window: HWND) -> Option<MONITORINFO> {
    let mut before = BEFORE.lock().unwrap();
    let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        if !GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut about).as_bool() {
            return None;
        }
        if before.is_none() {
            if IsZoomed(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let mut rect = RECT::default();
            GetWindowRect(window, &mut rect).ok()?;
            *before = Some((rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top));
        }
    }
    Some(about)
}

pub fn on_edge() -> bool {
    EDGE.load(std::sync::atomic::Ordering::Relaxed)
}

/// If the program in front fills the screen Kovan is on, Kovan takes a strip at the right edge as the taskbar
/// has the bottom one: the program becomes narrower and both can be seen. True if something moved.
/// Called before a screenshot, never between a screenshot and the click that uses its coordinates.
pub fn make_room() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    if !super::ASIDE.load(Relaxed) || super::behind() {
        return false;
    }
    let Some(window) = own_windows().into_iter().next() else { return false };
    let front = unsafe { GetForegroundWindow() };
    unsafe {
        if IsIconic(window).as_bool() || front.is_invalid() || is_ours(front) {
            return false;
        }
        if on_edge() {
            // (`step_aside` may have put it behind another window.)
            let _ = SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            return false;
        }
        let same = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) == MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST);
        if !IsZoomed(front).as_bool() || !same {
            return false;
        }
    }
    let Some(about) = keep_place(window) else { return false };
    let scale = unsafe { GetDpiForWindow(window) }.max(96) as f64 / 96.0;
    let wide = ((400.0 * scale) as i32).min((about.rcMonitor.right - about.rcMonitor.left) / 3);
    let mut bar = bar_of(window);
    bar.uCallbackMessage = WM_APP + 177;
    bar.uEdge = ABE_RIGHT;
    bar.rc = about.rcMonitor;
    bar.rc.left = bar.rc.right - wide;
    unsafe {
        if SHAppBarMessage(ABM_NEW, &mut bar) == 0 {
            return false;
        }
        SHAppBarMessage(ABM_QUERYPOS, &mut bar);
        bar.rc.left = bar.rc.right - wide;
        SHAppBarMessage(ABM_SETPOS, &mut bar);
        // (The frame has an invisible border: the part that is seen should fill the strip.)
        let (mut whole, seen) = (RECT::default(), bounds(window));
        let _ = GetWindowRect(window, &mut whole);
        let (left, right, bottom) = (seen.left - whole.left, whole.right - seen.right, whole.bottom - seen.bottom);
        let (x, y) = (bar.rc.left - left, bar.rc.top);
        let (w, h) = (bar.rc.right - bar.rc.left + left + right, bar.rc.bottom - bar.rc.top + bottom);
        let _ = SetWindowPos(window, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
    }
    EDGE.store(true, Relaxed);
    // If the window is minimized, hidden or gone, the strip must not stay empty.
    let id = window.0 as isize;
    std::thread::spawn(move || {
        while on_edge() {
            nap(400);
            let window = HWND(id as *mut c_void);
            if unsafe { !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() } {
                leave_edge(window);
            }
        }
    });
    nap(350); // (the other windows are resized meanwhile)
    if bounds(front).right > bar.rc.left + 24 {
        // It did not notice: filling the screen anew makes it look at the room there is.
        unsafe {
            let _ = ShowWindow(front, SW_RESTORE);
            let _ = ShowWindow(front, SW_MAXIMIZE);
        }
        nap(250);
    }
    true
}

fn bar_of(window: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: window, ..Default::default() }
}

fn leave_edge(window: HWND) {
    if EDGE.swap(false, std::sync::atomic::Ordering::Relaxed) {
        unsafe { SHAppBarMessage(ABM_REMOVE, &mut bar_of(window)) };
    }
}

/// If it stepped aside (`step_aside`), come back without interrupting the work.
pub fn come_back() {
    for window in own_windows() {
        unsafe {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            }
        }
    }
}

pub fn remember_foreground() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

/// After an approval, give the focus back to the window that had it before the question.
pub fn back_to(window: isize) {
    let window = HWND(window as *mut c_void);
    if !window.is_invalid() && unsafe { IsWindow(Some(window)) }.as_bool() && !is_ours(window) {
        activate(window);
    }
}

/// Kovan does not appear in its own screenshots: the model must not keep reading its own chat.
pub fn hide_self_from_capture() {
    for window in own_windows() {
        unsafe {
            let _ = SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE);
        }
    }
}

/// Is the Windows interface in Turkish.
pub fn speaks_turkish() -> bool {
    unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() & 0x3ff == 0x1f }
}

/// Coordinates should be real pixels (also when the screen is scaled to 125% or 150%).
pub fn prepare_process() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Ctrl+Shift+F9: stops the running job whichever window is in front.
/// The hotkey is registered (so that the program in front does not see it) and the keys are also watched directly:
/// stopping works even if another program took the same hotkey.
pub fn stop_key(on: impl Fn() + Send + 'static) -> Result<(), String> {
    std::thread::Builder::new()
        .spawn(move || unsafe {
            #[cfg(not(feature = "wine"))]
            let _ = RegisterHotKey(None, 1, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, VK_F9.0 as u32);
            let mut held = false;
            loop {
                let mut pressed = false;
                let mut message = MSG::default();
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    pressed |= message.message == WM_HOTKEY;
                }
                let down = [VK_CONTROL, VK_SHIFT, VK_F9].iter().all(|k| GetAsyncKeyState(k.0 as i32) < 0);
                if pressed || (down && !held) {
                    on();
                }
                held = down;
                nap(40);
            }
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// The API key is kept in the Windows Credential Manager, not in the settings file.
pub fn save_key(name: &str, value: &str) -> Result<(), String> {
    let mut target = wide(&format!("Kovan/{name}"));
    unsafe {
        if value.is_empty() {
            let _ = CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None);
            return Ok(());
        }
        let mut user = wide("kovan");
        let mut blob = value.as_bytes().to_vec();
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_mut_ptr()),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: PWSTR(user.as_mut_ptr()),
            ..Default::default()
        };
        CredWriteW(&credential, 0).map_err(|e| crate::tr!("anahtar saklanamadı: {}", "the key could not be stored: {}", e.message()))
    }
}

/// The names of the keys that begin with this prefix.
pub fn list_keys(prefix: &str) -> Vec<String> {
    let filter = wide(&format!("Kovan/{prefix}*"));
    let mut names = vec![];
    unsafe {
        let (mut count, mut all) = (0u32, std::ptr::null_mut::<*mut CREDENTIALW>());
        if CredEnumerateW(PCWSTR(filter.as_ptr()), None, &mut count, &mut all).is_ok() {
            for one in std::slice::from_raw_parts(all, count as usize) {
                if let Some(name) = (**one).TargetName.to_string().ok().and_then(|n| n.strip_prefix("Kovan/").map(String::from)) {
                    names.push(name);
                }
            }
            CredFree(all as *const c_void);
        }
    }
    names.sort();
    names
}

pub fn load_key(name: &str) -> Option<String> {
    let target = wide(&format!("Kovan/{name}"));
    unsafe {
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();
        CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut found).ok()?;
        let one = &*found;
        let value = std::slice::from_raw_parts(one.CredentialBlob, one.CredentialBlobSize as usize).to_vec();
        CredFree(found as *const c_void);
        String::from_utf8(value).ok()
    }
}
