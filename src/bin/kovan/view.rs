//! The middle of the window: top bar, chat, approval card and text box.

use crate::look::{self, bold, c, draw, icon_button, primary, small, soft, Icon};
use crate::{Act, Answer, App, Item, Notice, Updating};
use eframe::egui::{self, Align, Color32, Key, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use kovan::desktop;
use kovan::engines::{self, ENGINES};
use kovan::lang::t;
use kovan::policy::Mode;
use kovan::second::{Look, Opinion};
use kovan::session::clip;
use kovan::voice_models::Stage;
use std::time::Duration;

/// The chat is never wider than this: long lines are hard to read.
const COLUMN: f32 = 780.0;

/// A centred column, at most `COLUMN` wide.
fn column(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let width = ui.available_width().min(COLUMN);
    let side = ((ui.available_width() - width) / 2.0).max(0.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(side);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.set_width(width);
            add(ui);
        });
    });
}

fn stop_button(ui: &mut Ui) -> bool {
    let button = egui::Button::new(bold(t("Durdur", "Stop"), 14.0).color(Color32::WHITE)).fill(Color32::from_rgb(190, 62, 50));
    // (Without waiting for the release: it stops as soon as it is pressed.)
    let pressed = ui.add(button);
    pressed.is_pointer_button_down_on() || pressed.clicked()
}

impl App {
    pub fn show(&mut self, ctx: &egui::Context) {
        let wide = ctx.screen_rect().width() > 720.0;
        if self.settings.side && wide && !self.docked {
            self.side(ctx);
        }
        self.top(ctx, wide);
        self.bottom(ctx);
        self.middle(ctx);
        self.settings_window(ctx);
        self.recipe_window(ctx);
        self.lookout_window(ctx);
    }

    fn top(&mut self, ctx: &egui::Context, wide: bool) {
        let frame = egui::Frame::new().fill(c().ground).inner_margin(Margin::symmetric(14, 9));
        egui::TopBottomPanel::top("top").frame(frame).show_separator_line(false).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if self.docked {
                    let (spot, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    look::hexagon(ui.painter(), spot.center(), 7.5, c().honey);
                    ui.label(bold("Kovan", 14.5));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, Icon::Expand, 28.0, t("Büyüt", "Expand")).clicked() {
                            self.popped = None;
                            desktop::ASIDE.store(false, std::sync::atomic::Ordering::Relaxed); // (not again in this job)
                            self.undock();
                        }
                    });
                    return;
                }
                if !(self.settings.side && wide) {
                    if wide && icon_button(ui, Icon::Side, 30.0, t("Kenar çubuğunu göster", "Show the sidebar")).clicked() {
                        self.settings.side = true;
                        self.keep();
                    }
                    if icon_button(ui, Icon::Plus, 30.0, t("Yeni sohbet", "New chat")).clicked() && self.running.is_none() {
                        self.new_chat();
                    }
                }
                self.pickers(ui);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !(self.settings.side && wide) && icon_button(ui, Icon::Gear, 30.0, t("Ayarlar", "Settings")).clicked() {
                        self.show_settings = !self.show_settings;
                        self.look_for_engines();
                    }
                    if !self.model.is_empty() {
                        ui.add(egui::Label::new(small(&self.model)).truncate());
                    }
                });
            });
        });
    }

    /// The model of an engine: chosen from its own list, or written.
    pub fn model_menu(&mut self, ui: &mut Ui, engine: &str, width: f32) -> bool {
        self.model_menu_of(ui, engine, engine, width)
    }

    /// `slot`: whose choice it is; the second model has one of its own.
    pub fn model_menu_of(&mut self, ui: &mut Ui, engine: &str, slot: &str, width: f32) -> bool {
        let chosen = self.settings.models.get(slot).map(|m| m.trim().to_string()).unwrap_or_default();
        let known = self.lists.get(engine).and_then(|l| l.lock().unwrap().clone()).and_then(Result::ok).unwrap_or_default();
        let shown = match known.iter().find(|m| m.id == chosen) {
            Some(model) => model.name.clone(),
            None if chosen.is_empty() => t("Varsayılan model", "Default model").into(),
            None => chosen.clone(),
        };
        let mut pick = None;
        egui::ComboBox::from_id_salt(("model", slot))
            .selected_text(clip(&shown, 24))
            .width(width)
            .height(420.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                ui.set_min_width(300.0);
                if ui.selectable_label(chosen.is_empty(), t("Varsayılan", "Default")).clicked() {
                    pick = Some(String::new());
                }
                match self.models_of(engine, ui.ctx()) {
                    None => {
                        ui.label(small(t("Liste soruluyor…", "Asking for the list…")));
                        ui.set_min_height(360.0); // (the menu keeps the height it opens with)
                    }
                    Some(Err(why)) => {
                        ui.add(
                            egui::Label::new(
                                small(kovan::tr!("Liste alınamadı: {}", "The list could not be read: {}", clip(&why, 200))).color(c().red),
                            )
                            .wrap(),
                        );
                        if ui.button(t("Yeniden dene", "Try again")).clicked() {
                            self.lists.remove(engine);
                        }
                    }
                    Some(Ok(list)) => {
                        for model in list {
                            let mut text = egui::text::LayoutJob::default();
                            text.wrap.max_width = ui.available_width() - 24.0;
                            RichText::new(&model.name).color(c().ink).append_to(
                                &mut text,
                                ui.style(),
                                egui::FontSelection::Default,
                                Align::Min,
                            );
                            if !model.about.is_empty() {
                                small(format!("\n{}", model.about)).append_to(
                                    &mut text,
                                    ui.style(),
                                    egui::FontSelection::Default,
                                    Align::Min,
                                );
                            }
                            if ui.selectable_label(model.id == chosen, text).on_hover_text(&model.id).clicked() {
                                pick = Some(model.id);
                            }
                        }
                    }
                }
                ui.separator();
                let id = ui.id().with("written");
                let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
                let hint = t("başka bir ad yaz, Enter", "write another name, Enter");
                let field = ui.add(egui::TextEdit::singleline(&mut text).hint_text(soft(hint)).desired_width(f32::INFINITY));
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !text.trim().is_empty() {
                    pick = Some(text.trim().to_string());
                    text.clear();
                }
                ui.data_mut(|d| d.insert_temp(id, text));
                if pick.is_some() {
                    ui.memory_mut(|m| m.close_popup());
                }
            });
        let Some(pick) = pick.filter(|p| *p != chosen) else { return false };
        self.settings.models.insert(slot.into(), pick);
        self.model.clear();
        true
    }

    fn pickers(&mut self, ui: &mut Ui) {
        let mut changed = false;
        ui.add_enabled_ui(self.running.is_none(), |ui| {
            let shown = if self.settings.engine == "auto" { t("Otomatik", "Automatic") } else { engines::label(&self.settings.engine) };
            egui::ComboBox::from_id_salt("engine").selected_text(shown).width(140.0).show_ui(ui, |ui| {
                changed |= ui
                    .selectable_value(&mut self.settings.engine, "auto".into(), t("Otomatik", "Automatic"))
                    .on_hover_text(t(
                        "Kurulu CLI'leri sırayla dener: Claude Code, Codex, Copilot, agy. Biri yapamazsa öteki sürdürür.",
                        "Tries the installed CLIs in turn: Claude Code, Codex, Copilot, agy. If one cannot do it, the next goes on.",
                    ))
                    .changed();
                for ((id, _), found) in ENGINES.iter().zip(&self.found) {
                    let name = engines::label(id);
                    let text = if *found { RichText::new(name) } else { soft(kovan::tr!("{name}  (bulunamadı)", "{name}  (not found)")) };
                    changed |= ui.selectable_value(&mut self.settings.engine, id.to_string(), text).changed();
                }
            });
        });
        if self.settings.engine != "auto" {
            let engine = self.settings.engine.clone();
            let free = self.running.is_none();
            ui.add_enabled_ui(free, |ui| changed |= self.model_menu(ui, &engine, 130.0));
        }
        let mut mode = *self.rules.mode.lock().unwrap();
        egui::ComboBox::from_id_salt("mode")
            .selected_text(RichText::new(mode.label()).color(if mode == Mode::FullAuto { c().red } else { c().ink }))
            .width(130.0)
            .show_ui(ui, |ui| {
                for one in Mode::ALL {
                    if ui.selectable_value(&mut mode, one, one.label()).on_hover_text(one.about()).changed() {
                        *self.rules.mode.lock().unwrap() = mode;
                        self.settings.mode = mode;
                        changed = true;
                    }
                }
            })
            .response
            .on_hover_text(mode.about());
        if changed {
            self.preparing = false;
            self.keep();
        }
    }

    fn bottom(&mut self, ctx: &egui::Context) {
        let side = if self.docked { 10 } else { 18 };
        let frame = egui::Frame::new().fill(c().ground).inner_margin(Margin { left: side, right: side, top: 6, bottom: side.min(16) });
        egui::TopBottomPanel::bottom("bottom").frame(frame).show_separator_line(false).show(ctx, |ui| {
            column(ui, |ui| {
                self.leaving_card(ui);
                if self.asking.is_some() {
                    self.approval(ui);
                } else if self.human.is_some() {
                    self.human_card(ui);
                } else if self.filling.is_some() {
                    self.fill_card(ui);
                } else if self.form.is_some() {
                    self.form_card(ui);
                } else if self.plan.is_some() {
                    self.plan_card(ui);
                } else if self.question.is_some() {
                    self.ask_back(ui);
                }
                self.voice_strip(ui);
                if self.watching.is_some() {
                    self.watching_card(ui);
                } else if self.running.is_some() {
                    self.working_strip(ui);
                } else {
                    self.guests_strip(ui);
                    self.composer(ui);
                }
            });
        });
    }

    fn working_strip(&mut self, ui: &mut Ui) {
        let Some(stop) = self.running.clone() else { return };
        egui::Frame::new()
            .fill(c().field)
            .stroke(Stroke::new(1.0_f32, c().edge))
            .corner_radius(14)
            .inner_margin(Margin::symmetric(14, 9))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // A slowly blinking mark: waiting must not redraw the screen 60 times a second for nothing.
                    let glow = (ui.input(|i| i.time) * 2.5).sin() as f32 * 0.35 + 0.65;
                    let (spot, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    look::hexagon(ui.painter(), spot.center(), 6.5, c().honey.gamma_multiply(glow));
                    ui.ctx().request_repaint_after(Duration::from_millis(90));
                    let waits = desktop::WAITING.load(std::sync::atomic::Ordering::Relaxed);
                    let doing = if stop.is_set() {
                        t("Durduruluyor…", "Stopping…").to_string()
                    } else if waits {
                        t("Fareni bekliyorum, ara verince sürdüreceğim", "Waiting for your mouse, I go on when you pause").to_string()
                    } else if let Some(second) = &self.looking {
                        kovan::tr!("{second} bu adıma bakıyor…", "{second} is looking at this step…")
                    } else {
                        self.model_does()
                    };
                    ui.label(soft(doing));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if stop_button(ui) {
                            stop.set();
                        }
                        if !self.docked {
                            ui.label(small("Ctrl+Shift+F9"));
                        }
                    });
                });
            });
    }

    /// What the model is doing between two steps, and for how long.
    fn model_does(&self) -> String {
        let name = &self.engine;
        if let Some(Item::Step { state: None, began, now, .. }) = self.items.last() {
            let (time, quiet) = (began.elapsed().as_secs(), now.as_ref().map_or(*began, |now| now.1).elapsed().as_secs());
            return match time {
                0..5 => kovan::tr!("{name} çalışıyor", "{name} is working"),
                _ if quiet >= 60 && now.is_some() => kovan::tr!(
                    "Adım sürüyor · {} · {} yeni bir şey yazmadı",
                    "The step goes on · {} · nothing new for {}",
                    lasted(time),
                    lasted(quiet)
                ),
                _ => kovan::tr!("Adım sürüyor · {}", "The step goes on · {}", lasted(time)),
            };
        }
        let doing = match &self.writing {
            Some((tool, length)) => {
                let what = match tool.as_str() {
                    "run_powershell" => t("bir komut", "a command"),
                    "write_file" => t("bir dosya", "a file"),
                    "fill_form" => t("formun alanlarını", "the fields of the form"),
                    _ => t("sıradaki adımı", "the next step"),
                };
                if *length > 300 {
                    kovan::tr!("{name} {what} yazıyor ({length} karakter)", "{name} is writing {what} ({length} characters)")
                } else {
                    kovan::tr!("{name} {what} yazıyor", "{name} is writing {what}")
                }
            }
            None => kovan::tr!("{name} düşünüyor", "{name} is thinking"),
        };
        match self.heard.elapsed().as_secs() {
            0..5 => doing,
            quiet @ 5..60 => kovan::tr!("{doing} · {quiet} sn", "{doing} · {quiet} s"),
            quiet => kovan::tr!("{doing} · {} dk {} sn", "{doing} · {} min {} s", quiet / 60, quiet % 60),
        }
    }

    /// While the user shows the job: the last things seen and the button that ends it.
    fn watching_card(&mut self, ui: &mut Ui) {
        let Some(watching) = &self.watching else { return };
        let (mut done, mut leave) = (false, false);
        egui::Frame::new().fill(c().panel).stroke(Stroke::new(1.0_f32, c().red)).corner_radius(14).inner_margin(Margin::same(14)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.label(bold(kovan::tr!("Seni izliyorum: {} adım", "Watching you: {} steps", watching.seen.len()), 15.0));
            if watching.seen.is_empty() {
                ui.add(egui::Label::new(small(t("İşi her zamanki gibi yap. Bastığın düğmelerin ve yazdığın alanların adı kaydedilir; parolalar kaydedilmez.", "Do the job as you always do. The names of the buttons you press and the fields you write in are kept; passwords are not."))).wrap());
            }
            for seen in watching.seen.iter().rev().take(4).rev() {
                ui.add(egui::Label::new(small(seen.line())).truncate());
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                done = ui.add(primary(t("Bitirdim", "Done"))).clicked();
                leave = ui.button(t("Vazgeç", "Cancel")).clicked();
            });
        });
        if done || leave {
            self.stop_watching(done);
        }
    }

    fn composer(&mut self, ui: &mut Ui) {
        // Enter sends, Shift+Enter goes to a new line.
        let enter = ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift);
        let id = egui::Id::new("composer");
        let lit = ui.memory(|m| m.has_focus(id));
        let mut go = false;
        egui::Frame::new().fill(c().field).stroke(Stroke::new(1.0_f32, if lit { c().honey.gamma_multiply(0.7) } else { c().edge })).corner_radius(16).inner_margin(Margin { left: 16, right: 10, top: 10, bottom: 9 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            egui::ScrollArea::vertical().id_salt("writing").max_height(180.0).show(ui, |ui| {
                let field = egui::TextEdit::multiline(&mut self.input)
                    .id(id)
                    .frame(false)
                    .hint_text(soft(t("Bilgisayarında ne yapılsın?", "What should be done on your computer?")))
                    .desired_rows(if self.docked { 1 } else { 2 })
                    .desired_width(f32::INFINITY)
                    .margin(Margin::ZERO)
                    .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, Key::Enter));
                let field = ui.add(field);
                if self.frames < 3 {
                    field.request_focus();
                }
                go = enter && field.has_focus();
            });
            ui.horizontal(|ui| {
                if !self.docked {
                    let on = self.settings.background;
                    let chip = egui::Button::new(RichText::new(t("Arkada", "Behind")).size(13.0).color(if on { c().honey_ink } else { c().soft }))
                        .fill(if on { c().honey_wash } else { Color32::TRANSPARENT })
                        .stroke(Stroke::new(1.0_f32, if on { c().honey } else { c().edge }))
                        .corner_radius(12)
                        .min_size(Vec2::new(0.0, 26.0));
                    if ui.add(chip).on_hover_text(t("Sen bilgisayarını kullanırken arkada çalışsın: fareni, klavyeni ve öndeki pencereni almaz. Gerekirse ara vermeni bekler.", "Works behind you while you use the computer: it leaves your mouse, keyboard and front window alone. If it needs them it waits until you pause.")).clicked() {
                        self.settings.background = !on;
                        self.settings.visible &= on;
                        self.preparing = false;
                        desktop::BEHIND.store(!on, std::sync::atomic::Ordering::Relaxed);
                        self.keep();
                    }
                    ui.label(small(t("Enter gönderir, Shift+Enter alt satıra geçer", "Enter sends, Shift+Enter starts a new line")));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let ready = !self.input.trim().is_empty();
                    ui.add_enabled_ui(ready, |ui| {
                        let (rect, sent) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                        sent.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ready, t("Gönder", "Send")));
                        ui.painter().circle_filled(rect.center(), 17.0, if ready { c().honey } else { c().raised });
                        if sent.has_focus() {
                            ui.painter().circle_stroke(rect.center(), 19.0, Stroke::new(1.5_f32, c().honey_ink));
                        }
                        draw(ui.painter(), Icon::Send, rect.center(), 17.0, if ready { c().on_honey } else { c().soft });
                        go |= sent.on_hover_text(t("Gönder", "Send")).clicked();
                    });
                    go &= ready;
                    let hint = if self.awake { t("Sesli konuşmayı bitir", "End the voice conversation").to_string() } else { kovan::tr!("Sesli konuş ({})", "Talk by voice ({})", crate::panels::key_name(&self.settings.talk_key)) };
                    if icon_button(ui, if self.awake { Icon::Stop } else { Icon::Mic }, 34.0, &hint).clicked() {
                        self.toggle_voice(&ui.ctx().clone());
                    }
                });
            });
        });
        if go {
            self.begin(&ui.ctx().clone());
        }
    }

    /// While talking: what is heard, and the microphone.
    fn voice_strip(&mut self, ui: &mut Ui) {
        if !self.awake {
            return;
        }
        let Some(voice) = &self.voice else { return };
        let mut toggle = false;
        ui.horizontal(|ui| {
            let (spot, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
            let color = if self.muted {
                c().soft
            } else if self.voice_state.1 {
                c().red
            } else if self.voice_state.0.is_empty() {
                c().green
            } else {
                c().honey
            };
            // A ring that grows with the voice: shows that sound arrives.
            ui.painter().circle_filled(spot.center(), 4.5 + 6.5 * self.level.sqrt(), color.gamma_multiply(0.35));
            ui.painter().circle_filled(spot.center(), 4.5, color);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                toggle = ui
                    .button(if self.muted { t("Mikrofonu aç", "Unmute") } else { t("Mikrofonu kapat", "Mute") })
                    .on_hover_text("F9")
                    .clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let text = match (&self.queued, self.hearing.is_empty()) {
                        (_, false) => format!("“{}”", self.hearing),
                        (Some(next), _) => kovan::tr!("Sırada: {next}", "Next: {next}"),
                        _ if self.muted => t("Mikrofon kapalı", "Muted").into(),
                        _ if !self.voice_state.0.is_empty() => self.voice_state.0.clone(),
                        _ => t("Seni dinliyorum", "Listening").into(),
                    };
                    ui.add(
                        egui::Label::new(RichText::new(text).color(if self.hearing.is_empty() { c().soft } else { c().ink })).truncate(),
                    );
                });
            });
        });
        if toggle || ui.input(|i| i.key_pressed(Key::F9) && !i.modifiers.ctrl) {
            self.muted = !self.muted;
            voice.mute(self.muted);
        }
    }

    /// The row seen while another agent uses the computer (or is stopped).
    fn guests_strip(&mut self, ui: &mut Ui) {
        if self.door.is_none() {
            return;
        }
        let stopped = self.pause.is_set();
        let working = matches!(self.items.last(), Some(Item::Step { state: None, .. }))
            || self.guest_seen.is_some_and(|t| t.elapsed() < Duration::from_secs(20));
        if !stopped && !working {
            return;
        }
        ui.ctx().request_repaint_after(Duration::from_millis(500));
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if stopped {
                    t("Başka ajanlar durduruldu.", "Other agents are stopped.")
                } else {
                    t("Başka bir ajan bilgisayarı kullanıyor.", "Another agent is using the computer.")
                })
                .color(c().honey_ink),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if stopped {
                    if ui.button(t("Yeniden izin ver", "Allow again")).clicked() {
                        self.pause.clear();
                    }
                } else if stop_button(ui) {
                    self.pause.set();
                }
            });
        });
    }

    fn approval(&mut self, ui: &mut Ui) {
        let Some(ask) = &self.asking else { return };
        let mut said = None;
        egui::Frame::new()
            .fill(c().honey_wash)
            .stroke(Stroke::new(1.0_f32, c().honey))
            .corner_radius(14)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(bold(t("İzin veriyor musun?", "Do you allow it?"), 16.0));
                ui.add(egui::Label::new(&ask.why).wrap());
                egui::ScrollArea::vertical()
                    .id_salt("asking")
                    .max_height(if ui.ctx().screen_rect().height() < 600.0 { 90.0 } else { 180.0 })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(egui::Label::new(RichText::new(&ask.line).monospace()).wrap());
                        if ask.detail.len() > 4 {
                            ui.collapsing(small(t("Ayrıntı", "Details")), |ui| {
                                ui.add(egui::Label::new(RichText::new(&ask.detail).monospace().color(c().soft)).wrap());
                            });
                        }
                    });
                if let Some(look) = &ask.second {
                    show_opinion(ui, &look.lock().unwrap());
                }
                // If the card appears under the mouse just as it is clicked, it must not be approved by accident.
                let ready = ask.since.elapsed() > Duration::from_millis(700);
                if !ready {
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                }
                ui.add_enabled_ui(ready, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(primary(t("İzin ver", "Allow"))).clicked() {
                            said = Some(Answer::Once);
                        }
                        if ui.button(t("Reddet", "Refuse")).clicked() {
                            said = Some(Answer::No);
                        }
                        if ask.may_always
                            && ui
                                .button(t("Bu sohbette hep izin ver", "Always allow in this chat"))
                                .on_hover_text(t(
                                    "Bu tür adımlar yeni bir sohbete kadar sorulmaz.",
                                    "Steps of this kind are not asked again until a new chat.",
                                ))
                                .clicked()
                        {
                            said = Some(Answer::Always);
                        }
                    });
                });
            });
        ui.add_space(4.0);
        if let Some(said) = said {
            let _ = self.asking.take().unwrap().reply.send(said);
        }
    }

    fn human_card(&mut self, ui: &mut Ui) {
        let Some(human) = &self.human else { return };
        egui::Frame::new()
            .fill(c().honey_wash)
            .stroke(Stroke::new(1.0_f32, c().honey))
            .corner_radius(14)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(bold(t("Sıra sende: robot doğrulaması", "Your turn: a robot check"), 16.0));
                ui.add(
                    egui::Label::new(kovan::tr!(
                        "{} karşısında bir insan görmek istiyor. Kovan'ın tarayıcı penceresinde sen geç; geçince kendiliğinden sürer.",
                        "{} wants to see a person. Pass it in Kovan's browser window; the job goes on by itself.",
                        human.host
                    ))
                    .wrap(),
                );
                ui.horizontal(|ui| {
                    if ui.add(primary(t("Geçtim, sürdür", "Done, go on"))).clicked() {
                        let _ = human.reply.send(true);
                    }
                    if ui.button(t("Bu adımı bırak", "Give up this step")).clicked() {
                        let _ = human.reply.send(false);
                    }
                });
            });
        ui.add_space(4.0);
    }

    fn ask_back(&mut self, ui: &mut Ui) {
        let mut send = false;
        let Some(question) = &mut self.question else { return };
        egui::Frame::new()
            .fill(c().honey_wash)
            .stroke(Stroke::new(1.0_f32, c().honey))
            .corner_radius(14)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(bold(&question.text, 15.0)).wrap());
                ui.horizontal(|ui| {
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut question.answer)
                            .desired_width(ui.available_width() - 110.0)
                            .margin(Margin::same(8))
                            .hint_text(soft(t("Cevabın", "Your answer"))),
                    );
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    send = (ui.add(primary(t("Cevapla", "Answer"))).clicked() || enter) && !question.answer.trim().is_empty();
                });
            });
        ui.add_space(4.0);
        if send {
            let question = self.question.take().unwrap();
            self.items.push(Item::Note {
                text: kovan::tr!("Sorusu: {}\nCevabın: {}", "It asked: {}\nYour answer: {}", question.text, question.answer),
                bad: false,
            });
            let _ = question.reply.send(question.answer);
        }
    }

    fn notices(&mut self, ui: &mut Ui) {
        let mut gone = None;
        let mut act = None;
        for (n, Notice { text, bad, act: wanted }) in self.notices.iter().enumerate() {
            egui::Frame::new()
                .fill(c().raised)
                .stroke(Stroke::new(1.0_f32, if *bad { c().red } else { c().edge }))
                .corner_radius(10)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_top(|ui| {
                        let room = if wanted.is_some() { 150.0 } else { 40.0 };
                        ui.allocate_ui_with_layout(Vec2::new(ui.available_width() - room, 0.0), Layout::top_down(Align::LEFT), |ui| {
                            ui.add_space(4.0);
                            ui.add(egui::Label::new(text).wrap());
                        });
                        ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                            if icon_button(ui, Icon::Cross, 26.0, t("Kapat", "Dismiss")).clicked() {
                                gone = Some(n);
                                if let Some(Act::RunRecipe(name)) = wanted {
                                    act = Some(Act::SkipRecipe(name.clone()));
                                }
                            }
                            if let Some(wanted @ Act::Undo(_)) = wanted {
                                if ui.add_enabled(self.running.is_none(), egui::Button::new(t("Geri al", "Undo"))).clicked() {
                                    act = Some(wanted.clone());
                                    gone = Some(n);
                                }
                            }
                            if let Some(wanted @ Act::RunRecipe(_)) = wanted {
                                if ui.add_enabled(self.running.is_none(), egui::Button::new(t("Şimdi çalıştır", "Run now"))).clicked()
                                {
                                    act = Some(wanted.clone());
                                    gone = Some(n);
                                }
                            }
                        });
                    });
                });
        }
        if let Some(n) = gone {
            self.notices.remove(n);
        }
        match act {
            Some(Act::RunRecipe(name)) => self.run_recipe(&name, false, None, &ui.ctx().clone()),
            Some(Act::Undo(id)) => self.undo_batch(&id),
            Some(Act::SkipRecipe(name)) => {
                // A time that was skipped must not be asked about again at the next start.
                if let Some(recipe) = self.recipes.iter_mut().find(|r| r.name == name) {
                    recipe.last = Some(kovan::recipes::Run { at: chrono::Local::now().timestamp(), ok: false });
                }
                self.keep_recipes();
            }
            None => {}
        }
    }

    /// The voice models: asks before downloading, then shows how far it is.
    fn fetching_card(&mut self, ui: &mut Ui) {
        let Some(fetching) = &self.fetching else { return };
        let (mut go, mut close, only_card) = (false, false, fetching.only_card);
        let waiting = fetching.work.is_none();
        egui::Frame::new().fill(c().raised).stroke(Stroke::new(1.0_f32, if fetching.failed.is_some() { c().red } else { c().honey })).corner_radius(10).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let working = fetching.work.is_some();
            ui.label(bold(if working { t("Ses modelleri iniyor", "Downloading the voice models") } else if only_card { t("Ekran kartın yazıya dökmeyi çok hızlandırabilir", "Your graphics card can write speech down much faster") } else { t("Sesli konuşma için bir kez indirme gerekiyor", "Voice needs one download") }, 15.0));
            if let Some(why) = &fetching.failed {
                ui.add(egui::Label::new(small(kovan::tr!("Olmadı: {}. Kaldığı yerden sürer.", "That did not work: {}. It goes on from where it was.", clip(why, 200))).color(c().red)).wrap());
            }
            if working {
                let (part, text) = match &*fetching.stage.lock().unwrap() {
                    None => (0.0, t("Bağlanıyor…", "Connecting…").to_string()),
                    Some(Stage::Loading(done, all)) => (*done as f32 / (*all).max(1) as f32, format!("{} / {} MB", done / 1_000_000, all / 1_000_000)),
                    Some(Stage::Unpacking(part)) => (*part, t("Açılıyor ve denetleniyor…", "Unpacking and checking…").into()),
                };
                ui.add_space(4.0);
                ui.add(egui::ProgressBar::new(part.clamp(0.0, 1.0)).desired_height(8.0).fill(c().honey));
                ui.horizontal(|ui| {
                    ui.label(small(text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| close = ui.button(t("Durdur", "Stop")).clicked());
                });
            } else {
                let text = if only_card {
                    kovan::tr!("Bunun için bir model iner: {} MB. Kart bu modelle yalnız bu bilgisayarda çalışır, sesin hiçbir yere gitmez. Seçimi Ayarlar > Ses'ten değiştirebilirsin.", "It needs one more model: {} MB. The card runs it on this computer only; your voice goes nowhere. You can change the choice in Settings > Voice.", fetching.megabytes)
                } else {
                    kovan::tr!("{} MB iner, diskte 1,2 GB tutar (ekran kartının modeliyle 1,8 GB). Dinleyen ve konuşan modeller bu bilgisayarda çalışır, sesin hiçbir yere gitmez. Bitince kendiliğinden açılır.", "{} MB to download, 1.2 GB on disk (1.8 GB with the model for the graphics card). The models that listen and speak run on this computer; your voice goes nowhere. It starts by itself when done.", fetching.megabytes)
                };
                ui.add(egui::Label::new(small(text)).wrap());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    go = ui.add(crate::look::primary(t("İndir", "Download"))).clicked();
                    close = ui.button(if only_card { t("İşlemciyle devam et", "Go on with the processor") } else { t("Şimdi değil", "Not now") }).clicked();
                });
            }
        });
        if go {
            self.fetch_voice(&ui.ctx().clone());
        }
        if close && only_card && waiting {
            self.without_card(&ui.ctx().clone());
        } else if close {
            if let Some(stop) = self.fetching.take().and_then(|f| f.work) {
                stop.set();
            }
        }
    }

    fn middle(&mut self, ctx: &egui::Context) {
        let side = if self.docked { 12 } else { 18 };
        egui::CentralPanel::default().frame(egui::Frame::new().fill(c().ground).inner_margin(Margin::symmetric(side, 0))).show(ctx, |ui| {
            if self.fetching.is_some() {
                ui.add_space(8.0);
                column(ui, |ui| self.fetching_card(ui));
            }
            if !self.notices.is_empty() {
                ui.add_space(8.0);
                column(ui, |ui| self.notices(ui));
            }
            if self.items.is_empty() {
                column(ui, |ui| self.welcome(ui));
                return;
            }
            let mut to_recipe = false;
            egui::ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
                column(ui, |ui| {
                    ui.add_space(12.0);
                    let mut at = 0;
                    while at < self.items.len() {
                        let end =
                            self.items[at..].iter().position(|i| !matches!(i, Item::Step { .. })).map_or(self.items.len(), |n| at + n);
                        ui.push_id(at, |ui| {
                            if end > at {
                                let live = self.running.is_some() && end == self.items.len();
                                show_steps(ui, &self.items[at..end], live);
                            } else {
                                show_item(ui, &self.items[at]);
                            }
                        });
                        at = end.max(at + 1);
                    }
                    if self.running.is_none() {
                        to_recipe = self.after(ui);
                    }
                    ui.add_space(14.0);
                });
            });
            if to_recipe {
                self.recipe_from_chat();
            }
        });
    }

    /// Under a finished job: copy, make a recipe.
    fn after(&self, ui: &mut Ui) -> bool {
        let from = self.last_task();
        let answer = self.items[from..].iter().rev().find_map(|i| if let Item::Says(text) = i { Some(text.trim()) } else { None });
        let steps = self.items[from..].iter().any(|i| matches!(i, Item::Step { step: Some(_), .. }));
        let mut wanted = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if let Some(answer) = answer {
                if icon_button(ui, Icon::Copy, 28.0, t("Cevabı kopyala", "Copy the answer")).clicked() {
                    ui.ctx().copy_text(answer.into());
                }
            }
            if steps && !self.docked {
                let button = egui::Button::new(soft(t("Tarif olarak kaydet", "Save as a recipe"))).fill(Color32::TRANSPARENT);
                wanted = ui
                    .add(button)
                    .on_hover_text(t(
                        "Bu işi adıyla ya da belli saatlerde yeniden yaptır",
                        "Have this done again by its name or at set times",
                    ))
                    .clicked();
            }
        });
        wanted
    }

    fn welcome(&mut self, ui: &mut Ui) {
        if self.docked {
            ui.add_space(12.0);
            ui.label(soft(if self.awake {
                t("Söyle, yapayım.", "Tell me, and I will do it.")
            } else {
                t("Ne yapılsın?", "What should I do?")
            }));
            return;
        }
        ui.add_space((ui.available_height() * 0.16).max(12.0));
        ui.add(egui::Image::new((self.mark.id(), Vec2::splat(68.0))));
        ui.add_space(8.0);
        ui.label(bold(t("Ne yapılsın?", "What should I do?"), 28.0));
        ui.add(
            egui::Label::new(soft(t(
                "Yaz ya da söyle; seçtiğin model bilgisayarını senin yerine kullansın.",
                "Write it or say it; the model you choose uses your computer for you.",
            )))
            .wrap(),
        );
        ui.add_space(14.0);
        let ideas = [
            (Icon::Pencil, t("Not Defteri'ni aç ve bugünün yapılacaklar listesini yaz", "Open Notepad and write today's to-do list")),
            (
                Icon::File,
                t("İndirilenler klasöründe en çok yer kaplayan 10 dosyayı göster", "Show the 10 largest files in my Downloads folder"),
            ),
            (Icon::Globe, t("Bu hafta sonu hava nasıl olacak, webden bak", "Look up this weekend's weather on the web")),
            (Icon::Eye, t("Ekranımda ne var, kısaca anlat", "Tell me briefly what is on my screen")),
        ];
        let gap = 10.0;
        let two = ui.available_width() > 520.0;
        let width = if two { (ui.available_width() - gap) / 2.0 } else { ui.available_width() };
        let mut chosen = None;
        for pair in ideas.chunks(if two { 2 } else { 1 }) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (icon, text) in pair {
                    let (rect, card) = ui.allocate_exact_size(Vec2::new(width, 66.0), Sense::click());
                    card.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, *text));
                    let lit = card.hovered() || card.has_focus();
                    ui.painter().rect(
                        rect,
                        12.0,
                        if lit { c().raised } else { c().panel },
                        Stroke::new(1.0_f32, if lit { c().honey.gamma_multiply(0.6) } else { c().edge }),
                        egui::StrokeKind::Inside,
                    );
                    draw(ui.painter(), *icon, Pos2::new(rect.left() + 24.0, rect.center().y), 18.0, c().honey_ink);
                    let galley = ui.painter().layout(text.to_string(), egui::FontId::proportional(14.0), c().ink, width - 62.0);
                    ui.painter().galley(Pos2::new(rect.left() + 46.0, rect.center().y - galley.size().y / 2.0), galley, c().ink);
                    if card.clicked() {
                        chosen = Some(text.to_string());
                    }
                }
            });
        }
        if let Some(text) = chosen {
            self.input = text;
            ui.memory_mut(|m| m.request_focus(egui::Id::new("composer")));
        }
        ui.add_space(12.0);
        if !self.found.iter().take(4).any(|f| *f) {
            ui.add(egui::Label::new(RichText::new(t("Claude Code, Codex, Copilot CLI ya da agy bulunamadı. Kuruluysa Ayarlar'dan yolunu göster; yerel model de seçebilirsin.", "Claude Code, Codex, Copilot CLI and agy were not found. If one is installed, give its path in Settings; you can also choose a local model.")).color(c().honey_ink)).wrap());
        }
        ui.add(egui::Label::new(small(t("Ekran görüntüleri ve okunan metinler, seçtiğin modelin sağlayıcısına gider. Yerel model seçersen bilgisayarında kalır.", "Screenshots and the text that is read go to the provider of the model you choose. With a local model they stay on your computer."))).wrap());
    }

    pub fn update_pill(&mut self, ui: &mut Ui) {
        let text = match &self.updating {
            Updating::Nothing => return,
            Updating::Working => t("Güncelleniyor…", "Updating…").to_string(),
            Updating::Ready(fresh) => kovan::tr!("{} sürümüne güncelle", "Update to {}", fresh.version),
        };
        let ready = matches!(self.updating, Updating::Ready(_)) && self.running.is_none();
        let button = ui.vertical_centered_justified(|ui| ui.add_enabled(ready, primary(&text).min_size(Vec2::new(0.0, 34.0)))).inner;
        if button
            .on_hover_text(t(
                "Kovan kapanıp yeni sürümüyle açılır; ayarların ve sohbetlerin kalır.",
                "Kovan closes and opens again in the new version; your settings and chats stay.",
            ))
            .clicked()
        {
            self.install_update(&ui.ctx().clone());
        }
    }
}

/// "48 sn", "2 dk 14 sn"
fn lasted(seconds: u64) -> String {
    match seconds {
        0..60 => kovan::tr!("{seconds} sn", "{seconds} s"),
        _ => kovan::tr!("{} dk {} sn", "{} min {} s", seconds / 60, seconds % 60),
    }
}

/// What the second model says of the step on the card.
fn show_opinion(ui: &mut Ui, look: &Look) {
    let name = &look.name;
    let (text, color) = match &look.said {
        None => {
            ui.ctx().request_repaint_after(Duration::from_millis(300));
            (kovan::tr!("{name} de bakıyor… Beklemeden karar verebilirsin.", "{name} is looking too… You need not wait for it."), c().soft)
        }
        Some(Opinion { agrees: Some(true), why }) => (kovan::tr!("{name} de uygun buldu: {why}", "{name} agrees: {why}"), c().green),
        Some(Opinion { agrees: Some(false), why }) => (kovan::tr!("{name} katılmıyor: {why}", "{name} does not agree: {why}"), c().red),
        Some(Opinion { agrees: None, why }) => (kovan::tr!("{name} bakamadı: {why}", "{name} could not look: {why}"), c().soft),
    };
    ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
}

fn icon_for(tool: &str) -> Icon {
    match tool {
        "lookout" | "screenshot" | "zoom" | "read_ui" | "web_read" => Icon::Eye,
        "click" | "click_element" | "drag" | "scroll" | "move_mouse" | "web_click" | "web_scroll" => Icon::Pointer,
        "type_text" | "press_keys" | "set_text" | "web_type" | "fill_form" | "ask_user" => Icon::Pencil,
        "run_powershell" | "list_processes" | "end_process" => Icon::Prompt,
        "web_open" | "web_go" | "web_upload" | "web_fill" | "web_human" => Icon::Globe,
        "plan_files" | "undo_files" | "read_file" | "read_document" | "write_file" | "list_dir" | "show_files" => Icon::File,
        "clipboard_get" | "clipboard_set" => Icon::Copy,
        "wait" => Icon::Clock,
        "save_recipe" | "read_recipe" | "notify" => Icon::Save,
        "list_windows" | "window" | "open" => Icon::Window,
        _ => Icon::Right,
    }
}

/// Consecutive steps in one card: the last three while working, only their number when done.
fn show_steps(ui: &mut Ui, steps: &[Item], live: bool) {
    let id = ui.id().with("open");
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let failed = steps.iter().filter(|s| matches!(s, Item::Step { state: Some(false), .. })).count();
    egui::Frame::new()
        .fill(c().panel)
        .stroke(Stroke::new(1.0_f32, c().edge))
        .corner_radius(12)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
            let count = steps.len();
            let title = match (failed, live) {
                _ if count == 1 && failed == 0 => t("1 adım", "1 step").into(),
                (0, _) | (_, true) => kovan::tr!("{count} adım", "{count} steps"),
                _ => kovan::tr!("{count} adım, {failed} tanesi olmadı", "{count} steps, {failed} did not work"),
            };
            let (rect, head) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
            head.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::CollapsingHeader, true, &title));
            let y = rect.center().y;
            if live {
                look::hexagon(ui.painter(), Pos2::new(rect.left() + 9.0, y), 5.5, c().honey);
            } else {
                draw(ui.painter(), Icon::Check, Pos2::new(rect.left() + 9.0, y), 15.0, if failed == count { c().red } else { c().green });
            }
            ui.painter().text(
                Pos2::new(rect.left() + 26.0, y),
                egui::Align2::LEFT_CENTER,
                title,
                egui::FontId::proportional(13.5),
                if head.hovered() { c().ink } else { c().soft },
            );
            draw(ui.painter(), if open { Icon::Down } else { Icon::Right }, Pos2::new(rect.right() - 9.0, y), 14.0, c().soft);
            if head.clicked() {
                open = !open;
                ui.data_mut(|d| d.insert_temp(id, open));
            }
            let from = if open {
                0
            } else if live {
                count.saturating_sub(3)
            } else {
                count
            };
            for (n, step) in steps.iter().enumerate().skip(from) {
                ui.push_id(n, |ui| show_step(ui, step));
            }
        });
}

fn show_step(ui: &mut Ui, item: &Item) {
    let Item::Step { tool, line, detail, risk, state, result, picture, agreed, began, now, .. } = item else { return };
    let id = ui.id().with("step");
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let color = match state {
        None => c().honey_ink,
        Some(true) => c().soft,
        Some(false) => c().red,
    };
    let (rect, head) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 25.0), Sense::click());
    // A command that says what it does is shown by that; the command itself is in the details.
    let told = line.split_once('\n').filter(|_| tool == "run_powershell" && !line.starts_with(t("Komut:", "Command:")));
    let short = told.map_or_else(|| clip(&line.replace('\n', " / "), 200), |(about, _)| about.into());
    head.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::CollapsingHeader, true, &short));
    if head.hovered() || head.has_focus() {
        ui.painter().rect_filled(rect.expand2(Vec2::new(4.0, 0.0)), 6.0, c().raised);
    }
    draw(ui.painter(), icon_for(tool), Pos2::new(rect.left() + 9.0, rect.center().y), 14.0, color);
    let mut job = egui::text::LayoutJob::simple_singleline(
        short,
        egui::FontId::proportional(13.5),
        if *state == Some(false) { c().red } else { c().ink.gamma_multiply(0.85) },
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 34.0);
    let galley = ui.fonts(|f| f.layout_job(job));
    ui.painter().galley(Pos2::new(rect.left() + 26.0, rect.center().y - galley.size().y / 2.0), galley, c().ink);
    if head.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    if state.is_none() {
        if began.elapsed().as_secs() >= 3 {
            let place = Pos2::new(rect.right() - 2.0, rect.center().y);
            let time = lasted(began.elapsed().as_secs());
            let written = ui.painter().layout_no_wrap(time, egui::FontId::proportional(12.0), c().soft);
            let back = Rect::from_min_max(Pos2::new(place.x - written.size().x - 8.0, rect.top()), rect.max);
            ui.painter().rect_filled(back, 0.0, c().panel);
            ui.painter().galley(Pos2::new(place.x - written.size().x, place.y - written.size().y / 2.0), written, c().soft);
        }
        if let Some(line) = now.as_ref().map(|now| &now.0) {
            ui.horizontal(|ui| {
                ui.add_space(26.0);
                ui.add(egui::Label::new(RichText::new(line).monospace().size(11.5).color(c().soft)).truncate());
            });
        }
    }
    if let Some(agreed) = agreed {
        ui.horizontal(|ui| {
            ui.add_space(26.0);
            let text = egui::Label::new(small(agreed).color(c().green));
            ui.add(if open { text.wrap() } else { text.truncate() });
        });
    }
    if !open {
        return;
    }
    ui.horizontal_top(|ui| {
        ui.add_space(26.0);
        ui.vertical(|ui| {
            ui.label(small(match risk.as_str() {
                "looks" => t("Tür: bakar", "Kind: looks"),
                "risky" => t("Tür: riskli", "Kind: risky"),
                _ => t("Tür: kullanır", "Kind: uses"),
            }));
            if detail.len() > 4 {
                ui.add(egui::Label::new(RichText::new(detail).monospace().color(c().soft)).wrap());
            }
            if !result.is_empty() {
                ui.add(egui::Label::new(RichText::new(result).monospace()).wrap());
            }
            if let Some(picture) = picture {
                ui.add(egui::Image::new(picture).max_width(ui.available_width().min(520.0)).corner_radius(8));
            }
            ui.add_space(6.0);
        });
    });
}

fn show_item(ui: &mut Ui, item: &Item) {
    match item {
        Item::You(text) => {
            ui.add_space(8.0);
            // A short message sits in a short box.
            let most = ui.available_width() * 0.82 - 32.0;
            let body = egui::TextStyle::Body.resolve(ui.style());
            let width = ui.painter().layout(text.clone(), body, c().ink, most).size().x.ceil() + 1.0;
            ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                egui::Frame::new()
                    .fill(c().raised)
                    .corner_radius(egui::CornerRadius { nw: 14, ne: 14, sw: 14, se: 4 })
                    .inner_margin(Margin::symmetric(16, 10))
                    .show(ui, |ui| {
                        ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::LEFT), |ui| {
                            ui.add(egui::Label::new(text).wrap());
                        });
                    });
            });
            ui.add_space(8.0);
        }
        Item::Says(text) => {
            ui.add_space(2.0);
            look::markdown(ui, text.trim_end());
            ui.add_space(4.0);
        }
        Item::Note { text, bad } => {
            let color = if *bad { c().red } else { c().honey_ink };
            let label = ui.horizontal_top(|ui| {
                ui.add_space(12.0);
                ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            });
            let rect = label.response.rect;
            ui.painter().rect_filled(Rect::from_min_max(rect.left_top(), Pos2::new(rect.left() + 3.0, rect.bottom())), 1.5, color);
        }
        Item::Step { .. } => {}
    }
}
