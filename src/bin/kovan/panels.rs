//! The Settings and recipe editor windows.

use crate::look::{self, bold, c, choice, icon_button, primary, small, soft, switch, Icon};
use crate::{App, Start, Tab, Updating};
use eframe::egui::{self, Align, Color32, Layout, Margin, RichText, Ui, Vec2};
use kovan::engines::{self, ENGINES};
use kovan::lang::{self, t};
use kovan::recipes::{self, When};
use kovan::session::clip;
use kovan::triggers::{Trigger, OFTEN};
use kovan::voice_models::has_nvidia;
use kovan::{desktop, store, update};

const KEYS: [&str; 5] = ["ctrl+shift+space", "alt+shift+space", "ctrl+shift+f10", "ctrl+shift+k", ""];

pub fn key_name(key: &str) -> String {
    if key.is_empty() {
        return t("kısayol yok", "no shortcut").into();
    }
    key.split('+')
        .map(|p| match p {
            "space" => t("Boşluk", "Space").into(),
            p => p[..1].to_uppercase() + &p[1..],
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// A centred window with a darkened background. Returns whether Esc or the background was pressed.
pub fn window(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut Ui)) -> (bool, bool) {
    let screen = ctx.screen_rect();
    let shown =
        egui::Modal::new(egui::Id::new(id)).frame(egui::Frame::window(&ctx.style()).inner_margin(Margin::same(20))).show(ctx, |ui| {
            ui.set_width(width.min(screen.width() - 60.0));
            ui.set_height((screen.height() - 130.0).min(600.0));
            add(ui);
        });
    (ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !ctx.memory(|m| m.any_popup_open()), shown.backdrop_response.clicked())
}

pub fn line(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(Vec2::new(150.0, 30.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_width(150.0);
            ui.add(egui::Label::new(name).wrap());
        });
        add(ui);
    });
}

/// Chooses a microphone or a speaker; true if another one was chosen.
fn device(ui: &mut Ui, name: &str, id: &str, chosen: &mut String, all: &[String]) -> bool {
    let mut changed = false;
    line(ui, name, |ui| {
        let default = t("Windows'un varsayılanı", "Windows default");
        let shown = if chosen.is_empty() { default } else { chosen.as_str() };
        egui::ComboBox::from_id_salt(id).selected_text(clip(shown, 34)).width(260.0).show_ui(ui, |ui| {
            changed |= ui.selectable_value(chosen, String::new(), default).changed();
            for one in all {
                changed |= ui.selectable_value(chosen, one.clone(), one).changed();
            }
            if all.is_empty() {
                ui.label(small(t("Aygıtlar, konuşma açılınca listelenir.", "Devices are listed once voice is on.")));
            }
        });
    });
    changed
}

pub fn field<'a>(text: &'a mut String, hint: &str) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(text).hint_text(soft(hint)).margin(Margin::symmetric(9, 6)).background_color(c().raised)
}

pub fn heading(ui: &mut Ui, text: &str, about: &str) {
    ui.add_space(6.0);
    ui.label(bold(text, 15.0));
    if !about.is_empty() {
        ui.add(egui::Label::new(small(about)).wrap());
    }
}

impl App {
    pub fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut changed = false;
        let mut open = true;
        let (escaped, outside) = window(ctx, "settings", 620.0, |ui| {
            ui.horizontal(|ui| {
                ui.heading(t("Ayarlar", "Settings"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Cross, 30.0, t("Kapat", "Close")).clicked() {
                        open = false;
                    }
                });
            });
            let tabs = [
                (Tab::General, t("Genel", "General")),
                (Tab::Models, t("Modeller", "Models")),
                (Tab::Voice, t("Ses", "Voice")),
                (Tab::Vault, t("Parolalar", "Passwords")),
                (Tab::Agents, t("Başka ajanlar", "Other agents")),
            ];
            choice(ui, &mut self.tab, &tabs);
            ui.add_space(4.0);
            egui::ScrollArea::vertical().id_salt(self.tab as u8).auto_shrink(false).show(ui, |ui| {
                ui.set_width(ui.available_width() - 12.0);
                changed = match self.tab {
                    Tab::General => self.general(ui),
                    Tab::Models => self.models(ui),
                    Tab::Voice => self.voice_settings(ui),
                    Tab::Vault => {
                        self.vault(ui);
                        false
                    }
                    Tab::Agents => self.agents(ui),
                };
                ui.add_space(10.0);
            });
        });
        open &= !escaped && !outside;
        if changed {
            self.keep();
            self.look_for_engines();
        }
        self.show_settings = open;
        if !open || self.tab != Tab::Voice {
            self.sample = None;
            *self.sample_state.lock().unwrap() = Default::default();
        }
        if !open {
            // A half-written password must not stay in memory.
            (self.kept, self.adding, self.vault_problem) = (None, Default::default(), None);
        }
    }

    fn general(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        let mut look = false;
        line(ui, "Dil / Language", |ui| {
            let mut now = if lang::english() { "en" } else { "tr" };
            if choice(ui, &mut now, &[("tr", "Türkçe"), ("en", "English")]) {
                self.settings.interface = now.into();
                lang::choose(now);
                look = true;
                if let Some(talker) = &self.voice {
                    talker.configure(&self.settings.voice);
                }
            }
        });
        line(ui, t("Görünüm", "Appearance"), |ui| {
            let mut now = self.settings.theme.clone();
            if choice(
                ui,
                &mut now,
                &[
                    (String::new(), t("Windows gibi", "Like Windows")),
                    ("light".into(), t("Açık", "Light")),
                    ("dark".into(), t("Koyu", "Dark")),
                ],
            ) {
                self.settings.theme = now;
                look = true;
            }
        });
        line(ui, t("Çalışması", "How it works"), |ui| {
            let mut now = if self.settings.background {
                2
            } else if self.settings.visible {
                1
            } else {
                0
            };
            if choice(ui, &mut now, &[(0, t("Kendi seçsin", "Its choice")), (1, t("Göz önünde", "In view")), (2, t("Arkada", "Behind"))])
            {
                (self.settings.visible, self.settings.background) = (now == 1, now == 2);
                look = true;
            }
        });
        ui.add(
            egui::Label::new(small(match (self.settings.visible, self.settings.background) {
                (true, _) => t(
                    "Her şeyi pencerelerde, gözünün önünde yapar; daha yavaştır.",
                    "Does everything in windows, before your eyes; slower.",
                ),
                (_, true) => t(
                    "Sen çalışırken arkada yapar: fareni, klavyeni ve öndeki pencereni almaz. Gerekirse ara vermeni bekler.",
                    "Works behind you: it leaves your mouse, keyboard and front window alone. If it needs them it waits until you pause.",
                ),
                _ => t("Kısa işleri komutla, gerekeni pencerede yapar.", "Short jobs by command, the rest in windows."),
            }))
            .wrap(),
        );
        line(ui, t("Konuşma kısayolu", "Talk shortcut"), |ui| {
            egui::ComboBox::from_id_salt("talk-key").selected_text(key_name(&self.settings.talk_key)).width(190.0).show_ui(ui, |ui| {
                for key in KEYS {
                    look |= ui.selectable_value(&mut self.settings.talk_key, key.into(), key_name(key)).changed();
                }
            });
            if !self.tray.key_works.load(std::sync::atomic::Ordering::Relaxed) {
                ui.label(small(t("Başka bir program kullanıyor", "Another program uses it")).color(c().red));
            }
        });
        if look {
            self.apply_look(&ui.ctx().clone());
            changed = true;
        }
        ui.separator();
        changed |= switch(
            ui,
            &mut self.settings.stay,
            t("Kapatınca saatin yanında kalsın", "Stay next to the clock when closed"),
            t(
                "Tarifler saatinde çalışsın ve kısayol her yerden açsın diye.",
                "So that recipes run on time and the shortcut works from anywhere.",
            ),
        );
        if switch(
            ui,
            &mut self.with_windows,
            t("Windows'la birlikte açılsın", "Open with Windows"),
            t("Gizli açılır, saatin yanında bekler.", "Opens hidden and waits next to the clock."),
        ) {
            if let Err(why) = desktop::start_with_windows(self.with_windows) {
                self.with_windows = !self.with_windows;
                self.tell(why, true);
            }
        }
        changed |= switch(
            ui,
            &mut self.settings.aside,
            t("Tam ekran bir uygulamada kenara çekilsin", "Move aside for a program that fills the screen"),
            t(
                "Kovan sağ kenarda okunur kalır, uygulama yanına sığacak kadar daralır.",
                "Kovan stays readable at the right edge; the program becomes narrower beside it.",
            ),
        );
        changed |= switch(
            ui,
            &mut self.settings.glow,
            t("Çalışırken ekranın kenarları parlasın", "Light the edges of the screen while it works"),
            t(
                "Çalışırken hafif bal rengi, seni beklerken belirgin, seni izlerken kırmızı. Tıklamaların içinden geçer.",
                "A faint honey colour while working, stronger while waiting for you, red while watching you. Clicks go through it.",
            ),
        );
        changed |= switch(
            ui,
            &mut self.settings.history,
            t("Sohbetleri sakla", "Keep chats"),
            t(
                "Bu bilgisayarda durur. Ekran görüntüleri ve klavyeden yazılanlar saklanmaz.",
                "They stay on this computer. Screenshots and typed text are not kept.",
            ),
        );
        ui.separator();
        line(ui, t("Web işleri", "Web pages"), |ui| {
            let all = [(false, t("Kovan'ın penceresi", "Kovan's window")), (true, t("Benim tarayıcım", "My browser"))];
            changed |= choice(ui, &mut self.settings.own_browser, &all);
        });
        line(ui, t("Tarayıcı", "Browser"), |ui| {
            let found = kovan::web::browser()
                .and_then(|p| p.file_stem().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| t("bulunamadı", "not found").into());
            changed |= ui
                .add(
                    field(&mut self.settings.browser, &kovan::tr!("boşsa bulunan: {found}", "empty: the one found, {found}"))
                        .desired_width(f32::INFINITY),
                )
                .lost_focus();
        });
        ui.add(
            egui::Label::new(small(if self.settings.own_browser {
                t(
                    "Her gün kullandığın tarayıcıda, açık hesaplarınla yeni bir pencerede çalışır. Daha yavaştır, model o pencerede açık hesaplarını görür ve parolaları sen girersin.",
                    "Works in a new window of the browser you use every day, with your accounts signed in. It is slower, the model sees your accounts in that window, and you enter the passwords yourself.",
                )
            } else {
                t(
                    "Kovan web işlerini kendi tarayıcı penceresinde yapar. Sitelere orada bir kez giriş yap, girişin kalır.",
                    "Kovan does web work in a browser window of its own. Sign in to sites there once; it stays signed in.",
                )
            }))
            .wrap(),
        );
        ui.separator();
        line(ui, t("Güncelleme", "Updates"), |ui| {
            let ready = !matches!(self.updating, Updating::Working);
            if ui.add_enabled(ready, egui::Button::new(t("Şimdi bak", "Look now"))).clicked() {
                self.looked = Some(t("Bakılıyor…", "Looking…").into());
                self.look_for_update(&ui.ctx().clone(), true);
            }
            let text = match (&self.updating, &self.looked) {
                (Updating::Ready(fresh), _) => {
                    kovan::tr!("{} hazır, düğmesi sol altta", "{} is ready, its button is at the bottom left", fresh.version)
                }
                (_, Some(text)) => text.clone(),
                _ => kovan::tr!("Bu sürüm: {}", "This version: {}", update::NOW),
            };
            ui.add(egui::Label::new(small(text)).truncate());
        });
        line(ui, t("GitHub deposu", "GitHub repository"), |ui| {
            let hint = if update::OURS.is_empty() {
                t("isteğe bağlı: sahip/ad", "optional: owner/name").to_string()
            } else {
                kovan::tr!("{} (bakmasın istersen: off)", "{} (write off to stop looking)", update::OURS)
            };
            changed |= ui.add(field(&mut self.settings.update_repo, &hint).desired_width(f32::INFINITY)).lost_focus();
        });
        ui.add(
            egui::Label::new(small(t(
                "Kovan'ın klasörüne konan yeni bir Kovan-….zip kendiliğinden bulunur. Depo yazarsan son sürümüne de bakar.",
                "A newer Kovan-….zip placed in Kovan's folder is found by itself. With a repository, its latest release is checked too.",
            )))
            .wrap(),
        );
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button(t("Günlük klasörünü aç", "Open the log folder")).clicked() {
                let _ = std::fs::create_dir_all(store::log_folder());
                let _ = std::process::Command::new("explorer.exe").arg(store::log_folder()).spawn();
            }
            ui.add(
                egui::Label::new(small(t(
                    "Yapılan her adım burada kayıtlı. Klavyeden yazılanın yalnız uzunluğu tutulur.",
                    "Every step is recorded here. Of what is typed only the length is kept.",
                )))
                .wrap(),
            );
        });
        changed
    }

    fn models(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        heading(
            ui,
            t("Komut satırı ajanları", "Command-line agents"),
            t(
                "Modeli listesinden seç; varsayılan, CLI'nin kendi ayarıdır. Yol boşsa bulunan program kullanılır.",
                "Choose the model from its own list; the default is the CLI's own setting. With no path, the program that is found.",
            ),
        );
        for (index, (id, name)) in ENGINES.iter().take(4).enumerate() {
            line(ui, name, |ui| {
                let found = self.found.get(index).copied().unwrap_or(false);
                let (spot, seen) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
                look::draw(
                    ui.painter(),
                    if found { Icon::Check } else { Icon::Cross },
                    spot.center(),
                    14.0,
                    if found { c().green } else { c().soft },
                );
                seen.on_hover_text(if found { t("bulundu", "found") } else { t("bulunamadı", "not found") });
                changed |= self.model_menu(ui, id, 150.0);
                let path = self.settings.paths.entry(id.to_string()).or_default();
                changed |= ui.add(field(path, t("programın yolu", "path of the program")).desired_width(f32::INFINITY)).lost_focus();
            });
        }
        ui.separator();
        heading(
            ui,
            t("Yerel model / API", "Local model / API"),
            t(
                "OpenAI uyumlu her sunucu: Ollama, LM Studio, llama.cpp, OpenRouter…",
                "Any OpenAI-compatible server: Ollama, LM Studio, llama.cpp, OpenRouter…",
            ),
        );
        line(ui, t("Adres", "Address"), |ui| {
            if ui.add(field(&mut self.settings.api_url, "http://…/v1").desired_width(f32::INFINITY)).lost_focus() {
                self.lists.remove("api");
                changed = true;
            }
        });
        line(ui, "Model", |ui| {
            changed |= self.model_menu(ui, "api", 260.0);
        });
        line(ui, t("Anahtar", "Key"), |ui| {
            let hint = if self.api_key_set { t("kayıtlı", "saved") } else { t("gerekiyorsa", "if needed") };
            ui.add(field(&mut self.api_key, hint).password(true).desired_width(220.0));
            if ui.button(t("Kaydet", "Save")).clicked() && !self.api_key.trim().is_empty() {
                match desktop::save_key("api", self.api_key.trim()) {
                    Ok(()) => self.api_key_set = true,
                    Err(why) => self.tell(why, true),
                }
                self.api_key.clear();
            }
            if self.api_key_set && ui.button(t("Sil", "Delete")).clicked() {
                let _ = desktop::save_key("api", "");
                self.api_key_set = false;
            }
        });
        changed |= switch(
            ui,
            &mut self.settings.api_images,
            t("Bu model resim anlıyor", "This model understands pictures"),
            t("Ekran görüntüleri de gönderilir.", "Screenshots are sent to it too."),
        );
        ui.separator();
        changed | self.second_settings(ui)
    }

    fn second_settings(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        heading(
            ui,
            t("İkinci görüş", "Second opinion"),
            t(
                "Riskli bir adımda başka bir model de bakar ve ne dediği onay kartında yazar. “Tam otomatik”te ikisi anlaşırsa iş sürer, anlaşamazlarsa sana sorulur. O adım ve isteğin seçtiğin modele de gönderilir; yalnızca riskli adımlarda kota harcar.",
                "On a risky step another model looks too, and what it says is on the approval card. On “Full auto” the job goes on if both agree; if not, you are asked. The step and your request are sent to that model too; it uses quota only on risky steps.",
            ),
        );
        line(ui, t("Bakan model", "Who looks"), |ui| {
            let off = t("Kapalı", "Off");
            let shown = if self.settings.second.is_empty() { off } else { engines::label(&self.settings.second) };
            let before = self.settings.second.clone();
            egui::ComboBox::from_id_salt("second").selected_text(shown).width(150.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.settings.second, String::new(), off);
                for ((id, _), found) in ENGINES.iter().zip(&self.found) {
                    if *found || *id == before {
                        ui.selectable_value(&mut self.settings.second, id.to_string(), engines::label(id));
                    }
                }
            });
            if self.settings.second != before {
                self.settings.models.remove("second"); // (a model of the other engine)
                changed = true;
            }
            let engine = self.settings.second.clone();
            if !engine.is_empty() {
                changed |= self.model_menu_of(ui, &engine, "second", 200.0);
            }
        });
        if !self.settings.second.is_empty() && self.settings.second == self.settings.engine {
            ui.add(
                egui::Label::new(small(t(
                    "Aynı model aynı yanılgıya düşebilir: işi yapandan başka birini seçmen daha iyi.",
                    "The same model can make the same mistake: another one than the one doing the job is better.",
                )))
                .wrap(),
            );
        }
        changed
    }

    fn voice_settings(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        ui.add(
            egui::Label::new(small(t(
                "Bilgisayarının içinde çalışır; sesin hiçbir yere gönderilmez ve kaydedilmez.",
                "It runs inside your computer; your voice is sent nowhere and not recorded.",
            )))
            .wrap(),
        );
        let talk = if self.awake { t("Konuşmayı bitir", "End the conversation") } else { t("Konuşmaya başla", "Start talking") };
        let how = kovan::tr!(
            "Yazı kutusundaki mikrofon ya da her yerden {} de aynı işi yapar.",
            "The microphone beside the text box, or {} anywhere, does the same.",
            key_name(&self.settings.talk_key)
        );
        ui.horizontal(|ui| {
            if ui.add(primary(talk)).clicked() {
                self.toggle_voice(&ui.ctx().clone());
            }
            ui.add(egui::Label::new(small(&how)).wrap());
        });
        if switch(ui, &mut self.settings.wake, t("“Hey Kovan” deyince uyansın", "Wake up at “Hey Kovan”"), t("Mikrofon sürekli açık kalır, ama uyanana dek yalnız bu iki sözcük aranır. Açıkken Windows bilgisayarı kendiliğinden uyutmayabilir.", "The microphone stays on, but until it wakes only these two words are looked for. While on, Windows may not put the computer to sleep by itself.")) {
            changed = true;
            let ctx = ui.ctx().clone();
            if self.settings.wake && self.voice.is_none() {
                self.open_ears(&ctx, true);
            } else if !self.settings.wake && !self.awake {
                drop(self.voice.take());
            }
        }
        if self.voice.is_some() && !self.voice_state.0.is_empty() {
            ui.add(egui::Label::new(small(&self.voice_state.0).color(if self.voice_state.1 { c().red } else { c().honey_ink })).wrap());
        }
        ui.separator();
        let languages: [(&str, &str); 3] = [
            ("", t("Türkçe ve İngilizce", "Turkish and English")),
            ("tr", t("Yalnız Türkçe", "Turkish only")),
            ("en", t("Yalnız İngilizce", "English only")),
        ];
        let mut tuned = false;
        let mut try_out = false;
        let mut other_ears = false;
        let voice = &mut self.settings.voice;
        line(ui, t("Anladığı dil", "Understands"), |ui| {
            let shown = languages.iter().find(|(id, _)| *id == voice.language).map_or("?", |(_, n)| *n);
            egui::ComboBox::from_id_salt("language").selected_text(shown).width(260.0).show_ui(ui, |ui| {
                for (id, name) in languages {
                    tuned |= ui.selectable_value(&mut voice.language, id.into(), name).changed();
                }
            });
        });
        line(ui, t("Yazıya döken", "Written down by"), |ui| {
            let automatic = if has_nvidia() {
                t("Otomatik (ekran kartı)", "Automatic (graphics card)")
            } else {
                t("Otomatik (işlemci)", "Automatic (processor)")
            };
            let kinds = [("", automatic), ("card", t("Ekran kartı", "Graphics card")), ("cpu", t("İşlemci", "Processor"))];
            let shown = kinds.iter().find(|(id, _)| *id == voice.ears).map_or("?", |(_, n)| *n);
            egui::ComboBox::from_id_salt("ears").selected_text(shown).width(260.0).show_ui(ui, |ui| {
                for (id, name) in kinds {
                    other_ears |= ui.selectable_value(&mut voice.ears, id.into(), name).changed();
                }
            });
        });
        let (ears, bad) = &self.ears_now;
        if *bad {
            let text = kovan::tr!(
                "Ekran kartı kullanılamadı, işlemci yazıyor: {ears}",
                "The graphics card could not be used, the processor writes: {ears}"
            );
            ui.add(egui::Label::new(small(&text).color(c().red)).wrap());
        } else if !ears.is_empty() {
            ui.add(egui::Label::new(small(&kovan::tr!("Şu an: {ears}", "Now: {ears}"))).wrap());
        }
        tuned |= device(ui, t("Mikrofon", "Microphone"), "microphone", &mut voice.microphone, &self.microphones);
        if voice.microphone.to_lowercase().contains("hands-free") {
            let text = t(
                "Bu, kulaklığın Bluetooth mikrofonu: açıkken Kovan'ın sesi gelmeyebilir. Duymuyorsan başka bir mikrofon seç.",
                "This is the headset's Bluetooth microphone: while it is on you may not hear Kovan. If so, choose another one.",
            );
            ui.add(egui::Label::new(small(text).color(c().honey_ink)).wrap());
        }
        tuned |= device(ui, t("Hoparlör", "Speaker"), "output", &mut voice.output, &self.speakers);
        line(ui, t("Kovan'ın sesi", "Kovan's voice"), |ui| {
            egui::ComboBox::from_id_salt("speaker")
                .selected_text(kovan::tr!("Ses {}", "Voice {}", voice.speaker + 1))
                .width(120.0)
                .show_ui(ui, |ui| {
                    for one in 0..10 {
                        if ui.selectable_value(&mut voice.speaker, one, kovan::tr!("Ses {}", "Voice {}", one + 1)).changed() {
                            tuned = true;
                            try_out = true;
                        }
                    }
                });
            try_out |= ui.button(t("Dinle", "Listen")).clicked();
            let (said, bad) = &*self.sample_state.lock().unwrap();
            if !self.awake && !said.is_empty() {
                ui.add(egui::Label::new(small(said).color(if *bad { c().red } else { c().honey_ink })).truncate()).on_hover_text(said);
            }
        });
        line(ui, t("Hız", "Speed"), |ui| tuned |= ui.add(egui::Slider::new(&mut voice.rate, 0.7..=1.8).step_by(0.05)).changed());
        line(ui, t("Sen susunca bekle", "Wait when you pause"), |ui| {
            tuned |= ui.add(egui::Slider::new(&mut voice.pause, 0.6..=3.0).step_by(0.1).suffix(t(" sn", " s"))).changed();
        });
        tuned |= switch(
            ui,
            &mut voice.interrupt,
            t("Konuşurken sözünü kesebileyim", "Let me interrupt while it speaks"),
            t("Kapalıyken yalnız “dur” gibi açık sözler keser.", "When off, only clear words such as “stop” interrupt."),
        );
        if let Some(talker) = &self.voice {
            if tuned {
                talker.configure(&self.settings.voice);
            }
        }
        if try_out {
            self.try_voice(&ui.ctx().clone());
        }
        if other_ears {
            self.change_ears(&ui.ctx().clone());
        }
        changed | tuned | other_ears
    }

    fn agents(&mut self, ui: &mut Ui) -> bool {
        let changed = switch(
            ui,
            &mut self.settings.guests,
            t(
                "Claude Code, Codex, Copilot, KOLONİ Kovan'ı araç olarak kullanabilsin",
                "Let Claude Code, Codex, Copilot and KOLONİ use Kovan as a tool",
            ),
            t("Onaylar, adımlar ve Durdur yine bu pencerede olur.", "Approvals, steps and Stop stay in this window."),
        );
        if changed {
            self.open_or_close_door(&ui.ctx().clone());
        }
        if self.settings.guests {
            ui.add(
                egui::Label::new(small(t(
                    "Bir kez ekle: düğme komutu panoya kopyalar, terminale yapıştır. KOLONİ'de Araçlar > Sunucular > Ekle'ye yapıştır.",
                    "Add it once: a button copies the command, paste it in a terminal. In KOLONİ paste it under Tools > Servers > Add.",
                )))
                .wrap(),
            );
            ui.horizontal_wrapped(|ui| {
                for (name, text) in guest_lines() {
                    if ui.button(name).on_hover_text(&text).clicked() {
                        ui.ctx().copy_text(text);
                        self.copied = Some(name);
                    }
                }
            });
            if let Some(name) = self.copied {
                ui.label(small(kovan::tr!("{name} için olan kopyalandı.", "Copied the one for {name}.")).color(c().green));
            }
        }
        changed
    }

    pub fn recipe_window(&mut self, ctx: &egui::Context) {
        let Some(edit) = &mut self.editing else { return };
        let (mut save, mut close, mut delete) = (false, false, false);
        let (escaped, _) = window(ctx, "recipe", 640.0, |ui| {
            ui.horizontal(|ui| {
                ui.heading(if edit.old.is_some() { t("Tarifi düzenle", "Edit the recipe") } else { t("Yeni tarif", "New recipe") });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close |= icon_button(ui, Icon::Cross, 30.0, t("Kapat", "Close")).clicked()
                });
            });
            egui::TopBottomPanel::bottom("recipe-end")
                .frame(egui::Frame::new().inner_margin(Margin { top: 12, ..Default::default() }))
                .show_separator_line(false)
                .show_inside(ui, |ui| {
                    if let Some(why) = &edit.problem {
                        ui.label(RichText::new(why).color(c().red));
                    }
                    ui.horizontal(|ui| {
                        save = ui.add(primary(t("Kaydet", "Save"))).clicked();
                        close |= ui.button(t("Vazgeç", "Cancel")).clicked();
                        if edit.old.is_some() {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                delete = ui
                                    .add(
                                        egui::Button::new(RichText::new(t("Tarifi sil", "Delete the recipe")).color(c().red))
                                            .fill(Color32::TRANSPARENT),
                                    )
                                    .clicked();
                            });
                        }
                    });
                });
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.set_width(ui.available_width() - 12.0);
                ui.label(t("Adı", "Name"));
                ui.add(field(&mut edit.recipe.name, t("Raporu indir", "Download the report")).desired_width(f32::INFINITY));
                ui.label(small(t("Bunu yazman ya da söylemen onu çalıştırmaya yeter.", "Writing or saying this is enough to run it.")));
                ui.add_space(4.0);
                ui.label(t("Ne yapılsın", "What to do"));
                let hint = if edit.recipe.taught {
                    t(
                        "Gösterdiğin işi bir cümleyle anlat: “Seçtiğim faturayı muhasebe programına gir”",
                        "Say in a sentence what you showed: “Enter the invoice I chose into the accounting program”",
                    )
                } else {
                    t(
                        "Elektrik şirketinin sitesinden bu ayın faturasını indir, Belgeler\\Faturalar klasörüne koy",
                        "Download this month's bill from the power company's site and put it in Documents\\Bills",
                    )
                };
                ui.add(
                    egui::TextEdit::multiline(&mut edit.recipe.task)
                        .hint_text(soft(hint))
                        .desired_rows(4)
                        .desired_width(f32::INFINITY)
                        .margin(Margin::same(9))
                        .background_color(c().raised),
                );
                ui.add_space(6.0);
                ui.label(t("Ne zaman çalışsın", "When to run"));
                choice(
                    ui,
                    &mut edit.start,
                    &[
                        (Start::ByHand, t("Ben deyince", "When I say")),
                        (Start::Time, t("Saatinde", "At a time")),
                        (Start::File, t("Dosya gelince", "On a new file")),
                        (Start::Page, t("Sayfa değişince", "On a page change")),
                        (Start::Program, t("Program açılınca", "When a program opens")),
                    ],
                );
                match edit.start {
                    Start::ByHand => {}
                    Start::Time => {
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut edit.hour).range(0..=23).custom_formatter(|n, _| format!("{n:02.0}")));
                            ui.label(":");
                            ui.add(egui::DragValue::new(&mut edit.minute).range(0..=59).custom_formatter(|n, _| format!("{n:02.0}")));
                            ui.add_space(10.0);
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.spacing_mut().button_padding.x = 8.0;
                            for (n, on) in edit.days.iter_mut().enumerate() {
                                let name = RichText::new(recipes::day_name(n as u8 + 1)).color(if *on { c().on_honey } else { c().soft });
                                if ui.add(egui::Button::new(name).fill(if *on { c().honey } else { c().raised })).clicked() {
                                    *on = !*on;
                                }
                            }
                        });
                        ui.label(small(t("Kaçan saat, Kovan açılınca sorulur.", "A missed time is offered when Kovan opens.")));
                    }
                    Start::File => {
                        line(ui, t("Klasör", "Folder"), |ui| {
                            ui.add(field(&mut edit.folder, "C:\\…\\Downloads").desired_width(ui.available_width() - 125.0));
                            if ui.button(t("İndirilenler", "Downloads")).clicked() {
                                edit.folder =
                                    kovan::proc::home().map(|h| h.join("Downloads").to_string_lossy().into_owned()).unwrap_or_default();
                            }
                        });
                        line(ui, t("Hangi dosyalar", "Which files"), |ui| {
                            ui.add(
                                field(&mut edit.pattern, t("*.pdf ya da fatura; boşsa hepsi", "*.pdf or invoice; empty for all"))
                                    .desired_width(f32::INFINITY),
                            );
                        });
                        ui.add(
                            egui::Label::new(small(t(
                                "İnmesi bitince başlar. Birlikte gelen dosyalar tek işte toplanır.",
                                "Starts once the download is finished. Files that arrive together are one job.",
                            )))
                            .wrap(),
                        );
                    }
                    Start::Page => {
                        line(ui, t("Adres", "Address"), |ui| drop(ui.add(field(&mut edit.url, "https://…").desired_width(f32::INFINITY))));
                        line(ui, t("Hangi sözün yanı", "Beside which word"), |ui| {
                            ui.add(
                                field(&mut edit.words, t("Fiyat; boşsa bütün sayfa", "Price; empty for the whole page"))
                                    .desired_width(f32::INFINITY),
                            );
                        });
                        line(ui, t("Ne sıklıkta", "How often"), |ui| {
                            choice(
                                ui,
                                &mut edit.minutes,
                                &[
                                    (OFTEN, t("15 dk", "15 min")),
                                    (60, t("Saatte bir", "Hourly")),
                                    (360, t("6 saatte bir", "Every 6 h")),
                                    (1440, t("Günde bir", "Daily")),
                                ],
                            );
                        });
                        ui.add(
                            egui::Label::new(small(t(
                                "Yalnız herkese açık sayfalar: giriş gerektiren sayfa görülmez. Model ancak bir şey değişince çalışır.",
                                "Public pages only: a page that needs a sign-in is not seen. The model runs only when something changes.",
                            )))
                            .wrap(),
                        );
                    }
                    Start::Program => {
                        line(ui, "Program", |ui| {
                            ui.add(
                                field(
                                    &mut edit.program,
                                    t("zoom, excel ya da pencerenin başlığından bir söz", "zoom, excel or a word of the window's title"),
                                )
                                .desired_width(f32::INFINITY),
                            );
                        });
                    }
                }
                if edit.start != Start::ByHand {
                    ui.add(
                        egui::Label::new(small(t(
                            "Kovan açık (saatin yanında) olmalı. Sen çalışırken arkada yapılır, onaylar yine sorulur.",
                            "Kovan must be open (next to the clock). It is done behind you while you work, and approvals are still asked.",
                        )))
                        .wrap(),
                    );
                }
                if !edit.recipe.trusted.is_empty() {
                    let count = edit.recipe.trusted.len();
                    switch(
                        ui,
                        &mut edit.recipe.trust,
                        t("Onayladığım adımları bir daha sorma", "Do not ask again for the steps I approved"),
                        &kovan::tr!(
                            "Yalnız harfi harfine aynı olan {count} adım için. Yıkıcı komutlar yine sorulur.",
                            "Only for the {count} steps that are the same letter by letter. Destructive commands are still asked."
                        ),
                    );
                }
                if !edit.recipe.steps.is_empty() {
                    ui.add_space(4.0);
                    let title = if edit.recipe.taught {
                        kovan::tr!("Gösterdiğin {} adım", "{} steps you showed", edit.recipe.steps.len())
                    } else {
                        kovan::tr!("Geçen sefer olan {} adım", "{} steps that worked last time", edit.recipe.steps.len())
                    };
                    let fresh = edit.recipe.taught && edit.old.is_none();
                    egui::CollapsingHeader::new(small(title)).id_salt("steps").default_open(fresh).show(ui, |ui| {
                        let mut out = None;
                        for (n, step) in edit.recipe.steps.iter().enumerate() {
                            ui.horizontal_top(|ui| {
                                if icon_button(ui, Icon::Cross, 22.0, t("Bu adımı çıkar", "Take this step out")).clicked() {
                                    out = Some(n);
                                }
                                ui.add(egui::Label::new(small(clip(step, 300))).wrap());
                            });
                        }
                        if let Some(n) = out {
                            edit.recipe.steps.remove(n);
                        }
                        if ui
                            .button(t("Adımları unut", "Forget the steps"))
                            .on_hover_text(t(
                                "Bir sonraki çalışmada model yolu yeniden bulur.",
                                "The model finds the way again on the next run.",
                            ))
                            .clicked()
                        {
                            edit.recipe.steps.clear();
                            edit.recipe.trusted.clear();
                            (edit.recipe.trust, edit.recipe.taught) = (false, false);
                        }
                    });
                }
            });
        });
        close |= escaped;
        if delete {
            let old = edit.old.clone();
            self.recipes.retain(|r| Some(&r.name) != old.as_ref());
            self.keep_recipes();
            self.editing = None;
        } else if save {
            self.save_recipe();
        } else if close {
            self.editing = None;
        }
    }

    fn save_recipe(&mut self) {
        let Some(edit) = &mut self.editing else { return };
        let name = edit.recipe.name.trim().to_string();
        let same = kovan::voice::plain(&name);
        if same.is_empty() || edit.recipe.task.trim().is_empty() {
            edit.problem = Some(t("Adını ve ne yapılacağını yaz.", "Write its name and what to do.").into());
            return;
        }
        let on = match edit.start {
            Start::File => Some(Trigger::File { folder: edit.folder.trim().trim_matches('"').into(), pattern: edit.pattern.trim().into() }),
            Start::Page => Some(Trigger::Page { url: edit.url.trim().into(), words: edit.words.trim().into(), minutes: edit.minutes }),
            Start::Program => Some(Trigger::Program { name: edit.program.trim().into() }),
            _ => None,
        };
        if let Some(Err(why)) = on.as_ref().map(Trigger::check) {
            edit.problem = Some(why);
            return;
        }
        let timed = edit.start == Start::Time;
        if timed && !edit.days.contains(&true) {
            edit.problem = Some(t("En az bir gün seç.", "Choose at least one day.").into());
            return;
        }
        if self.recipes.iter().any(|r| kovan::voice::plain(&r.name) == same && Some(&r.name) != edit.old.as_ref()) {
            edit.problem = Some(t("Bu adda bir tarif var.", "There is a recipe of that name.").into());
            return;
        }
        let mut recipe = edit.recipe.clone();
        recipe.name = name;
        recipe.task = recipe.task.trim().into();
        recipe.on = on;
        let days = edit.days.iter().enumerate().filter(|(_, on)| **on).map(|(n, _)| n as u8 + 1).collect();
        let fresh = timed.then(|| When::new(&format!("{:02}:{:02}", edit.hour, edit.minute), days).ok()).flatten();
        // If its time did not change, the moment it was set must not change either.
        recipe.when = match (&recipe.when, fresh) {
            (Some(old), Some(new)) if (old.hour, old.minute, &old.days) == (new.hour, new.minute, &new.days) => Some(old.clone()),
            (_, new) => new,
        };
        match self.recipes.iter_mut().find(|r| Some(&r.name) == edit.old.as_ref()) {
            Some(old) => *old = recipe,
            None => self.recipes.push(recipe),
        }
        let timed = edit.start != Start::ByHand;
        self.editing = None;
        self.keep_recipes();
        if timed && !self.settings.stay {
            self.tell(
                t(
                    "Tarif yalnız Kovan açıkken çalışır. Ayarlar'da “Kapatınca saatin yanında kalsın”ı açabilirsin.",
                    "The recipe runs only while Kovan is open. You can turn on “Stay next to the clock when closed” in Settings.",
                ),
                false,
            );
        }
    }
}

/// Ready-made commands for adding it to other agents.
fn guest_lines() -> Vec<(&'static str, String)> {
    let program = std::env::current_exe().map(|e| e.with_file_name("kovan-cli.exe").to_string_lossy().into_owned()).unwrap_or_default();
    let json = serde_json::json!({"mcpServers": {"kovan": {"command": program, "args": ["mcp"]}}});
    vec![
        ("Claude Code", format!("claude mcp add --scope user kovan -- \"{program}\" mcp")),
        ("Codex", format!("codex mcp add kovan -- \"{program}\" mcp")),
        ("Copilot", format!("copilot mcp add kovan -- \"{program}\" mcp")),
        (t("KOLONİ ve ötekiler", "KOLONİ and others"), serde_json::to_string_pretty(&json).unwrap_or_default()),
    ]
}
