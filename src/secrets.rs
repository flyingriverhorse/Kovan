//! Accounts for sites, and cards: kept in the Windows Credential Manager. The model never sees
//! them; it says which field to fill and Kovan puts the value in the page.

use crate::desktop::{list_keys, load_key, save_key};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What a field asks for.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Need {
    User,
    Password,
    NewPassword,
    Code,
    Number,
    Expiry,
    Month,
    Year,
    Cvc,
    Holder,
}

impl Need {
    pub fn from(kind: &str) -> Option<Need> {
        Some(match kind {
            "user" => Need::User,
            "password" => Need::Password,
            "newpassword" => Need::NewPassword,
            "code" => Need::Code,
            "number" => Need::Number,
            "expiry" => Need::Expiry,
            "month" => Need::Month,
            "year" => Need::Year,
            "cvc" => Need::Cvc,
            "holder" => Need::Holder,
            _ => return None,
        })
    }
    pub fn of_card(self) -> bool {
        matches!(self, Need::Number | Need::Expiry | Need::Month | Need::Year | Need::Cvc | Need::Holder)
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Login {
    #[serde(skip)]
    pub host: String,
    pub user: String,
    pub password: String,
    /// Fill on this site without asking (the user turns this on).
    pub quiet: bool,
}

/// The security code (CVC) is not kept: it is asked for every time.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    #[serde(skip)]
    pub id: String,
    pub holder: String,
    pub number: String,
    pub month: u32,
    pub year: u32,
}

/// What the user gave: a value per field, and whether to keep it.
#[derive(Default)]
pub struct Given {
    pub values: BTreeMap<Need, String>,
    pub save: bool,
    pub quiet: bool,
}

/// "https://www.Site.com:443" -> "site.com"; an error for an unencrypted address.
pub fn host_of(origin: &str) -> Result<String, String> {
    let low = origin.trim().to_lowercase();
    let (secure, rest) = match low.split_once("://") {
        Some(("https", rest)) => (true, rest),
        Some(("http", rest)) => (false, rest),
        _ => return Err("this page has no web address of its own: nothing is filled in here".into()),
    };
    let host = rest.split('/').next().unwrap_or("").trim_end_matches(if secure { ":443" } else { ":80" });
    let here = host.split(':').next().is_some_and(|h| h == "localhost" || h == "127.0.0.1");
    if !secure && !here {
        return Err(format!("{host} is not encrypted (http): passwords and cards are not filled in there"));
    }
    if host.is_empty() {
        return Err("the page's address could not be read".into());
    }
    Ok(host.strip_prefix("www.").unwrap_or(host).to_string())
}

pub fn login(host: &str) -> Option<Login> {
    let kept: Login = serde_json::from_str(&load_key(&format!("site/{host}"))?).ok()?;
    Some(Login { host: host.into(), ..kept })
}

pub fn logins() -> Vec<Login> {
    list_keys("site/").iter().filter_map(|name| login(&name[5..])).collect()
}

pub fn save_login(login: &Login) -> Result<(), String> {
    save_key(&format!("site/{}", login.host), &serde_json::to_string(login).unwrap())
}

pub fn forget_login(host: &str) {
    let _ = save_key(&format!("site/{host}"), "");
}

pub fn card(id: &str) -> Option<Card> {
    let kept: Card = serde_json::from_str(&load_key(&format!("card/{id}"))?).ok()?;
    Some(Card { id: id.into(), ..kept })
}

pub fn cards() -> Vec<Card> {
    list_keys("card/").iter().filter_map(|name| card(&name[5..])).collect()
}

/// The same card is not kept twice, it is replaced.
pub fn save_card(card: &Card) -> Result<(), String> {
    let same = cards().into_iter().find(|c| c.number == card.number).map(|c| c.id);
    let id = same.unwrap_or_else(|| format!("{}-{}", last_four(&card.number), chrono::Local::now().timestamp_millis()));
    save_key(&format!("card/{id}"), &serde_json::to_string(card).unwrap())
}

pub fn forget_card(id: &str) {
    let _ = save_key(&format!("card/{id}"), "");
}

fn last_four(number: &str) -> &str {
    &number[number.len().saturating_sub(4)..]
}

impl Card {
    pub fn label(&self) -> String {
        format!("•••• {}  {:02}/{:02}", last_four(&self.number), self.month, self.year % 100)
    }

    /// A card from what was written: the number must satisfy Luhn and the date must not be past. `expiry`: "12/28", "12 2028".
    pub fn read(holder: &str, number: &str, expiry: &str) -> Option<Card> {
        let number: String = number.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
        let sum: u32 = number
            .chars()
            .rev()
            .enumerate()
            .map(|(n, c)| {
                c.to_digit(10).map(|d| {
                    if n % 2 == 1 {
                        let d = d * 2;
                        d / 10 + d % 10
                    } else {
                        d
                    }
                })
            })
            .sum::<Option<u32>>()?;
        if !(12..=19).contains(&number.len()) || !sum.is_multiple_of(10) {
            return None;
        }
        let parts: Vec<&str> = expiry.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).collect();
        let (month, year) = match parts.as_slice() {
            [month, year] => (month.parse().ok()?, year.parse::<u32>().ok()?),
            [one] if one.len() == 4 => (one[..2].parse().ok()?, one[2..].parse::<u32>().ok()?),
            _ => return None,
        };
        let year = if year < 100 { 2000 + year } else { year };
        use chrono::Datelike;
        let now = chrono::Local::now();
        let good = (1..=12).contains(&month) && (year, month) >= (now.year() as u32, now.month()) && year < now.year() as u32 + 30;
        good.then(|| Card { id: String::new(), holder: holder.trim().into(), number, month, year })
    }

    pub fn put_in(&self, values: &mut BTreeMap<Need, String>) {
        values.insert(Need::Number, self.number.clone());
        values.insert(Need::Expiry, format!("{:02}/{:02}", self.month, self.year % 100));
        values.insert(Need::Month, format!("{:02}", self.month));
        values.insert(Need::Year, self.year.to_string());
        if !self.holder.is_empty() {
            values.insert(Need::Holder, self.holder.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_is_its_exact_host() {
        assert_eq!(host_of("https://www.Site.com/giris"), Ok("site.com".into()));
        assert_eq!(host_of("https://hesap.site.com:443"), Ok("hesap.site.com".into()));
        assert_eq!(host_of("http://localhost:3000"), Ok("localhost:3000".into()));
        for bad in ["http://site.com", "null", "about:blank", "file:///C:/a", "https://"] {
            assert!(host_of(bad).is_err(), "{bad}");
        }
        assert_ne!(host_of("https://site.com.bad.net"), host_of("https://site.com"));
    }

    #[test]
    fn a_card_is_checked() {
        let card = Card::read("Ada", "4242 4242 4242 4242", "12/40").unwrap();
        assert_eq!((card.month, card.year, card.label().as_str()), (12, 2040, "•••• 4242  12/40"));
        assert!(Card::read("", "4242 4242 4242 4241", "12/40").is_none());
        assert!(Card::read("", "4242424242424242", "13/40").is_none());
        assert!(Card::read("", "4242424242424242", "01/20").is_none());
        assert!(Card::read("", "4242424242424242", "1240").is_some());
    }

    #[test]
    fn what_is_kept_comes_back_and_goes() {
        save_login(&Login { host: "a.test".into(), user: "ben".into(), password: "x".into(), quiet: true }).unwrap();
        assert!(login("a.test").is_some_and(|l| l.user == "ben" && l.quiet) && login("b.a.test").is_none());
        assert_eq!(logins().len(), 1);
        forget_login("a.test");
        assert!(logins().is_empty());
        let card = Card::read("", "4242424242424242", "12/40").unwrap();
        save_card(&card).unwrap();
        save_card(&card).unwrap();
        assert_eq!(cards().len(), 1);
        forget_card(&cards()[0].id);
        assert!(cards().is_empty());
    }
}
