//! The model sets up a lookout and goes: from then on this computer looks by itself.

use super::*;
use crate::lookout::{self, Order, Then, When};

impl Hands {
    pub(super) fn set_lookout(&mut self, args: &Value) -> Result<String, String> {
        if self.rules.guest || !lookout::open() {
            return Err("lookouts work only for jobs in Kovan's own window".into());
        }
        let word = |key: &str| args[key].as_str().unwrap_or("").trim().to_string();
        let when = match word("when").as_str() {
            "still" => When::Still(number(args, "seconds").unwrap_or(45.0).clamp(10.0, 3600.0) as u32),
            "changes" => When::Changes,
            "words_appear" => When::Words { words: word("words"), gone: false },
            "words_go" => When::Words { words: word("words"), gone: true },
            "number_above" => When::Number { above: true, than: need(args, "number")? },
            "number_below" => When::Number { above: false, than: need(args, "number")? },
            "download_ends" => When::Download(word("folder")),
            "program_closes" => When::Closed(word("program")),
            other => return Err(format!("when cannot be \"{other}\"")),
        };
        let then = match word("then").as_str() {
            "tell" => Then::Tell,
            "job" => Then::Job(word("job")),
            "shutdown" => Then::Shutdown,
            "sleep" => Then::Sleep,
            other => return Err(format!("then cannot be \"{other}\"")),
        };
        let mut read = String::new();
        let place = if when.needs_place() {
            let (from, to) = (self.point(args, "x", "y")?, self.point(args, "to_x", "to_y")?);
            let place = desktop::place_at(from, to)?;
            let picture = desktop::look_at(&place).map_err(|(why, _)| why)?;
            if matches!(when, When::Words { .. } | When::Number { .. }) {
                read = format!(
                    " It reads there now: \"{}\". If that is not the right text, set it up again with a better place.",
                    clip(&lookout::read(&picture)?, 300)
                );
            }
            Some(place)
        } else {
            None
        };
        lookout::add(Order { name: clip(&word("name"), 60), place, when, then })?;
        Ok(format!("it is watched now, without you.{read} End your turn: do not wait or look yourself. It lasts while Kovan is open; the user sees it in the sidebar and can stop it there."))
    }
}
