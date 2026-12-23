//! Recipes: jobs with a name. They run again by name, or on certain days and times.
//! The saved steps guide the model; if the screen has changed it adapts instead of repeating them blindly.

use crate::lang::t;
use crate::store;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Recipe {
    pub name: String,
    pub task: String,
    /// The steps that worked last time, one line each.
    pub steps: Vec<String>,
    /// Those of them the user approved by hand, to the letter.
    pub trusted: Vec<String>,
    /// Should approved steps not be asked again (the user turns this on).
    pub trust: bool,
    pub when: Option<When>,
    /// Start when something happens.
    pub on: Option<crate::triggers::Trigger>,
    /// The steps were shown by the user, not found by the model.
    pub taught: bool,
    pub last: Option<Run>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct When {
    pub hour: u32,
    pub minute: u32,
    /// 1 Monday … 7 Sunday; every day if empty.
    pub days: Vec<u8>,
    /// The moment it was set: times before it do not count as missed.
    pub since: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    pub at: i64,
    pub ok: bool,
}

/// A run later than this no longer starts by itself: it is asked.
const LATE: i64 = 10 * 60;

impl When {
    pub fn new(time: &str, mut days: Vec<u8>) -> Result<When, String> {
        let time = NaiveTime::parse_from_str(time.trim(), "%H:%M").map_err(|_| "time must be written HH:MM".to_string())?;
        days.retain(|d| (1..=7).contains(d));
        days.sort();
        days.dedup();
        if days.len() == 7 {
            days.clear();
        }
        use chrono::Timelike;
        Ok(When { hour: time.hour(), minute: time.minute(), days, since: Local::now().timestamp() })
    }

    fn on(&self, day: NaiveDate) -> Option<DateTime<Local>> {
        let wanted = self.days.is_empty() || self.days.contains(&(day.weekday().number_from_monday() as u8));
        wanted.then(|| Local.from_local_datetime(&day.and_hms_opt(self.hour, self.minute, 0)?).earliest()).flatten()
    }

    /// The last run time before `now`.
    pub fn previous(&self, now: DateTime<Local>) -> Option<DateTime<Local>> {
        (0..8).filter_map(|back| self.on(now.date_naive() - Duration::days(back))).find(|at| *at <= now)
    }

    pub fn next(&self, now: DateTime<Local>) -> Option<DateTime<Local>> {
        (0..8).filter_map(|ahead| self.on(now.date_naive() + Duration::days(ahead))).find(|at| *at > now)
    }

    pub fn text(&self) -> String {
        format!("{} {:02}:{:02}", days_text(&self.days), self.hour, self.minute)
    }
}

pub fn day_name(day: u8) -> &'static str {
    match day {
        1 => t("Pzt", "Mon"),
        2 => t("Sal", "Tue"),
        3 => t("Çar", "Wed"),
        4 => t("Per", "Thu"),
        5 => t("Cum", "Fri"),
        6 => t("Cmt", "Sat"),
        _ => t("Paz", "Sun"),
    }
}

pub fn days_text(days: &[u8]) -> String {
    match days {
        [] | [1, 2, 3, 4, 5, 6, 7] => t("Her gün", "Every day").into(),
        [1, 2, 3, 4, 5] => t("Hafta içi", "Weekdays").into(),
        [6, 7] => t("Hafta sonu", "Weekends").into(),
        some => some.iter().map(|d| day_name(*d)).collect::<Vec<_>>().join(", "),
    }
}

/// A recipe whose time has come: start it now, or was it missed.
#[derive(Debug, PartialEq)]
pub enum Due {
    No,
    Now,
    Missed,
}

impl Recipe {
    pub fn due(&self, now: DateTime<Local>) -> Due {
        let Some(when) = &self.when else { return Due::No };
        let Some(at) = when.previous(now).map(|at| at.timestamp()) else { return Due::No };
        if at < when.since || self.last.as_ref().is_some_and(|run| run.at >= at) {
            Due::No
        } else if now.timestamp() - at <= LATE {
            Due::Now
        } else {
            Due::Missed
        }
    }
}

fn file() -> PathBuf {
    store::folder("APPDATA").join("recipes.json")
}

pub fn load() -> Vec<Recipe> {
    std::fs::read_to_string(file()).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

pub fn save(all: &[Recipe]) -> Result<(), String> {
    store::write_whole(&file(), &serde_json::to_string_pretty(all).unwrap())
}

fn plain(text: &str) -> String {
    crate::voice::plain(text)
}

pub fn find<'a>(all: &'a [Recipe], name: &str) -> Option<&'a Recipe> {
    all.iter().find(|r| plain(&r.name) == plain(name))
}

/// Replaces a recipe with the same name.
pub fn put(recipe: Recipe) -> Result<(), String> {
    if plain(&recipe.name).is_empty() || recipe.task.is_empty() {
        return Err("a recipe needs a name and a task".into());
    }
    let mut all = load();
    match all.iter_mut().find(|r| plain(&r.name) == plain(&recipe.name)) {
        // (Trust is given again when the steps change.)
        Some(old) => *old = recipe,
        None => all.push(recipe),
    }
    save(&all)
}

/// Is what was written or said the name of a recipe: "raporu indir", "run raporu indir".
pub fn meant<'a>(all: &'a [Recipe], said: &str) -> Option<&'a Recipe> {
    let mut said = plain(said);
    for end in [" tarifini çalıştır", " tarifini başlat", " tarifi", " recipe"] {
        if let Some(rest) = said.strip_suffix(end) {
            said = rest.into();
            break;
        }
    }
    let said = said.strip_prefix("run ").map(|rest| rest.strip_prefix("the ").unwrap_or(rest)).unwrap_or(&said).to_string();
    all.iter().find(|r| plain(&r.name) == said)
}

/// The form shown to the model.
pub fn told(recipe: &Recipe) -> String {
    json!({"name": recipe.name, "task": recipe.task, "steps_that_worked": recipe.steps, "steps_shown_by_the_user": recipe.taught, "runs_at": recipe.when.as_ref().map(When::text), "starts": recipe.on.as_ref().map(crate::triggers::Trigger::text)}).to_string()
}

/// The job sent to the model when the recipe runs.
pub fn prompt(recipe: &Recipe) -> String {
    if recipe.steps.is_empty() {
        return recipe.task.clone();
    }
    let how = if recipe.taught {
        "The user showed how, by doing it once themselves; what they clicked and wrote is below, by name. Reach the same result in the same programs and pages: find each element by its name with read_ui (or the web_ tools for a page, or a file tool where that is surer), leave out missteps, and put in this run's own names, dates and files where theirs were only an example"
    } else {
        "These steps worked last time; do the same, with the same commands word for word where they still fit, and adapt where the screen differs"
    };
    format!(
        "{}\n\n[This is the saved recipe \"{}\". {how}. Do nothing beyond the task.]\n{}",
        recipe.task,
        recipe.name,
        recipe.steps.iter().enumerate().map(|(n, s)| format!("{}. {s}", n + 1)).collect::<Vec<_>>().join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u32, hour: u32, minute: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, day, hour, minute, 0).unwrap()
    }

    #[test]
    fn runs_once_at_its_time() {
        // 23 December 2026, Wednesday.
        let mut recipe = Recipe {
            when: Some(When { hour: 9, minute: 0, days: vec![1, 2, 3, 4, 5], since: at(21, 12, 0).timestamp() }),
            ..Default::default()
        };
        assert_eq!(recipe.due(at(21, 13, 0)), Due::No); // the day it was set, its time had passed
        assert_eq!(recipe.due(at(22, 8, 59)), Due::No);
        assert_eq!(recipe.due(at(22, 9, 0)), Due::Now);
        recipe.last = Some(Run { at: at(22, 9, 0).timestamp(), ok: true });
        assert_eq!(recipe.due(at(22, 9, 5)), Due::No);
        assert_eq!(recipe.due(at(23, 12, 0)), Due::Missed);
        recipe.last = Some(Run { at: at(25, 9, 1).timestamp(), ok: true });
        assert_eq!(recipe.due(at(26, 9, 1)), Due::No); // Saturday
        assert_eq!(recipe.when.as_ref().unwrap().next(at(25, 10, 0)), Some(at(28, 9, 0)));
    }

    #[test]
    fn found_by_its_name() {
        let all = [Recipe { name: "Raporu indir".into(), ..Default::default() }];
        for said in ["raporu indir", "Raporu İndir!", "raporu indir tarifini çalıştır", "run raporu indir"] {
            assert!(meant(&all, said).is_some(), "{said}");
        }
        for said in ["raporu indir ve bana gönder", "rapor", "raporu indirme"] {
            assert!(meant(&all, said).is_none(), "{said}");
        }
        assert!(When::new("25:00", vec![]).is_err());
        assert_eq!(When::new("9:05", vec![7, 1, 1, 9]).unwrap().days, vec![1, 7]);
    }
}
