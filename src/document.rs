//! Reading documents line by line, so that what is written in a form can be traced back to the place
//! it came from. PDF, Word, Excel and text are read here; scans and photos are read by the text
//! recognition of Windows, which also runs on this computer.

use crate::desktop::pages;
use crate::lang::t;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

pub struct Document {
    pub path: PathBuf,
    /// The lines of each page; an empty page is one whose text could not be read.
    pub pages: Vec<Vec<String>>,
    /// The text was recognised in a picture: single letters may be wrong.
    pub recognised: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// The value stands there. `line` counts from 1.
    Found { page: usize, line: usize, text: String },
    /// Not found in the document: worked out, or made up.
    Doubtful,
    /// The model left it empty; its reason.
    Missing(String),
}

/// The last document read: filling a form asks for it again.
static LAST: Mutex<Option<(SystemTime, Arc<Document>)>> = Mutex::new(None);

const LARGEST: u64 = 100_000_000;

pub fn open(path: &str) -> Result<Arc<Document>, String> {
    let path = PathBuf::from(path);
    let about = std::fs::metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if about.is_dir() || about.len() > LARGEST {
        return Err("that is a folder, or a file too large to read as a document".into());
    }
    let changed = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    if let Some((when, last)) = LAST.lock().unwrap().as_ref() {
        if *when == changed && last.path == path {
            return Ok(last.clone());
        }
    }
    // (The PDF reader may fail badly on a broken file; that must not end the job.)
    let place = path.clone();
    let read = std::panic::catch_unwind(move || pages_of(&place)).unwrap_or_else(|_| Err("the file seems to be broken".into()));
    let (pages, recognised) = read?;
    let document = Arc::new(Document { path, pages, recognised });
    *LAST.lock().unwrap() = Some((changed, document.clone()));
    Ok(document)
}

pub fn kind(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn pages_of(path: &Path) -> Result<(Vec<Vec<String>>, bool), String> {
    let bytes = || std::fs::read(path).map_err(|e| e.to_string());
    match kind(path).as_str() {
        "pdf" => {
            let mut pages: Vec<Vec<String>> = pdf_extract::extract_text_from_mem_by_pages(&bytes()?)
                .map_err(|e| format!("this PDF could not be read: {e}"))?
                .iter()
                .map(|page| lines_of(page))
                .collect();
            let mut recognised = false;
            // (Pages without text are scans.)
            for (n, page) in pages.iter_mut().enumerate().filter(|(_, p)| p.is_empty()).take(30) {
                if let Ok(lines) = pages::picture(path, n + 1).and_then(|p| pages::recognise(&p)) {
                    recognised |= !lines.is_empty();
                    *page = lines;
                }
            }
            Ok((pages, recognised))
        }
        "docx" => Ok((vec![word(&part(&bytes()?, "word/document.xml")?)], false)),
        "xlsx" | "xlsm" => excel(&bytes()?).map(|pages| (pages, false)),
        "png" | "jpg" | "jpeg" => {
            let picture = image::load_from_memory(&bytes()?).map_err(|e| e.to_string())?.into_rgb8();
            Ok((vec![pages::recognise(&picture).unwrap_or_default()], true))
        }
        "doc" | "xls" | "odt" | "rtf" | "ppt" | "pptx" | "heic" | "tif" | "tiff" => {
            Err("this kind of file cannot be read directly: open it in its program and save it as PDF first, or read it with read_ui"
                .into())
        }
        _ => {
            let bytes = bytes()?;
            if bytes.iter().take(4000).any(|b| *b == 0) {
                return Err("that is not a document Kovan can read (PDF, docx, xlsx, png, jpg or text)".into());
            }
            Ok((vec![lines_of(&String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)))], false))
        }
    }
}

fn lines_of(text: &str) -> Vec<String> {
    text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()).collect()
}

/// A file inside a Word or Excel file.
fn part(bytes: &[u8], name: &str) -> Result<String, String> {
    use std::io::Read;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("the file seems to be broken: {e}"))?;
    let file = archive.by_name(name).map_err(|_| format!("{name} is missing in the file"))?;
    let mut text = String::new();
    file.take(80_000_000).read_to_string(&mut text).map_err(|e| e.to_string())?;
    Ok(text)
}

/// The tags and texts of an XML file in turn: (tag as written, the text after it).
fn tags(xml: &str) -> impl Iterator<Item = (&str, &str)> {
    xml.split('<').skip(1).filter_map(|one| one.split_once('>'))
}

fn plain(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn is(tag: &str, name: &str) -> bool {
    tag.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '/']))
}

/// Paragraphs are lines; the cells of a table row stand in one line.
fn word(xml: &str) -> Vec<String> {
    let (mut lines, mut line, mut rows) = (vec![], String::new(), 0);
    for (tag, text) in tags(xml) {
        if is(tag, "w:tr") {
            rows += 1;
        } else if is(tag, "w:t") && !tag.ends_with('/') {
            line += &plain(text);
        } else if is(tag, "w:tab") || is(tag, "w:br") || tag == "/w:tc" || (tag == "/w:p" && rows > 0) {
            line.push(' ');
        } else if tag == "/w:p" || tag == "/w:tr" {
            rows -= i32::from(tag == "/w:tr");
            if rows == 0 {
                lines.push(std::mem::take(&mut line));
            }
        }
    }
    lines.push(line);
    lines_of(&lines.join("\n"))
}

/// Each sheet is a page and each row a line: "A2: Aurora | C2: 84.2".
fn excel(bytes: &[u8]) -> Result<Vec<Vec<String>>, String> {
    let mut shared: Vec<String> = vec![];
    for (tag, text) in tags(&part(bytes, "xl/sharedStrings.xml").unwrap_or_default()) {
        if is(tag, "si") {
            shared.push(String::new());
        } else if is(tag, "t") && !tag.ends_with('/') {
            if let Some(last) = shared.last_mut() {
                *last += &plain(text);
            }
        }
    }
    let mut sheets = vec![];
    for n in 1..=50 {
        let Ok(xml) = part(bytes, &format!("xl/worksheets/sheet{n}.xml")) else { break };
        let (mut lines, mut cells, mut cell, mut by_number) = (vec![], vec![], String::new(), false);
        for (tag, text) in tags(&xml) {
            if is(tag, "c") {
                let of = |key: &str| tag.split_once(&format!(" {key}=\"")).and_then(|(_, r)| r.split('"').next()).unwrap_or("");
                (cell, by_number) = (of("r").to_string(), of("t") == "s");
            } else if (is(tag, "v") || is(tag, "t")) && !text.trim().is_empty() {
                let value =
                    if by_number { text.parse().ok().and_then(|n: usize| shared.get(n)).cloned().unwrap_or_default() } else { plain(text) };
                cells.push(format!("{cell}: {}", value.trim()));
            } else if tag == "/row" && !cells.is_empty() {
                lines.push(cells.join(" | "));
                cells.clear();
            }
        }
        sheets.push(lines);
    }
    if sheets.is_empty() {
        return Err("there is no sheet in that file".into());
    }
    Ok(sheets)
}

impl Document {
    /// The text for the model, each line with its place ("2:14 Total 84.20"), from `page` on.
    pub fn told(&self, page: usize) -> String {
        const MOST: usize = 26_000;
        let mut out = String::new();
        if self.recognised {
            out += "(read from a picture by text recognition: single letters and digits may be wrong)\n";
        }
        for (n, lines) in self.pages.iter().enumerate().skip(page.max(1) - 1) {
            if lines.is_empty() {
                out += &format!("(page {} has no text that can be read; read_document with page={} shows it as a picture)\n", n + 1, n + 1);
            }
            for (l, line) in lines.iter().enumerate() {
                out += &format!("{}:{} {line}\n", n + 1, l + 1);
            }
            if out.len() > MOST && n + 1 < self.pages.len() {
                out += &format!("… {} pages in all: go on with page={}", self.pages.len(), n + 2);
                break;
            }
        }
        out
    }

    /// Where a value really stands. The line the model named is looked at first, then the whole document.
    pub fn source(&self, value: &str, named: Option<(usize, usize)>) -> Source {
        let at = |page: usize, line: usize| {
            let text = self.pages.get(page.checked_sub(1)?)?.get(line.checked_sub(1)?)?;
            stands_in(value, text).then(|| Source::Found { page, line, text: text.clone() })
        };
        if let Some(found) = named.and_then(|(page, line)| at(page, line)) {
            return found;
        }
        // (A single digit or letter stands everywhere: elsewhere it proves nothing.)
        if value.chars().filter(|c| c.is_alphanumeric()).count() >= 3 {
            let all = self.pages.iter().enumerate().flat_map(|(p, lines)| (0..lines.len()).map(move |l| (p + 1, l + 1)));
            let near = |(p, l): &(usize, usize)| named.map_or(0, |(page, line)| p.abs_diff(page) * 10_000 + l.abs_diff(line));
            if let Some(found) = all.filter_map(|spot| at(spot.0, spot.1).map(|f| (near(&spot), f))).min_by_key(|(far, _)| *far) {
                return found.1;
            }
        }
        Source::Doubtful
    }
}

/// "2:14", "page 2 line 14" -> (2, 14).
pub fn place(text: &str) -> Option<(usize, usize)> {
    let numbers: Vec<usize> = text.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
    match numbers[..] {
        [page, line, ..] => Some((page, line)),
        _ => None,
    }
}

pub(crate) fn letters(text: &str) -> String {
    let low: String = text
        .chars()
        .flat_map(|c| match c {
            'İ' | 'I' | 'ı' => vec!['i'],
            c => c.to_lowercase().collect(),
        })
        .collect();
    low.chars().filter(|c| c.is_alphanumeric()).collect()
}

const MONTHS: [(&str, u32); 24] = [
    ("ocak", 1),
    ("subat", 2),
    ("mart", 3),
    ("nisan", 4),
    ("mayis", 5),
    ("haziran", 6),
    ("temmuz", 7),
    ("agustos", 8),
    ("eylul", 9),
    ("ekim", 10),
    ("kasim", 11),
    ("aralik", 12),
    ("january", 1),
    ("february", 2),
    ("march", 3),
    ("april", 4),
    ("may", 5),
    ("june", 6),
    ("july", 7),
    ("august", 8),
    ("september", 9),
    ("october", 10),
    ("november", 11),
    ("december", 12),
];

/// The dates in a text: year, month and day, in whatever order and form they are written.
/// 03/04/2026 can be read in two ways: then it is `false` with the numbers as they stand, and equals only its like.
fn dates(text: &str) -> Vec<(bool, [u32; 3])> {
    let ascii: String = text
        .chars()
        .map(|c| match c {
            'ş' | 'Ş' => 's',
            'ı' | 'İ' => 'i',
            'ğ' | 'Ğ' => 'g',
            'ü' | 'Ü' => 'u',
            'ö' | 'Ö' => 'o',
            'ç' | 'Ç' => 'c',
            c => c,
        })
        .collect();
    // Each word as a number (a month's name is 100,000 and its number), and whether a dot follows it.
    let words: Vec<(u32, bool)> = ascii
        .to_lowercase()
        .split_inclusive(|c: char| !c.is_alphanumeric())
        .map(|w| (w.trim_end_matches(|c: char| !c.is_alphanumeric()), w.ends_with('.')))
        .filter(|(w, _)| !w.is_empty())
        .map(|(w, dot)| {
            let month = || MONTHS.iter().find(|(name, _)| *name == w).map(|(_, n)| 100_000 + n);
            (w.parse().ok().or_else(month).unwrap_or(u32::MAX), dot)
        })
        .collect();
    let named = |n: u32| (100_001..=100_012).contains(&n).then(|| n - 100_000);
    words
        .windows(3)
        .filter_map(|three| {
            let at = three.iter().position(|(n, _)| (1900..2200).contains(n))?;
            let (one, two) = (three[usize::from(at == 0)].0, three[if at == 2 { 1 } else { 2 }].0);
            let dotted = three[0].1 && three[1].1;
            let (sure, month, day) = match (named(one), named(two)) {
                (Some(month), _) => (true, month, two),
                (_, Some(month)) => (true, month, one),
                _ if one > 12 => (true, two, one),
                _ if two > 12 || at == 0 => (true, one, two),
                _ if dotted => (true, two, one),
                _ => (one == two, one, two),
            };
            ((1..=12).contains(&month) && (1..=31).contains(&day)).then_some((sure, [three[at].0, month, day]))
        })
        .collect()
}

/// The amounts in a text, in cents: "1.314,60", "1,314.60" and "1314.6" are the same.
fn amounts(text: &str) -> Vec<u128> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .map(|w| w.trim_matches(['.', ',']))
        .filter(|w| w.contains(|c: char| c.is_ascii_digit()) && w.len() < 25)
        .filter_map(|word| {
            // The last mark is the decimal one if one or two digits follow it.
            let (whole, cents) = match word.rfind(['.', ',']) {
                Some(at) if word.len() - at - 1 <= 2 => (&word[..at], &word[at + 1..]),
                _ => (word, ""),
            };
            let whole: u128 = whole.replace(['.', ','], "").parse().ok()?;
            let cents: u128 = format!("{cents:0<2}").parse().ok()?;
            Some(whole * 100 + cents)
        })
        .collect()
}

/// Does the value stand in the line, however it is spelled there.
fn stands_in(value: &str, line: &str) -> bool {
    let (small, large) = (letters(value), letters(line));
    if small.is_empty() {
        return false;
    }
    let dated = dates(value);
    if !dated.is_empty() {
        return dates(line).iter().any(|d| dated.contains(d));
    }
    let figures = !value.contains(char::is_alphabetic);
    if figures {
        // (A number is not found inside a longer one: 100 does not stand in 2100.)
        let whole =
            |text: &str| -> Vec<String> { text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(letters).collect() };
        let (part, all) = (whole(value), whole(line));
        let runs = (0..all.len()).any(|from| {
            let mut so_far = String::new();
            all[from..].iter().any(|w| {
                so_far += w;
                so_far == part.concat()
            })
        });
        let sums = amounts(value);
        return runs || (sums.len() == 1 && amounts(line).contains(&sums[0]));
    }
    large.contains(&small)
}

/// A page as a picture for the model, where its text cannot be read.
pub fn picture(document: &Document, page: usize) -> Result<image::RgbImage, String> {
    match kind(&document.path).as_str() {
        "pdf" => pages::picture(&document.path, page),
        "png" | "jpg" | "jpeg" => image::open(&document.path).map(|p| p.into_rgb8()).map_err(|e| e.to_string()),
        _ => Err(t("bu belgenin resmi alınamaz", "there is no picture of this kind of document").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_found_however_it_is_spelled() {
        assert!(stands_in("1314.60", "Toplam: 1.314,60 TL") && stands_in("1,314.6", "Toplam: 1.314,60 TL"));
        assert!(stands_in("2026-12-28", "Son ödeme 28.12.2026") && stands_in("28/12/2026", "Due 28 December 2026"));
        assert!(stands_in("12.12.2026", "Tarih: 12 Aralık 2026"));
        assert!(stands_in("2026-04-03", "Tarih 03.04.2026") && !stands_in("2026-03-04", "Tarih 03.04.2026"));
        assert!(stands_in("03/04/2026", "Date 03/04/2026") && !stands_in("04/03/2026", "Date 03/04/2026"));
        assert!(!stands_in("2026-04-03", "Date 03/04/2026") && !stands_in("2026-03-04", "Date 03/04/2026")); // (either may be meant)
        assert!(stands_in("2026-04-03", "April 3, 2026") && stands_in("04/13/2026", "13.04.2026"));
        assert!(
            stands_in("AURORA ENERJİ", "Aurora Enerji A.Ş.")
                && stands_in("TR330006100519786457841326", "IBAN: TR33 0006 1005 1978 6457 8413 26")
        );
        assert!(stands_in("1234567890", "Vergi No 1234567890"));
        assert!(!stands_in("100", "Tutar 2100") && !stands_in("28.12.2026", "28.11.2026") && !stands_in("84.20", "842"));
        assert!(!stands_in("", "x") && !stands_in("-", "x"));
    }

    #[test]
    fn the_named_line_is_checked_and_put_right() {
        let page = |lines: &[&str]| lines.iter().map(|l| l.to_string()).collect::<Vec<_>>();
        let document = Document {
            path: "a.txt".into(),
            pages: vec![page(&["Invoice AUR-187", "Net 219,10", "Total 1.314,60"]), page(&["Total 1.314,60"])],
            recognised: false,
        };
        let found = |page, line, text: &str| Source::Found { page, line, text: text.into() };
        assert_eq!(document.source("AUR-187", Some((1, 1))), found(1, 1, "Invoice AUR-187"));
        assert_eq!(document.source("1314.60", Some((1, 1))), found(1, 3, "Total 1.314,60"));
        assert_eq!(document.source("1500.00", Some((1, 3))), Source::Doubtful);
        assert_eq!(document.source("1", None), Source::Doubtful);
        assert_eq!((place("2:14"), place("page 1, line 3"), place("top")), (Some((2, 14)), Some((1, 3)), None));
        assert!(document.told(2).starts_with("2:1 Total"));
    }

    #[test]
    fn office_files_are_read_by_line() {
        let xml = "<w:p><w:r><w:t>Ada &amp; Co</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t xml:space=\"preserve\">Total </w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>84,20</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>";
        assert_eq!(word(xml), ["Ada & Co", "Total 84,20"]);
    }
}
