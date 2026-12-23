//! Filling a form from a document. The model says which field gets which value and where it read it;
//! Kovan looks for the value in the document itself, shows the user every field with its source, and
//! writes what the user approved. It never sends the form.

use super::*;
use crate::document::{self, Document, Source};
use std::path::PathBuf;

/// The form as the user sees it before anything is written.
pub struct FormAsk {
    /// The name of the agent asking, if it is another one.
    pub who: Option<String>,
    pub document: PathBuf,
    /// The site or program the form is in.
    pub place: String,
    /// The text was recognised in a picture.
    pub recognised: bool,
    pub rows: Vec<Row>,
    /// The values as they should be written, in the order of the rows; an empty one is left alone.
    /// `None`: nothing is filled in.
    pub reply: Sender<Option<Vec<String>>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: String,
    pub value: String,
    pub source: Source,
}

#[derive(Clone, Copy)]
enum Spot {
    Web(usize),
    Element(usize),
    Point(i32, i32),
}

const MOST: usize = 80;

/// A row of the card: the value the model gives, checked against the document.
fn row_of(document: &Document, field: &Value, label: String) -> Row {
    let get = |key: &str| field[key].as_str().unwrap_or("").trim().to_string();
    let value = match &field["value"] {
        Value::Number(n) => n.to_string(),
        _ => get("value"),
    };
    let source =
        if value.is_empty() { Source::Missing(clip(&get("note"), 200)) } else { document.source(&value, document::place(&get("source"))) };
    Row { label, value, source }
}

impl Hands {
    pub(super) fn read_document(&mut self, args: &Value) -> Result<(String, Option<Shot>), String> {
        let document = document::open(text(args, "path")?)?;
        let page = number(args, "page").unwrap_or(1.0).max(1.0) as usize;
        let lines = document.pages.get(page - 1).ok_or_else(|| format!("it has {} page(s)", document.pages.len()))?;
        let asked = args["picture"] == true;
        if asked || (lines.is_empty() && (args.get("page").is_some() || document.pages.len() == 1)) {
            let (shot, _) = desktop::make_shot(document::picture(&document, page)?)?;
            return Ok((format!("page {page} of {} as a picture; its text could not be used", document.pages.len()), Some(shot)));
        }
        Ok((document.told(page), None))
    }

    pub(super) fn fill_form(&mut self, args: &Value) -> Result<String, String> {
        let document = document::open(text(args, "document")?)?;
        let on_page = match text(args, "where")? {
            "web" => true,
            "window" => false,
            _ => return Err("where is web or window".into()),
        };
        let fields = args["fields"].as_array().filter(|f| !f.is_empty()).ok_or("fields is missing")?;
        if fields.len() > MOST {
            return Err(format!("at most {MOST} fields at a time: fill the form in parts"));
        }
        let (mut spots, mut rows, mut place) = (vec![], vec![], String::new());
        for field in fields {
            let (spot, name, here) = self.spot_of(field, on_page)?;
            let label = Some(field["label"].as_str().unwrap_or("").trim()).filter(|l| !l.is_empty()).unwrap_or(&name);
            rows.push(row_of(&document, field, clip(label, 120)));
            spots.push(spot);
            if place.is_empty() {
                place = here;
            } else if !here.is_empty() && place != here {
                return Err(format!("those fields are in different programs ({place} and {here}): fill them one form at a time"));
            }
        }
        if on_page {
            place = crate::web::check(false, &self.stop)?.1;
        }
        let sure = !document.recognised && rows.iter().all(|r| matches!(r.source, Source::Found { .. }));
        let quiet = sure && !self.rules.guest && *self.rules.mode.lock().unwrap() == Mode::FullAuto;
        let wanted: Vec<String> = rows.iter().map(|r| r.value.clone()).collect();
        let values = if quiet { wanted.clone() } else { self.show_form(&document, place.clone(), rows.clone())? };
        let doubtful = rows.iter().filter(|r| r.source == Source::Doubtful).count();
        store::log(
            "form",
            json!({"place": place, "fields": rows.len(), "asked": !quiet, "not_in_document": doubtful, "changed": values.iter().zip(&wanted).filter(|(a, b)| a != b).count()}),
        );
        let mut told = vec![];
        let mut written = 0;
        for (n, spot) in spots.iter().enumerate() {
            let (value, label) = (values.get(n).map_or("", |v| v.trim()), &rows[n].label);
            if self.stop.is_set() {
                return Err(format!("the user stopped this work after {written} field(s): end now"));
            }
            let by_user = if value == wanted[n] { "" } else { " (the user changed or gave this value: leave it as it is)" };
            told.push(if value.is_empty() {
                format!("{label}: left empty, the user knows")
            } else {
                match self.write_at(*spot, value) {
                    Ok(said) if said.contains("BUT THE FIELD") => format!("{label}: written, but it may hold something else now: check it"),
                    Ok(_) => {
                        written += 1;
                        format!("{label}: written{by_user}")
                    }
                    Err(why) => format!("{label}: NOT written: {why}{by_user}"),
                }
            });
        }
        Ok(format!(
            "{written} of {} fields written. Look at the form once to see that it took them; it is not sent, and sending it is a step of its own that the user must have asked for.\n{}",
            rows.len(),
            told.join("\n")
        ))
    }

    /// Where a field is, its own name, and the program it is in. An error if it must not be written to.
    fn spot_of(&self, field: &Value, on_page: bool) -> Result<(Spot, String, String), String> {
        if on_page {
            let number = need(field, "element")? as usize;
            return Ok((Spot::Web(number), crate::web::about(number, &self.stop)?.name, String::new()));
        }
        let (spot, target) = match number(field, "element") {
            Some(n) => (Spot::Element(n as usize), self.desktop.target_of_element(n as usize)),
            None => {
                let (x, y) = self.point(field, "x", "y")?;
                (Spot::Point(x, y), self.desktop.target_at(Some((x, y))))
            }
        };
        if let Spot::Element(n) = spot {
            self.desktop.element_name(n).ok_or("there is no such element: call read_ui again")?;
        }
        if policy::runs_what_is_typed(&target) {
            return Err("that is a window where commands are run, not a form".into());
        }
        Ok((spot, target.element, target.process))
    }

    fn show_form(&mut self, document: &Document, place: String, rows: Vec<Row>) -> Result<Vec<String>, String> {
        let (reply, answer) = channel();
        let before = desktop::remember_foreground();
        let (path, recognised) = (document.path.clone(), document.recognised);
        (self.sink)(Event::Form(FormAsk { who: None, document: path, place, recognised, rows, reply }));
        desktop::raise_self();
        let said = self.wait_for(answer);
        if self.stop.is_set() {
            return Err("the user stopped this work: end now".into());
        }
        desktop::back_to(before);
        match said {
            Some(Some(values)) => Ok(values),
            Some(None) => Err("the user did not want the form filled in. Do not try it another way; go on with the rest or ask".into()),
            None => Err("nobody is here to check the form: stop and say that it waits for the user".into()),
        }
    }

    fn write_at(&mut self, spot: Spot, value: &str) -> Result<String, String> {
        let stop = self.stop.clone();
        // (In a program a line feed would press Enter, and that could send the form.)
        let line = value.split_whitespace().collect::<Vec<_>>().join(" ");
        match spot {
            Spot::Web(n) => crate::web::write(n, value, false, &stop),
            Spot::Element(n) => self.desktop.set_text(n, &line, &stop),
            Spot::Point(x, y) => {
                self.desktop.click(x, y, "left", false, &stop)?;
                self.desktop.press_keys("ctrl+a", 1, &line, &stop)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invoice() -> String {
        let file = std::env::temp_dir().join(format!("kovan-form-{}-{:?}.txt", std::process::id(), std::thread::current().id()));
        std::fs::write(&file, "Aurora Energy Ltd\nInvoice AUR-187   Due 28.12.2026\nTotal: 1,314.60\n").unwrap();
        file.display().to_string()
    }

    fn fill(mode: Mode, fields: Value, answer: impl Fn(&FormAsk) -> Option<Vec<String>> + Send + Sync + 'static) -> (Reply, Vec<Row>) {
        let rules = Rules::default();
        *rules.mode.lock().unwrap() = mode;
        let seen: Arc<Mutex<Vec<Row>>> = Arc::default();
        let shown = seen.clone();
        let session = Session::start(
            rules,
            Stop::default(),
            Arc::new(move |event| {
                if let Event::Form(ask) = event {
                    *shown.lock().unwrap() = ask.rows.clone();
                    let _ = ask.reply.send(answer(&ask));
                }
            }),
        );
        let file = invoice();
        let reply = session.call("fill_form", json!({"document": file, "where": "window", "fields": fields}));
        let _ = std::fs::remove_file(file);
        let rows = seen.lock().unwrap().clone();
        (reply, rows)
    }

    #[test]
    fn every_field_is_shown_with_its_source() {
        let fields = json!([
            {"element": 1, "label": "Total", "value": "1314.60", "source": "1:1"},
            {"element": 1, "label": "Tax", "value": "219.10", "source": "1:3"},
            {"element": 1, "label": "Phone", "value": "", "note": "not in the invoice"}
        ]);
        let (reply, rows) = fill(Mode::Balanced, fields, |ask| {
            let mut values: Vec<String> = ask.rows.iter().map(|r| r.value.clone()).collect();
            values[1].clear();
            values[2] = "555".into();
            Some(values)
        });
        assert_eq!(rows[0].source, Source::Found { page: 1, line: 3, text: "Total: 1,314.60".into() });
        assert_eq!(rows[1].source, Source::Doubtful);
        assert_eq!(rows[2].source, Source::Missing("not in the invoice".into()));
        assert!(reply.ok && reply.text.starts_with("2 of 3") && !reply.text.contains("555"), "{}", reply.text);
    }

    #[test]
    fn full_auto_asks_only_about_what_is_not_in_the_document() {
        let sure = json!([{"element": 1, "value": "AUR-187", "source": "1:2"}, {"element": 1, "value": "2026-12-28", "source": "1:2"}]);
        let (reply, rows) = fill(Mode::FullAuto, sure, |_| None);
        assert!(reply.ok && rows.is_empty(), "{}", reply.text);
        let (reply, rows) = fill(Mode::FullAuto, json!([{"element": 1, "value": "AUR-188", "source": "1:2"}]), |_| None);
        assert!(!reply.ok && rows.len() == 1 && reply.text.contains("did not want"), "{}", reply.text);
    }
}
