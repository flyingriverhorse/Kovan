//! The card that asks for passwords, cards and codes, and their vault in Settings.

use crate::look::{bold, c, icon_button, primary, small, soft, switch, Icon};
use crate::App;
use eframe::egui::{self, Align, Layout, Margin, RichText, Stroke, Ui, Vec2};
use kovan::lang::t;
use kovan::secrets::{self, Card, Given, Login, Need};
use kovan::session::SecretAsk;
use std::time::{Duration, Instant};

/// The request waiting for an answer, and what was written.
pub struct Filling {
    pub ask: SecretAsk,
    pub since: Instant,
    /// A new one will be written, not a saved one.
    fresh: bool,
    cards: Vec<Card>,
    chosen: usize,
    typed: [String; 5],
    expiry: String,
    save: bool,
    quiet: bool,
    problem: Option<&'static str>,
}

const USER: usize = 0;
const PASSWORD: usize = 1;
const NEW: usize = 2;
const CODE: usize = 3;
const NUMBER: usize = 4;

impl Filling {
    pub fn new(ask: SecretAsk) -> Filling {
        let card = ask.needs.iter().any(|n| n.of_card());
        let cards = if card { secrets::cards() } else { vec![] };
        // If the saved account gives all that is asked, an approval is enough.
        let enough = ask.login.as_ref().is_some_and(|l| {
            ask.needs.iter().all(|n| match n {
                Need::User => !l.user.is_empty(),
                Need::Password => !l.password.is_empty(),
                _ => false,
            })
        });
        let mut typed: [String; 5] = Default::default();
        let quiet = ask.login.as_ref().is_some_and(|l| l.quiet);
        if let Some(login) = ask.login.as_ref().filter(|_| !card) {
            typed[USER] = login.user.clone();
            if ask.needs.contains(&Need::NewPassword) {
                typed[PASSWORD] = login.password.clone();
            }
        }
        Filling {
            fresh: if card { cards.is_empty() } else { !enough },
            cards,
            chosen: 0,
            typed,
            expiry: String::new(),
            save: !card,
            quiet,
            problem: None,
            ask,
            since: Instant::now(),
        }
    }

    fn wants(&self, need: Need) -> bool {
        self.ask.needs.contains(&need)
    }

    fn of_card(&self) -> bool {
        self.ask.needs.iter().any(|n| n.of_card())
    }

    /// The answer from what was written; or what is missing.
    fn answer(&self) -> Result<Given, &'static str> {
        let mut given = Given { quiet: self.quiet, ..Default::default() };
        if self.of_card() {
            let holder = &self.typed[USER];
            let card = if !self.fresh {
                self.cards[self.chosen.min(self.cards.len() - 1)].clone()
            } else if self.wants(Need::Number) || self.wants(Need::Expiry) || self.wants(Need::Month) {
                given.save = self.save;
                Card::read(holder, &self.typed[NUMBER], &self.expiry).ok_or(t(
                    "Kart numarası ya da son kullanma tarihi doğru görünmüyor.",
                    "The card number or expiry date does not look right.",
                ))?
            } else {
                Card { holder: holder.clone(), ..Default::default() }
            };
            if !card.number.is_empty() {
                card.put_in(&mut given.values);
            }
            if self.wants(Need::Holder) {
                let name = if card.holder.is_empty() { holder.trim() } else { &card.holder };
                if name.is_empty() {
                    return Err(t("Kartın üzerindeki adı yaz.", "Write the name on the card."));
                }
                given.values.insert(Need::Holder, name.into());
            }
            if self.wants(Need::Cvc) {
                let code = self.typed[CODE].trim();
                if !(3..=4).contains(&code.len()) || !code.chars().all(|c| c.is_ascii_digit()) {
                    return Err(t("Güvenlik kodu 3 ya da 4 rakamdır.", "The security code has 3 or 4 digits."));
                }
                given.values.insert(Need::Cvc, code.into());
            }
            return Ok(given);
        }
        for (need, slot) in [(Need::User, USER), (Need::Password, PASSWORD), (Need::NewPassword, NEW), (Need::Code, CODE)] {
            if !self.wants(need) {
                continue;
            }
            let saved = self.ask.login.as_ref().filter(|_| !self.fresh);
            let value = match (need, saved) {
                (Need::User, Some(login)) => login.user.clone(),
                (Need::Password, Some(login)) => login.password.clone(),
                (Need::Code, _) => self.typed[slot].split_whitespace().collect(),
                _ => self.typed[slot].clone(),
            };
            if value.is_empty() {
                return Err(t("Boş kalan alanı doldur.", "Fill in the empty field."));
            }
            given.values.insert(need, value);
        }
        let password = self.wants(Need::Password) || self.wants(Need::NewPassword);
        let quiet_changed = self.ask.login.as_ref().is_some_and(|l| l.quiet != self.quiet);
        given.save = password && if self.fresh { self.save } else { quiet_changed };
        given.quiet = self.quiet && (self.save || !self.fresh);
        Ok(given)
    }
}

fn input(ui: &mut Ui, name: &str, text: &mut String, hidden: bool, width: f32) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(Vec2::new(150.0, 30.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_width(150.0);
            ui.add(egui::Label::new(name).wrap());
        });
        ui.add(
            egui::TextEdit::singleline(text)
                .password(hidden)
                .margin(Margin::symmetric(9, 6))
                .desired_width(width)
                .background_color(c().ground),
        );
    });
}

impl App {
    /// The card above the text box.
    pub fn fill_card(&mut self, ui: &mut Ui) {
        let Some(fill) = &mut self.filling else { return };
        let (mut yes, mut no) = (false, false);
        egui::Frame::new()
            .fill(c().honey_wash)
            .stroke(Stroke::new(1.0_f32, c().honey))
            .corner_radius(14)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let host = fill.ask.host.clone();
                let title = if fill.of_card() {
                    kovan::tr!("{} için kart bilgisi", "Card details for {}", fill.ask.page)
                } else if fill.fresh {
                    kovan::tr!("{host} için giriş bilgisi", "Sign-in details for {host}")
                } else {
                    kovan::tr!("{host} sitesine kayıtlı hesabınla girilsin mi?", "Sign in to {host} with your saved account?")
                };
                ui.add(egui::Label::new(bold(title, 16.0)).wrap());
                if let Some(who) = &fill.ask.who {
                    ui.label(RichText::new(kovan::tr!("İsteyen: {who}", "Asked by: {who}")).color(c().red));
                }
                if fill.ask.host != fill.ask.page {
                    ui.add(
                        egui::Label::new(small(kovan::tr!(
                            "Alanlar {host} adresinden geliyor; açık sayfa {}.",
                            "The fields come from {host}; the open page is {}.",
                            fill.ask.page
                        )))
                        .wrap(),
                    );
                }
                ui.add(
                    egui::Label::new(small(t(
                        "Sayfaya Kovan yazar, model görmez.",
                        "Kovan writes it into the page; the model does not see it.",
                    )))
                    .wrap(),
                );
                let wide = (ui.available_width() - 170.0).clamp(120.0, 320.0);
                if fill.of_card() {
                    if !fill.fresh {
                        let shown = fill.cards[fill.chosen.min(fill.cards.len() - 1)].label();
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("card").selected_text(shown).width(230.0).show_ui(ui, |ui| {
                                for (n, card) in fill.cards.iter().enumerate() {
                                    ui.selectable_value(&mut fill.chosen, n, card.label());
                                }
                            });
                            if ui.button(t("Başka kart", "Another card")).clicked() {
                                fill.fresh = true;
                            }
                        });
                    } else {
                        if fill.wants(Need::Number) || fill.wants(Need::Expiry) || fill.wants(Need::Month) {
                            input(ui, t("Kart numarası", "Card number"), &mut fill.typed[NUMBER], false, wide);
                            input(ui, t("Son kullanma (AA/YY)", "Expires (MM/YY)"), &mut fill.expiry, false, 90.0);
                        }
                        input(ui, t("Karttaki ad", "Name on the card"), &mut fill.typed[USER], false, wide);
                        switch(
                            ui,
                            &mut fill.save,
                            t("Kartı sakla", "Save the card"),
                            t(
                                "Windows Kimlik Bilgileri Yöneticisi'nde. Güvenlik kodu saklanmaz.",
                                "In the Windows Credential Manager. The security code is not saved.",
                            ),
                        );
                    }
                    if fill.wants(Need::Cvc) {
                        input(ui, t("Güvenlik kodu (CVC)", "Security code (CVC)"), &mut fill.typed[CODE], true, 90.0);
                    }
                } else if !fill.fresh {
                    let user = fill.ask.login.as_ref().map(|l| l.user.clone()).unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.label(if user.is_empty() { t("Kayıtlı parola", "Saved password").into() } else { user });
                        if ui.button(t("Başka hesap", "Another account")).clicked() {
                            fill.fresh = true;
                            fill.typed[USER].clear();
                        }
                    });
                    switch(
                        ui,
                        &mut fill.quiet,
                        t("Bu sitede bir daha sorma", "Do not ask again on this site"),
                        t(
                            "Kovan bu siteye kendisi girer; saatli tarifler de durmaz.",
                            "Kovan signs in here by itself, and timed recipes do not stop.",
                        ),
                    );
                } else {
                    for (need, slot, name, hidden) in [
                        (Need::User, USER, t("Kullanıcı adı", "User name"), false),
                        (Need::Password, PASSWORD, t("Parola", "Password"), true),
                        (Need::NewPassword, NEW, t("Yeni parola", "New password"), true),
                        (Need::Code, CODE, t("Doğrulama kodu", "Verification code"), false),
                    ] {
                        if fill.wants(need) {
                            input(ui, name, &mut fill.typed[slot], hidden, if slot == CODE { 130.0 } else { wide });
                        }
                    }
                    if fill.wants(Need::Password) || fill.wants(Need::NewPassword) {
                        switch(
                            ui,
                            &mut fill.save,
                            t("Bu site için sakla", "Save for this site"),
                            t("Windows Kimlik Bilgileri Yöneticisi'nde.", "In the Windows Credential Manager."),
                        );
                        if fill.save {
                            switch(ui, &mut fill.quiet, t("Bu sitede bir daha sorma", "Do not ask again on this site"), "");
                        }
                    }
                }
                if let Some(why) = fill.problem {
                    ui.label(RichText::new(why).color(c().red));
                }
                // If the card appears under the mouse just as it is clicked, it must not be approved by accident.
                let ready = fill.since.elapsed() > Duration::from_millis(700);
                if !ready {
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                }
                ui.add_enabled_ui(ready, |ui| {
                    ui.horizontal(|ui| {
                        yes = ui.add(primary(t("Doldur", "Fill in"))).clicked() || ready && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        no = ui.button(t("Vazgeç", "Cancel")).clicked();
                    });
                });
            });
        ui.add_space(4.0);
        if yes {
            match fill.answer() {
                Ok(given) => drop(self.filling.take().unwrap().ask.reply.send(Some(given))),
                Err(why) => fill.problem = Some(why),
            }
        } else if no {
            let _ = self.filling.take().unwrap().ask.reply.send(None);
        }
    }

    /// The "Passwords" page in Settings.
    pub fn vault(&mut self, ui: &mut Ui) {
        ui.add(egui::Label::new(small(t("Kovan bunları kendi tarayıcısındaki sayfalara yazar; model görmez. Windows Kimlik Bilgileri Yöneticisi'nde, yalnız senin Windows hesabınla açılacak biçimde durur. Aynı hesapla çalışan başka bir program da oradan okuyabilir.", "Kovan writes these into pages in its own browser; the model does not see them. They are in the Windows Credential Manager, locked to your Windows account. Another program running under the same account could read them there too."))).wrap());
        let kept = self.kept.get_or_insert_with(|| (secrets::logins(), secrets::cards()));
        let mut stale = false;
        ui.add_space(6.0);
        ui.label(bold(t("Siteler", "Sites"), 15.0));
        if kept.0.is_empty() {
            ui.label(small(t(
                "Kayıtlı site yok. Kovan bir siteye girerken de sorar ve saklar.",
                "No saved sites. Kovan also asks and saves when it signs in somewhere.",
            )));
        }
        for login in &mut kept.0 {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(280.0, 34.0), Layout::top_down(Align::LEFT), |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.set_width(280.0);
                    ui.add(egui::Label::new(&login.host).truncate());
                    ui.add(egui::Label::new(small(&login.user)).truncate());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Trash, 28.0, t("Sil", "Delete")).clicked() {
                        secrets::forget_login(&login.host);
                        stale = true;
                    }
                    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0_f32, c().soft);
                    if ui
                        .checkbox(&mut login.quiet, t("sormadan", "without asking"))
                        .on_hover_text(t("Bu siteye sorulmadan girilsin", "Sign in to this site without asking"))
                        .changed()
                    {
                        let _ = secrets::save_login(login);
                    }
                });
            });
        }
        let add = &mut self.adding;
        ui.horizontal(|ui| {
            let hint = |text: &str| soft(text.to_string());
            ui.add(
                egui::TextEdit::singleline(&mut add[0])
                    .hint_text(hint("site.com"))
                    .margin(Margin::symmetric(9, 6))
                    .desired_width(150.0)
                    .background_color(c().raised),
            );
            ui.add(
                egui::TextEdit::singleline(&mut add[1])
                    .hint_text(hint(t("kullanıcı adı", "user name")))
                    .margin(Margin::symmetric(9, 6))
                    .desired_width(150.0)
                    .background_color(c().raised),
            );
            ui.add(
                egui::TextEdit::singleline(&mut add[2])
                    .password(true)
                    .hint_text(hint(t("parola", "password")))
                    .margin(Margin::symmetric(9, 6))
                    .desired_width(110.0)
                    .background_color(c().raised),
            );
            let site = add[0].trim();
            let host = secrets::host_of(&if site.contains("://") { site.to_string() } else { format!("https://{site}") });
            let ready = site.contains('.') && !add[2].is_empty() && host.is_ok();
            if ui.add_enabled(ready, egui::Button::new(t("Ekle", "Add"))).clicked() {
                if let Err(why) =
                    secrets::save_login(&Login { host: host.unwrap(), user: add[1].trim().into(), password: add[2].clone(), quiet: false })
                {
                    self.vault_problem = Some(why);
                } else {
                    self.vault_problem = None;
                    *add = Default::default();
                }
                stale = true;
            }
        });
        ui.separator();
        ui.label(bold(t("Kartlar", "Cards"), 15.0));
        ui.add(
            egui::Label::new(small(t(
                "Kart her seferinde sorulur, güvenlik kodu saklanmaz.",
                "A card is asked for every time, and its security code is not saved.",
            )))
            .wrap(),
        );
        for card in &kept.1 {
            ui.horizontal(|ui| {
                ui.label(card.label());
                ui.label(small(&card.holder));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Trash, 28.0, t("Sil", "Delete")).clicked() {
                        secrets::forget_card(&card.id);
                        stale = true;
                    }
                });
            });
        }
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut add[3])
                    .hint_text(soft(t("kart numarası", "card number")))
                    .margin(Margin::symmetric(9, 6))
                    .desired_width(170.0)
                    .background_color(c().raised),
            );
            ui.add(
                egui::TextEdit::singleline(&mut add[4])
                    .hint_text(soft(t("AA/YY", "MM/YY")))
                    .margin(Margin::symmetric(9, 6))
                    .desired_width(60.0)
                    .background_color(c().raised),
            );
            ui.add(
                egui::TextEdit::singleline(&mut add[5])
                    .hint_text(soft(t("karttaki ad", "name on the card")))
                    .margin(Margin::symmetric(9, 6))
                    .desired_width(180.0)
                    .background_color(c().raised),
            );
            let card = Card::read(&add[5], &add[3], &add[4]);
            if ui.add_enabled(card.is_some(), egui::Button::new(t("Ekle", "Add"))).clicked() {
                self.vault_problem = card.and_then(|card| secrets::save_card(&card).err());
                *add = Default::default();
                stale = true;
            }
        });
        if let Some(why) = &self.vault_problem {
            ui.label(RichText::new(why).color(c().red));
        }
        if stale {
            self.kept = None;
        }
    }
}
