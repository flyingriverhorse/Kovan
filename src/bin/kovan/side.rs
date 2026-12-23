//! The sidebar: new chat, recipes, history, settings.

use crate::look::{bold, c, icon_button, row, small, Icon};
use crate::App;
use eframe::egui::{self, Align, Layout, Margin, Pos2, Rect, Ui, Vec2};
use kovan::lang::t;
use kovan::recipes::Recipe;

/// The small button that appears at the right of a row under the mouse.
pub fn tail(ui: &mut Ui, row: Rect, nth: f32, icon: Icon, hint: &str) -> bool {
    let place = Rect::from_center_size(Pos2::new(row.right() - 17.0 - nth * 25.0, row.center().y), Vec2::splat(24.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(place));
    icon_button(&mut child, icon, 24.0, hint).clicked()
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(small(text));
    });
}

fn when(at: i64) -> &'static str {
    use chrono::{Local, TimeZone};
    let day = Local.timestamp_opt(at, 0).single().map(|d| d.date_naive()).unwrap_or_default();
    match (Local::now().date_naive() - day).num_days() {
        ..=0 => t("Bugün", "Today"),
        1 => t("Dün", "Yesterday"),
        2..=7 => t("Geçen 7 gün", "Last 7 days"),
        _ => t("Daha eski", "Older"),
    }
}

/// The next time of a recipe, in short.
fn next(recipe: &Recipe) -> String {
    if let Some(on) = &recipe.on {
        use kovan::triggers::Trigger;
        return match on {
            Trigger::File { .. } => t("dosya gelince", "on a file"),
            Trigger::Page { .. } => t("değişince", "on a change"),
            Trigger::Program { .. } => t("açılınca", "when open"),
        }
        .into();
    }
    let now = chrono::Local::now();
    let Some(at) = recipe.when.as_ref().and_then(|w| w.next(now)) else { return String::new() };
    match (at.date_naive() - now.date_naive()).num_days() {
        0 => at.format("%H:%M").to_string(),
        1 => kovan::tr!("yarın {}", "tomorrow {}", at.format("%H:%M")),
        _ => {
            use chrono::Datelike;
            format!("{} {}", kovan::recipes::day_name(at.weekday().number_from_monday() as u8), at.format("%H:%M"))
        }
    }
}

impl App {
    pub fn side(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::new().fill(c().panel).inner_margin(Margin::same(10));
        egui::SidePanel::left("side").frame(frame).resizable(false).exact_width(236.0).show_separator_line(false).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                ui.add(egui::Image::new((self.mark.id(), Vec2::splat(26.0))));
                ui.label(bold("Kovan", 16.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Side, 30.0, t("Kenar çubuğunu gizle", "Hide the sidebar")).clicked() {
                        self.settings.side = false;
                        self.keep();
                    }
                });
            });
            ui.add_space(8.0);
            let idle = self.running.is_none();
            ui.add_enabled_ui(idle, |ui| {
                if row(ui, Some((Icon::Plus, c().honey_ink)), t("Yeni sohbet", "New chat"), "", false, 0.0).clicked() {
                    self.new_chat();
                    ui.memory_mut(|m| m.request_focus(egui::Id::new("composer")));
                }
            });
            if row(ui, Some((Icon::Clock, c().honey_ink)), t("Yeni tarif", "New recipe"), "", false, 0.0)
                .on_hover_text(t("Bir işi adıyla ya da belli saatlerde yaptır", "Have a job done by its name or at set times"))
                .clicked()
            {
                self.edit(Recipe::default(), None);
            }
            ui.add_enabled_ui(idle, |ui| {
                if row(ui, Some((Icon::Eye, c().honey_ink)), t("Göster, öğrensin", "Show it how"), "", false, 0.0)
                    .on_hover_text(t(
                        "İşi bir kez kendin yap, Kovan izleyip tarif yapsın",
                        "Do a job once yourself; Kovan watches and makes a recipe of it",
                    ))
                    .clicked()
                {
                    self.watch_me(&ui.ctx().clone());
                }
            });
            if row(ui, Some((Icon::Bell, c().honey_ink)), t("Nöbetçi", "Lookout"), "", false, 0.0)
                .on_hover_text(t(
                    "Ekranda bir yeri izlesin, beklediğin olunca haber versin",
                    "Have a place on the screen watched and be told when it happens",
                ))
                .clicked()
            {
                self.setting = Some(crate::lookouts::Setting::new());
            }
            egui::TopBottomPanel::bottom("side-end")
                .frame(egui::Frame::new().inner_margin(Margin { top: 6, ..Default::default() }))
                .show_separator_line(false)
                .show_inside(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    self.update_pill(ui);
                    if row(ui, Some((Icon::Gear, c().soft)), t("Ayarlar", "Settings"), kovan::update::NOW, self.show_settings, 0.0)
                        .clicked()
                    {
                        self.show_settings = !self.show_settings;
                        self.look_for_engines();
                    }
                });
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                self.side_lookouts(ui);
                self.side_recipes(ui, idle);
                self.side_chats(ui, idle);
            });
        });
    }

    fn side_recipes(&mut self, ui: &mut Ui, idle: bool) {
        if self.recipes.is_empty() {
            return;
        }
        heading(ui, t("Tarifler", "Recipes"));
        let (mut run, mut edit) = (None, None);
        for (n, recipe) in self.recipes.iter().enumerate() {
            let missed = self.missed.contains(&recipe.name);
            let color = if missed { c().red } else { c().soft };
            let line = row(
                ui,
                Some((
                    if recipe.when.is_some() {
                        Icon::Clock
                    } else if recipe.on.is_some() {
                        Icon::Play
                    } else if recipe.taught {
                        Icon::Eye
                    } else {
                        Icon::Save
                    },
                    color,
                )),
                &recipe.name,
                &next(recipe),
                false,
                52.0,
            );
            let rect = line.rect;
            let line = line.on_hover_ui(|ui| {
                ui.set_max_width(320.0);
                ui.label(&recipe.task);
                if let Some(when) = &recipe.when {
                    ui.label(small(when.text()));
                }
                if let Some(on) = &recipe.on {
                    ui.label(small(on.text()));
                }
                if let Some(last) = &recipe.last {
                    use chrono::TimeZone;
                    let at =
                        chrono::Local.timestamp_opt(last.at, 0).single().map(|d| d.format("%d.%m %H:%M").to_string()).unwrap_or_default();
                    ui.label(small(if last.ok {
                        kovan::tr!("Son: {at}, oldu", "Last: {at}, done")
                    } else {
                        kovan::tr!("Son: {at}, tamamlanmadı", "Last: {at}, not finished")
                    }));
                }
            });
            if line.clicked() {
                edit = Some(n);
            }
            if ui.rect_contains_pointer(rect) {
                if tail(ui, rect, 0.0, Icon::Pencil, t("Düzenle", "Edit")) {
                    edit = Some(n);
                }
                if idle && tail(ui, rect, 1.0, Icon::Play, t("Çalıştır", "Run")) {
                    run = Some(recipe.name.clone());
                }
            }
        }
        if let Some(name) = run {
            self.run_recipe(&name, false, None, &ui.ctx().clone());
        } else if let Some(n) = edit {
            let recipe = self.recipes[n].clone();
            let old = recipe.name.clone();
            self.edit(recipe, Some(old));
        }
    }

    fn side_chats(&mut self, ui: &mut Ui, idle: bool) {
        let (mut open, mut forget, mut ask, mut keep) = (None, None, None, false);
        let mut group = "";
        for head in &self.chats {
            let now = when(head.at);
            if now != group {
                heading(ui, now);
                group = now;
            }
            if self.forgetting.as_ref() == Some(&head.id) {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(small(t("Silinsin mi?", "Delete it?")));
                    if ui.small_button(egui::RichText::new(t("Sil", "Delete")).color(c().red)).clicked() {
                        forget = Some(head.id.clone());
                    }
                    keep = ui.small_button(t("Vazgeç", "Cancel")).clicked();
                });
                continue;
            }
            let line = row(ui, None, &head.title, "", head.id == self.chat, 28.0);
            let rect = line.rect;
            if line.clicked() {
                open = Some(head.id.clone());
            }
            if ui.rect_contains_pointer(rect)
                && (idle || head.id != self.chat)
                && tail(ui, rect, 0.0, Icon::Trash, t("Sohbeti sil", "Delete the chat"))
            {
                ask = Some(head.id.clone());
            }
        }
        if ask.is_some() || keep || forget.is_some() {
            self.forgetting = ask;
        }
        if let Some(id) = forget {
            self.forget_chat(&id);
        } else if let Some(id) = open.filter(|id| idle && *id != self.chat) {
            self.open_chat(&id);
        }
    }
}
