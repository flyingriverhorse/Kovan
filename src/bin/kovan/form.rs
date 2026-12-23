//! The card that shows what will be written in a form, each value with the place it came from.

use crate::look::{bold, c, primary, small};
use crate::App;
use eframe::egui::{self, Align, Layout, Margin, RichText, Stroke, Ui, Vec2};
use kovan::document::Source;
use kovan::lang::t;
use kovan::session::{FormAsk, Row};
use std::time::{Duration, Instant};

pub struct Form {
    pub ask: FormAsk,
    pub since: Instant,
    /// The values as they stand in the card now.
    values: Vec<String>,
    /// Kovan was small in the corner and grew for this card.
    pub grown: bool,
}

impl Form {
    pub fn new(ask: FormAsk, grown: bool) -> Form {
        Form { values: ask.rows.iter().map(|r| r.value.clone()).collect(), ask, since: Instant::now(), grown }
    }

    /// Said aloud and at the top: how many fields need the user.
    pub fn summary(&self) -> String {
        let count = |test: fn(&Source) -> bool| self.ask.rows.iter().filter(|r| test(&r.source)).count();
        let found = count(|s| matches!(s, Source::Found { .. }));
        let (doubtful, missing) = (count(|s| *s == Source::Doubtful), count(|s| matches!(s, Source::Missing(_))));
        let mut text = kovan::tr!("Belgede bulunan değer: {found}.", "Found in the document: {found}.");
        if doubtful > 0 {
            text += &kovan::tr!(" Belgede olmayan, bakman gereken: {doubtful}.", " Not in it, please check: {doubtful}.");
        }
        if missing > 0 {
            text += &kovan::tr!(" Boş kalan: {missing}.", " Left empty: {missing}.");
        }
        text
    }
}

/// Where the value came from, in one line under it.
fn source_line(row: &Row, value: &str) -> RichText {
    if value.trim() != row.value {
        return small(t("Sen yazdın", "Written by you"));
    }
    match &row.source {
        Source::Found { page, line, text } => {
            small(kovan::tr!("Sayfa {page}, satır {line}: “{text}”", "Page {page}, line {line}: “{text}”"))
        }
        Source::Doubtful => {
            small(t("Belgede bulunamadı: hesaplanmış ya da uydurulmuş olabilir", "Not found in the document: worked out, or made up"))
                .color(c().red)
        }
        Source::Missing(why) if why.is_empty() => {
            small(t("Belgede yok; biliyorsan yaz", "Not in the document; write it if you know it")).color(c().honey_ink)
        }
        Source::Missing(why) => small(kovan::tr!("Boş: {why}", "Empty: {why}")).color(c().honey_ink),
    }
}

impl App {
    /// `None`: nothing is filled in.
    pub fn answer_form(&mut self, yes: bool) {
        let Some(form) = self.form.take() else { return };
        self.last_word = Instant::now();
        let _ = form.ask.reply.send(yes.then_some(form.values));
        if form.grown && !self.docked {
            self.docked = true;
            kovan::desktop::dock(true);
        }
    }

    pub fn form_card(&mut self, ui: &mut Ui) {
        let Some(form) = &mut self.form else { return };
        let mut said = None;
        let room = (ui.ctx().screen_rect().height() - 330.0).clamp(140.0, 460.0);
        egui::Frame::new()
            .fill(c().honey_wash)
            .stroke(Stroke::new(1.0_f32, c().honey))
            .corner_radius(14)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let title = if form.ask.place.is_empty() {
                    t("Formu böyle doldurayım mı?", "Fill in the form like this?").to_string()
                } else {
                    kovan::tr!("Formu böyle doldurayım mı? ({})", "Fill in the form like this? ({})", form.ask.place)
                };
                ui.add(egui::Label::new(bold(title, 16.0)).wrap());
                if let Some(who) = &form.ask.who {
                    ui.label(RichText::new(kovan::tr!("İsteyen: {who}", "Asked by: {who}")).color(c().red));
                }
                ui.add(egui::Label::new(form.summary()).wrap());
                ui.horizontal(|ui| {
                    let name = form.ask.document.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    if ui.link(small(name).underline()).on_hover_text(t("Belgeyi aç", "Open the document")).clicked() {
                        show_document(form.ask.document.clone());
                    }
                });
                if form.ask.recognised {
                    let text = t(
                        "Belge bir resim: yazılar tanınarak okundu, rakamlara iyi bak.",
                        "The document is a picture: its text was recognised, so look at the digits closely.",
                    );
                    ui.add(egui::Label::new(small(text).color(c().red)).wrap());
                }
                ui.add_space(4.0);
                egui::ScrollArea::vertical().id_salt("form").max_height(room).show(ui, |ui| {
                    ui.set_width(ui.available_width() - 10.0);
                    // What needs the user comes first; the rest in the order of the form.
                    let mut order: Vec<usize> = (0..form.ask.rows.len()).collect();
                    order.sort_by_key(|n| match form.ask.rows[*n].source {
                        Source::Doubtful => 0,
                        Source::Missing(_) => 1,
                        Source::Found { .. } => 2,
                    });
                    for n in order {
                        ui.push_id(n, |ui| one_row(ui, &form.ask.rows[n], &mut form.values[n]));
                    }
                });
                ui.add_space(4.0);
                let ready = form.since.elapsed() > Duration::from_millis(700);
                if !ready {
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                }
                ui.add_enabled_ui(ready, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(primary(t("Doldur", "Fill in"))).clicked() {
                            said = Some(true);
                        }
                        if ui.button(t("Doldurma", "Do not")).clicked() {
                            said = Some(false);
                        }
                        ui.label(small(t("Form gönderilmez.", "The form is not sent.")));
                    });
                });
            });
        ui.add_space(4.0);
        if let Some(yes) = said {
            self.answer_form(yes);
        }
    }
}

/// Opens it in its own program; a text file only in Explorer, since a script is a text file too.
fn show_document(path: std::path::PathBuf) {
    std::thread::spawn(move || {
        let (desktop, name) = (kovan::desktop::Desktop::new(), path.display().to_string());
        let known = ["pdf", "docx", "xlsx", "png", "jpg", "jpeg"].contains(&kovan::document::kind(&path).as_str());
        let _ = if known { desktop.open(&name, "") } else { desktop.show_files(&[name]) };
    });
}

fn one_row(ui: &mut Ui, row: &Row, value: &mut String) {
    ui.horizontal_top(|ui| {
        let side = (ui.available_width() * 0.3).clamp(90.0, 190.0);
        ui.allocate_ui_with_layout(Vec2::new(side, 30.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_width(side);
            ui.add(egui::Label::new(&row.label).wrap());
        });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add(
                egui::TextEdit::singleline(value)
                    .margin(Margin::symmetric(9, 5))
                    .desired_width(ui.available_width() - 20.0)
                    .background_color(c().ground),
            );
            ui.add(egui::Label::new(source_line(row, value)).truncate());
            ui.add_space(5.0);
        });
    });
}
