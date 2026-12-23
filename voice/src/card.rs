//! Whisper on the graphics card. `kovan-card.dll` (from `voice/card`) is loaded only when it is wanted: on a
//! computer without Vulkan it cannot be, and Kovan listens with the processor.

#[cfg(windows)]
pub use real::{ahead, Card};

#[cfg(windows)]
mod real {
    use std::ffi::{c_char, c_void, CString};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    type Open = unsafe extern "C" fn(*const u16, *mut c_char, i32) -> *mut c_void;
    type Hear = unsafe extern "C" fn(*mut c_void, *const f32, i32, *const c_char, *mut c_char, i32, *mut c_char, i32) -> i32;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(library: *mut c_void, name: *const c_char) -> *mut c_void;
        fn GetCurrentProcess() -> *mut c_void;
        fn SetPriorityClass(process: *mut c_void, class: u32) -> i32;
    }

    /// Lets the voice go a little ahead of other programs: with a busy processor it would lag behind the talk.
    pub fn ahead() {
        const ABOVE_NORMAL: u32 = 0x8000;
        // SAFETY: the handle is this process's own and needs no closing.
        unsafe { SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL) };
    }

    pub struct Card {
        ear: *mut c_void,
        hear: Hear,
        pub name: String,
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    fn text(bytes: &[u8]) -> String {
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).trim().to_string()
    }

    impl Card {
        pub fn open(model: &Path) -> Result<Card, String> {
            const BESIDE_IT_AND_SYSTEM: u32 = 0x100 | 0x800;
            let library = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("kovan-card.dll");
            let mut name = [0u8; 256];
            // SAFETY: the texts end with zero and outlive the calls; the two functions have the types they are given
            // in voice/card/card.cpp; the library is never unloaded.
            unsafe {
                let library = LoadLibraryExW(wide(&library).as_ptr(), std::ptr::null_mut(), BESIDE_IT_AND_SYSTEM);
                if library.is_null() {
                    return Err(format!("kovan-card.dll: {}", std::io::Error::last_os_error()));
                }
                let (open, hear) = (GetProcAddress(library, c"kovan_open".as_ptr()), GetProcAddress(library, c"kovan_hear".as_ptr()));
                if open.is_null() || hear.is_null() {
                    return Err("kovan-card.dll is another version".into());
                }
                let (open, hear) = (std::mem::transmute::<*mut c_void, Open>(open), std::mem::transmute::<*mut c_void, Hear>(hear));
                let ear = open(wide(model).as_ptr(), name.as_mut_ptr().cast(), name.len() as i32);
                if ear.is_null() {
                    return Err(text(&name));
                }
                Ok(Card { ear, hear, name: text(&name) })
            }
        }

        /// The language and the text.
        pub fn hear(&self, sound: &[f32], language: &str) -> Result<(String, String), String> {
            let language = CString::new(language).map_err(|e| e.to_string())?;
            let (mut found, mut said) = ([0u8; 16], vec![0u8; 16 * 1024]);
            // SAFETY: `ear` came from the same library, and the sizes are those of the buffers.
            let code = unsafe {
                (self.hear)(
                    self.ear,
                    sound.as_ptr(),
                    sound.len() as i32,
                    language.as_ptr(),
                    found.as_mut_ptr().cast(),
                    found.len() as i32,
                    said.as_mut_ptr().cast(),
                    said.len() as i32,
                )
            };
            if code == 0 {
                Ok((text(&found), text(&said)))
            } else {
                Err(format!("{code} {}", text(&said)))
            }
        }
    }
}

#[cfg(not(windows))]
pub struct Card {
    pub name: String,
}

#[cfg(not(windows))]
impl Card {
    pub fn open(_: &std::path::Path) -> Result<Card, String> {
        Err("only on Windows".into())
    }
    pub fn hear(&self, _: &[f32], _: &str) -> Result<(String, String), String> {
        Err("only on Windows".into())
    }
}

#[cfg(not(windows))]
pub fn ahead() {}
