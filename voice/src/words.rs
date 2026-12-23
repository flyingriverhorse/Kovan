//! Small decisions about the text that was heard.

use std::time::Duration;

pub fn plain(text: &str) -> Vec<String> {
    let lower: String = text
        .chars()
        .flat_map(|c| match c {
            'I' => vec!['ı'],
            'İ' => vec!['i'],
            c => c.to_lowercase().collect(),
        })
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    lower.split_whitespace().map(String::from).collect()
}

/// Is it our own voice coming back from the speaker: most of what was heard is in what was just said.
pub fn is_echo(heard: &str, spoken: &str) -> bool {
    let (heard, spoken) = (plain(heard), plain(spoken));
    if heard.is_empty() {
        return true;
    }
    let same = heard.iter().filter(|w| spoken.contains(w)).count();
    same as f32 / heard.len() as f32 >= 0.6
}

/// Is it enough to interrupt: a single word may be noise, "dur" (stop) is not.
pub fn cuts_in(heard: &str, any: bool) -> bool {
    let words = plain(heard);
    let Some(first) = words.first() else { return false };
    let stops = ["dur", "durdur", "sus", "stop", "bekle", "wait", "yeter", "enough", "iptal", "cancel"].contains(&first.as_str());
    stops || (any && (words.len() >= 2 || ["tamam", "hayır", "evet", "no", "yes", "okay"].contains(&first.as_str())))
}

/// How much silence after this ends the sentence: none after "stop", more if it breaks off in the middle.
pub fn wait_after(text: &str, pause: Duration) -> Duration {
    let words = plain(text);
    if !words.is_empty() && words.iter().all(|w| ["dur", "durdur", "sus", "iptal", "stop", "cancel"].contains(&w.as_str())) {
        Duration::ZERO
    } else if goes_on(text) {
        pause.max(Duration::from_secs(4))
    } else {
        pause
    }
}

/// Does it break off in the middle, so that more is to come: "Chrome'u aç ve", "Şey...", "internete girip".
/// Whisper ends a whole sentence with a full stop nearly always, and half of one often not.
fn goes_on(text: &str) -> bool {
    let text = text.trim_end();
    let words = plain(text);
    let last = words.last().map_or("", String::as_str);
    if words.is_empty() || words.len() == 1 && ["evet", "hayır", "tamam", "yes", "no", "okay"].contains(&last) {
        return false;
    }
    !text.trim_end_matches(['"', '”', '’', ')']).ends_with(['.', '!', '?'])
        || text.ends_with("...")
        || [
            "ve", "veya", "ama", "fakat", "ancak", "çünkü", "yani", "şey", "hani", "mesela", "ile", "için", "eee", "ııı", "and", "or",
            "but", "because", "so", "the", "a", "to", "with", "um", "uh",
        ]
        .contains(&last)
}

/// In silence or noise Whisper invents sentences left over from subtitle sites.
pub fn made_up(text: &str) -> bool {
    let words = plain(text).join(" ");
    words.is_empty()
        || [
            "altyazı",
            "altyazı m k",
            "abone ol",
            "abone olmayı unutmayın",
            "izlediğiniz için teşekkürler",
            "izlediğiniz için teşekkür ederim",
            "dinlediğiniz için teşekkürler",
            "thank you for watching",
            "thanks for watching",
            "subtitles by the amara org community",
            "bir sonraki videoda görüşmek üzere",
            "you",
            "bye",
            "müzik",
            "alkış",
            "thank you",
            "teşekkürler",
            "teşekkür ederim",
        ]
        .contains(&words.as_str())
        || words.starts_with("altyazı") && words.len() < 24
}

/// "Show it. Show it." or a repetition cut off at the end: the second one is dropped.
pub fn without_repeat(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    for (at, _) in text.match_indices(['.', '!', '?']) {
        let (one, rest) = (&text[..=at], text[at + 1..].trim());
        let (a, b) = (plain(one).join(" "), plain(rest).join(" "));
        if b.chars().count() >= 8 && (a.starts_with(&b) || b.starts_with(&a) && a.chars().count() >= 8 && b.len() <= a.len() * 3) {
            return one.to_string();
        }
    }
    text
}

/// The language of a sentence to be spoken.
pub fn language_of(text: &str, usual: &str) -> &'static str {
    let words = plain(text);
    if text.chars().any(|c| "ğĞşŞıİçÇöÖüÜ".contains(c)) {
        return "tr";
    }
    let count = |list: &[&str]| words.iter().filter(|w| list.contains(&w.as_str())).count();
    let en = count(&[
        "the", "is", "a", "to", "and", "of", "you", "i", "it", "in", "on", "for", "your", "have", "are", "this", "that", "okay", "done",
        "opened", "what", "with", "now", "ı", "ıt", "ıs", "ın",
    ]);
    let tr = count(&[
        "bir", "ve", "bu", "tamam", "ne", "var", "mi", "de", "da", "ile", "evet", "daha", "olarak", "hemen", "bitti", "tamamen", "dosya",
        "ekran", "oldu", "ben", "sen", "yok", "sonra",
    ]);
    if en > tr {
        "en"
    } else if tr > en || usual != "en" {
        "tr"
    } else {
        "en"
    }
}

/// The leading "Hey Kovan" and what is left. The name may be spelled otherwise (Koven, Coven, Koban…).
fn call(text: &str) -> Option<&str> {
    let low = |w: &str| w.to_lowercase().chars().filter(|c| c.is_alphabetic()).collect::<String>();
    let named = |name: &str| {
        name.starts_with(['k', 'c', 'g'])
            && name.ends_with(['n', 'm'])
            && name.contains(['v', 'b', 'w'])
            && (4..=8).contains(&name.chars().count())
            && !["kevin", "kelvin", "calvin", "gavin", "caban", "çoban", "kaban"].contains(&name)
    };
    let (first, rest) = text.trim().split_once(char::is_whitespace).unwrap_or((text.trim(), ""));
    let hey = low(first);
    // "Heykovan, müziği aç" (Hey Kovan, play the music)
    if ["hey", "hej"].iter().any(|h| hey.strip_prefix(h).is_some_and(named)) {
        return Some(rest.trim());
    }
    let (second, rest) = rest.trim().split_once(char::is_whitespace).unwrap_or((rest.trim(), ""));
    (matches!(hey.as_str(), "hey" | "hei" | "hej" | "ey" | "hay" | "he" | "heey" | "hi") && named(&low(second))).then(|| rest.trim())
}

pub fn is_call(text: &str) -> bool {
    call(text).is_some()
}

/// "Hey Kovan, müziği aç" -> "müziği aç".
pub fn without_call(text: &str) -> String {
    call(text).unwrap_or(text.trim()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echo_and_cutting_in() {
        let spoken = "Birinci cümle budur ve oldukça uzun sürer.";
        assert!(is_echo("birinci cümle budur ve", spoken));
        assert!(!is_echo("tamam yeter artık ekrana bak", spoken));
        assert!(cuts_in("Dur!", false) && cuts_in("müziği aç", true));
        assert!(!cuts_in("hım", true) && !cuts_in("müziği aç", false) && !cuts_in("", true));
    }

    #[test]
    fn whispers_inventions_are_dropped() {
        assert!(made_up("Altyazı M.K.") && made_up(" ...") && made_up("Thank you."));
        assert!(!made_up("Teşekkürler, şimdi de müziği aç") && !made_up("Altyazıları aç lütfen, film izliyorum"));
        assert_eq!(without_repeat("Dosyayı göster. Dosyayı gös"), "Dosyayı göster.");
        assert_eq!(without_repeat("Chrome'u aç. Sonra müzik çal."), "Chrome'u aç. Sonra müzik çal.");
    }

    #[test]
    fn what_breaks_off_is_waited_for() {
        let wait = |text: &str| wait_after(text, Duration::from_millis(1500)).as_millis();
        for text in
            ["Şimdi senden internete girip", "Chrome'u aç ve", "Şey...", "Önce indirilenleri aç,", "Bunu yap çünkü.", "Open the", "Bir de…"]
        {
            assert_eq!(wait(text), 4000, "{text}");
        }
        for text in ["Chrome'u aç.", "Kaç test var?", "“Müziği aç.”", "Open the folder.", "Evet", ""] {
            assert_eq!(wait(text), 1500, "{text}");
        }
        assert_eq!((wait("Dur"), wait("Dur, dur!"), wait("Stop.")), (0, 0, 0));
        assert_eq!(wait_after("Şey...", Duration::from_secs(5)).as_secs(), 5);
    }

    #[test]
    fn languages() {
        assert_eq!(language_of("Tamam, bakıyorum.", "tr"), "tr");
        assert_eq!(language_of("I opened the folder for you.", "tr"), "en");
        assert_eq!(language_of("Tamam.", "en"), "tr");
        assert_eq!(language_of("Chrome", "tr"), "tr");
    }

    #[test]
    fn the_call_is_not_part_of_the_job() {
        for (said, left) in [
            ("Hey Kovan, müziği aç.", "müziği aç."),
            ("Hey Koven!", ""),
            ("Heykovan müziği aç", "müziği aç"),
            ("Hej kovan!", ""),
            ("Heyecandan konuşamadım", "Heyecandan konuşamadım"),
            ("Hey Coven open my downloads", "open my downloads"),
            ("Kovan klasörünü aç", "Kovan klasörünü aç"),
            ("Hey dostum nasılsın", "Hey dostum nasılsın"),
            ("Hey Kevin, how are you?", "Hey Kevin, how are you?"),
            ("Hey, kovayı ver", "Hey, kovayı ver"),
            ("Hey Volkan!", "Hey Volkan!"),
        ] {
            assert_eq!(without_call(said), left);
        }
    }
}
