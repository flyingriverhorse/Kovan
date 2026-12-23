//! The language of the interface. Every text is written in both languages where it is used.

use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// "tr", "en" or empty: the language of Windows (English if it is not Turkish).
pub fn choose(language: &str) {
    let english = match language {
        "tr" => false,
        "en" => true,
        _ => !crate::desktop::speaks_turkish(),
    };
    ENGLISH.store(english, Ordering::Relaxed);
}

pub fn t(turkish: &'static str, english_text: &'static str) -> &'static str {
    if english() {
        english_text
    } else {
        turkish
    }
}

#[macro_export]
macro_rules! tr {
    ($tr:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::lang::english() { format!($en $(, $arg)*) } else { format!($tr $(, $arg)*) }
    };
}
