//! Many files at once: the whole list is shown before anything is touched, and can be undone afterwards.

use super::*;
use crate::files::{self, Kind, Op};

/// The list as the user sees it. The answer says which rows to do; `None`: none of it.
pub struct PlanAsk {
    pub who: Option<String>,
    pub title: String,
    pub ops: Vec<Op>,
    pub reply: Sender<Option<Vec<bool>>>,
}

impl Hands {
    pub(super) fn plan_files(&mut self, args: &Value) -> Result<String, String> {
        let actions = args["actions"].as_array().filter(|a| !a.is_empty()).ok_or("actions is missing")?;
        let ops = files::plan(actions)?;
        let title = clip(args["title"].as_str().unwrap_or("").trim(), 160);
        // It can be undone: on Full auto it is done straight away.
        let quiet = !self.rules.guest && *self.rules.mode.lock().unwrap() == Mode::FullAuto;
        let all = ops.len();
        let ticks = if quiet { vec![true; all] } else { self.show_plan(&title, ops.clone())? };
        let (mut wanted, mut left) = (vec![], vec![]);
        for (n, op) in ops.into_iter().enumerate() {
            if ticks.get(n) == Some(&true) {
                wanted.push(op)
            } else {
                left.push(op)
            }
        }
        if wanted.is_empty() {
            return Ok("the user left every file out: nothing was done".into());
        }
        let (batch, failed) = files::perform(&title, wanted, &self.stop)?;
        store::log(
            "files",
            json!({"asked": !quiet, "planned": all, "left_out": left.len(), "done": batch.ops.len(), "failed": failed.len()}),
        );
        if !batch.ops.is_empty() {
            (self.sink)(Event::Batch {
                id: batch.id.clone(),
                count: batch.ops.len(),
                deleted: batch.ops.iter().filter(|o| o.kind == Kind::Delete).count(),
            });
        }
        let mut told = format!("done: {} of {all}. The user can undo it, and undo_files undoes it.", batch.ops.len());
        let list = |ops: Vec<String>| {
            let more = ops.len().saturating_sub(30);
            ops.into_iter().take(30).collect::<Vec<_>>().join("\n")
                + &if more > 0 { format!("\n… and {more} more") } else { String::new() }
        };
        let again: Vec<String> = batch.ops.iter().filter(|o| o.renumbered).map(|o| o.to.display().to_string()).collect();
        if !again.is_empty() {
            told += &format!("\nThe name was taken, so these got a number:\n{}", list(again));
        }
        if !left.is_empty() {
            told += &format!(
                "\nThe user left these out; leave them as they are:\n{}",
                list(left.iter().map(|o| o.from.display().to_string()).collect())
            );
        }
        if !failed.is_empty() {
            told += &format!("\nNOT done:\n{}", list(failed.iter().map(|(o, why)| format!("{}: {why}", o.from.display())).collect()));
        }
        Ok(told)
    }

    fn show_plan(&mut self, title: &str, ops: Vec<Op>) -> Result<Vec<bool>, String> {
        let (reply, answer) = channel();
        let before = desktop::remember_foreground();
        (self.sink)(Event::Plan(PlanAsk { who: None, title: title.into(), ops, reply }));
        desktop::raise_self();
        let said = self.wait_for(answer);
        if self.stop.is_set() {
            return Err("the user stopped this work: end now".into());
        }
        desktop::back_to(before);
        match said {
            Some(Some(ticks)) => Ok(ticks),
            Some(None) => Err("the user did not want this done. Do not try it another way; go on with the rest or ask".into()),
            None => Err("nobody is here to look at the list: stop and say that it waits for the user".into()),
        }
    }

    pub(super) fn undo_files(&self) -> Result<String, String> {
        let told = files::undo(None)?;
        let mut text = format!("undone (\"{}\"): {} back in place", told.title, told.back);
        if told.in_bin > 0 {
            text += &format!("; {} deleted ones are in the Recycle Bin, the user can restore them there", told.in_bin);
        }
        if !told.stayed.is_empty() {
            text += &format!("\nthese stayed:\n{}", told.stayed.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
        }
        Ok(text)
    }
}
