//! Starting processes and ending them with everything they started (the Rust form of `winjob.py` in KOLONİ).

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The flag that stops the running job; its copies share the same flag.
#[derive(Clone, Default)]
pub struct Stop {
    own: Arc<AtomicBool>,
    /// The flag above it: when that stops this stops too, while that goes on so does this.
    above: Option<Arc<AtomicBool>>,
}

impl Stop {
    pub fn under(above: &Stop) -> Stop {
        Stop { own: Arc::default(), above: Some(above.own.clone()) }
    }
    pub fn set(&self) {
        self.own.store(true, Ordering::SeqCst);
    }
    pub fn clear(&self) {
        self.own.store(false, Ordering::SeqCst);
    }
    pub fn is_set(&self) -> bool {
        self.own.load(Ordering::SeqCst) || self.above.as_ref().is_some_and(|a| a.load(Ordering::SeqCst))
    }
    /// Returns early if stopped: `false`.
    pub fn sleep(&self, time: Duration) -> bool {
        let until = Instant::now() + time;
        while Instant::now() < until {
            if self.is_set() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(30).min(until.saturating_duration_since(Instant::now())));
        }
        !self.is_set()
    }
}

pub struct Proc {
    pub child: Child,
    #[cfg(windows)]
    job: Option<win::Job>,
}

/// Starts without a window. `with_kovan`: if Kovan closes, the whole tree closes too.
pub fn spawn(command: &mut Command, with_kovan: bool) -> std::io::Result<Proc> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        const SUSPENDED: u32 = 0x4;
        // Starts suspended, is put in the job, then runs: no child is left outside.
        let child = command.creation_flags(NO_WINDOW | SUSPENDED).spawn()?;
        let job = win::Job::of(&child, with_kovan);
        win::resume(&child);
        Ok(Proc { child, job })
    }
    #[cfg(not(windows))]
    {
        let _ = with_kovan;
        Ok(Proc { child: command.spawn()? })
    }
}

impl Proc {
    /// Is there a job object holding the whole tree.
    pub fn held(&self) -> bool {
        #[cfg(windows)]
        return self.job.is_some();
        #[cfg(not(windows))]
        return false;
    }

    pub fn kill(&mut self) {
        #[cfg(windows)]
        if let Some(job) = &self.job {
            job.terminate();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::*;

    #[link(name = "ntdll")]
    extern "system" {
        fn NtResumeProcess(process: *mut c_void) -> i32;
    }

    pub struct Job(HANDLE);
    unsafe impl Send for Job {}

    impl Job {
        pub fn of(child: &Child, with_kovan: bool) -> Option<Job> {
            unsafe {
                let job = Job(CreateJobObjectW(None, None).ok()?);
                if with_kovan {
                    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                    SetInformationJobObject(
                        job.0,
                        JobObjectExtendedLimitInformation,
                        &limits as *const _ as *const c_void,
                        std::mem::size_of_val(&limits) as u32,
                    )
                    .ok()?;
                }
                AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())).ok()?;
                Some(job)
            }
        }
        pub fn terminate(&self) {
            unsafe {
                let _ = TerminateJobObject(self.0, 1);
            }
        }
    }
    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    pub fn resume(child: &Child) {
        unsafe {
            NtResumeProcess(child.as_raw_handle());
        }
    }
}

/// Reads a stream in the background, keeping at most `most` bytes.
fn collect(mut from: impl Read + Send + 'static, most: usize) -> (Arc<Mutex<Vec<u8>>>, std::sync::mpsc::Receiver<()>) {
    let kept = Arc::new(Mutex::new(Vec::new()));
    let (tell, done) = std::sync::mpsc::channel();
    let into = kept.clone();
    std::thread::spawn(move || {
        let mut part = [0u8; 8192];
        while let Ok(count) = from.read(&mut part) {
            if count == 0 {
                break;
            }
            let mut kept = into.lock().unwrap();
            let room = most.saturating_sub(kept.len());
            kept.extend_from_slice(&part[..count.min(room)]);
        }
        let _ = tell.send(());
    });
    (kept, done)
}

/// A short answer from a program (such as `--version`), without a window.
pub fn output(program: &std::path::Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut run = Command::new(program);
    run.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut process = spawn(&mut run, true).map_err(|e| e.to_string())?;
    let (out, done) = collect(process.child.stdout.take().unwrap(), 20_000);
    let answered = done.recv_timeout(timeout).is_ok();
    process.kill();
    let text = String::from_utf8_lossy(&out.lock().unwrap()).trim().to_string();
    if answered && !text.is_empty() {
        Ok(text)
    } else {
        Err(crate::lang::t("cevap vermedi", "it gave no answer").into())
    }
}

/// The last line with something in it.
pub fn last_line(bytes: &[u8]) -> String {
    let from = bytes.len().saturating_sub(4000);
    let part = &bytes[from..];
    // (Files written by PowerShell are often UTF-16: every other byte is empty.)
    let text = if part.iter().filter(|b| **b == 0).count() * 3 > part.len() {
        String::from_utf8_lossy(&part.iter().copied().filter(|b| *b != 0).collect::<Vec<_>>()).into_owned()
    } else {
        String::from_utf8_lossy(part).into_owned()
    };
    let line = text.split(['\n', '\r']).map(str::trim).rfind(|l| l.chars().any(char::is_alphanumeric)).unwrap_or("");
    line.chars().take(240).collect()
}

/// The end of a file that another program is writing.
pub fn end_of(path: &std::path::Path, most: u64) -> Option<Vec<u8>> {
    use std::io::{Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(most))).ok()?;
    let mut bytes = vec![];
    file.take(most).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// Runs a PowerShell command to its end or until its time is up.
pub fn powershell(command: &str, timeout: Duration, stop: &Stop) -> Result<String, String> {
    powershell_told(command, timeout, stop, &mut |_| {})
}

/// The same; `now` hears twice a second what the command wrote last.
pub fn powershell_told(command: &str, timeout: Duration, stop: &Stop, now: &mut dyn FnMut(&str)) -> Result<String, String> {
    let mut run = if cfg!(windows) {
        let mut run = Command::new("powershell.exe");
        run.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-OutputFormat", "Text", "-Command"])
            .arg(format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; $ProgressPreference='SilentlyContinue'; {command}"));
        run
    } else {
        let mut run = Command::new("sh");
        run.arg("-c").arg(command);
        run
    };
    if let Some(home) = home() {
        run.current_dir(home);
    }
    run.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // A program the command opened may outlive it; Stop closes them all.
    let mut process = spawn(&mut run, false).map_err(|e| format!("PowerShell could not be started: {e}"))?;
    let (out, out_done) = collect(process.child.stdout.take().unwrap(), 400_000);
    let (err, err_done) = collect(process.child.stderr.take().unwrap(), 60_000);
    let until = Instant::now() + timeout;
    let mut ended = None;
    let mut told = Instant::now();
    let code = loop {
        match process.child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) if stop.is_set() => {
                process.kill();
                ended = Some("stopped by the user".to_string());
                break None;
            }
            Ok(None) if Instant::now() > until => {
                process.kill();
                ended = Some(format!("ended after {} seconds without finishing", timeout.as_secs()));
                break None;
            }
            Ok(None) => {
                std::thread::sleep(Duration::from_millis(40));
                if told.elapsed() > Duration::from_millis(500) {
                    told = Instant::now();
                    let line = last_line(&out.lock().unwrap());
                    now(&line);
                }
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    // A program left behind may keep the pipe open: do not wait forever.
    let _ = out_done.recv_timeout(Duration::from_secs(2));
    let _ = err_done.recv_timeout(Duration::from_millis(500));
    let read = |kept: &Arc<Mutex<Vec<u8>>>| String::from_utf8_lossy(&kept.lock().unwrap()).trim().to_string();
    let (out, err) = (read(&out), read(&err));
    let mut told = out;
    if !err.is_empty() {
        told += &format!("\n[errors]\n{err}");
    }
    match (ended, code) {
        (Some(why), _) => Err(format!("{why}\n{told}").trim().to_string()),
        (None, Some(0)) => Ok(if told.trim().is_empty() { "done, no output".into() } else { told.trim().into() }),
        (None, code) => Err(format!("exit code {}\n{told}", code.map_or("unknown".into(), |c| c.to_string()))),
    }
}

pub fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// The place of a CLI: on PATH, or in the known folders of its installers. `.exe` comes before `.cmd`.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let mut folders: Vec<PathBuf> = vec![];
    if name == "copilot" {
        // The app alias is the program itself; the one on PATH is often a .bat wrapper.
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            folders.push(PathBuf::from(local).join("Microsoft/WindowsApps"));
        }
    }
    folders.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    if let Some(home) = home() {
        folders.extend([".local/bin", ".bun/bin", ".claude/local"].map(|f| home.join(f)));
    }
    for (variable, more) in [("APPDATA", "npm"), ("LOCALAPPDATA", "Microsoft/WinGet/Links"), ("LOCALAPPDATA", "agy/bin")] {
        if let Some(base) = std::env::var_os(variable) {
            folders.push(PathBuf::from(base).join(more));
        }
    }
    let endings: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat"] } else { &[""] };
    endings
        .iter()
        .flat_map(|end| folders.iter().map(move |f| f.join(format!("{name}{end}"))))
        // (The aliases in WindowsApps do not say `is_file`: the link itself is looked at.)
        .find(|path| path.is_absolute() && std::fs::symlink_metadata(path).is_ok_and(|m| !m.is_dir()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_last_line_is_found_in_any_encoding() {
        assert_eq!(last_line(b"one\r\ntwo 40%\r\n\r\n---\n"), "two 40%");
        let wide: Vec<u8> = "one\r\nImporting assets\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(last_line(&wide), "Importing assets");
        assert_eq!(last_line(b""), "");
    }

    #[cfg(not(windows))]
    #[test]
    fn a_command_is_ended_by_time_and_by_stop() {
        assert_eq!(powershell("echo a; echo b", Duration::from_secs(5), &Stop::default()).unwrap(), "a\nb");
        assert!(powershell("echo x; exit 3", Duration::from_secs(5), &Stop::default()).unwrap_err().contains("exit code 3"));
        let began = Instant::now();
        assert!(powershell("exec sleep 9", Duration::from_millis(300), &Stop::default()).is_err());
        let stop = Stop::default();
        stop.set();
        assert!(powershell("exec sleep 9", Duration::from_secs(9), &stop).unwrap_err().contains("stopped"));
        assert!(began.elapsed() < Duration::from_secs(6));
    }
}
