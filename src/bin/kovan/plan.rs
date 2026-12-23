//! The card that shows what will be done to many files, each of which can be left out.

use crate::look::{bold, c, draw, primary, small, soft, Icon};
use crate::App;
use eframe::egui::{self, Align, Layout, Margin, RichText, Stroke, Ui, Vec2};
use kovan::files::{Kind, Op};
use kovan::lang::t;
use kovan::session::PlanAsk;
use std::path::Path;
use std::time::{Duration, Instant};

/// Files with the same fate: "12 files · Downloads → Documents\Invoices".
struct Group {
    title: String,
    about: String,
    rows: Vec<usize>,
    open: bool,
    deletes: bool,
}

pub struct Plan {
    pub ask: PlanAsk,
    pub since: Instant,
    ticks: Vec<bool>,
    groups: Vec<Group>,
    /// Kovan was small in the corner and grew for this card.
    pub grown: bool,
}

fn last(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// The last two parts of a folder are enough to know it; the whole is shown under the mouse.
fn short(folder: Option<&Path>) -> String {
    let Some(folder) = folder else { return String::new() };
    let parts: Vec<String> = folder.components().map(|p| p.as_os_str().to_string_lossy().into_owned()).filter(|p| p.len() > 1).collect();
    parts[parts.len().saturating_sub(2)..].join("\\")
}

fn sized(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

fn grouped(ops: &[Op]) -> Vec<Group> {
    let mut all: Vec<((Kind, String, String), Vec<usize>)> = vec![];
    for (n, op) in ops.iter().enumerate() {
        let folder = |p: &Path| p.parent().map(|p| p.display().to_string()).unwrap_or_default();
        let key = (op.kind, folder(&op.from), if op.kind == Kind::Rename { String::new() } else { folder(&op.to) });
        match all.iter_mut().find(|(k, _)| *k == key) {
            Some((_, rows)) => rows.push(n),
            None => all.push((key, vec![n])),
        }
    }
    all.sort_by_key(|((kind, ..), _)| *kind != Kind::Delete); // (what matters most comes first)
    let few = ops.len() <= 40;
    all.into_iter()
        .map(|((kind, from, to), rows)| {
            let (first, count) = (&ops[rows[0]], rows.len());
            let (here, there) = (short(first.from.parent()), short(first.to.parent()));
            let title = match kind {
                Kind::Move => kovan::tr!("{count} dosya taşınacak: {here} → {there}", "Move {count}: {here} → {there}"),
                Kind::Copy => kovan::tr!("{count} dosya kopyalanacak: {here} → {there}", "Copy {count}: {here} → {there}"),
                Kind::Rename => kovan::tr!("{count} dosyanın adı değişecek: {here}", "Rename {count}: {here}"),
                Kind::Delete => kovan::tr!("{count} dosya Geri Dönüşüm Kutusu'na: {here}", "{count} to the Recycle Bin: {here}"),
            };
            Group {
                title,
                about: if to.is_empty() { from } else { format!("{from}\n→ {to}") },
                rows,
                open: few,
                deletes: kind == Kind::Delete,
            }
        })
        .collect()
}

impl Plan {
    pub fn new(ask: PlanAsk, grown: bool) -> Plan {
        Plan { ticks: vec![true; ask.ops.len()], groups: grouped(&ask.ops), ask, since: Instant::now(), grown }
    }

    pub fn summary(&self) -> String {
        let count = |kind: Kind| self.ask.ops.iter().filter(|o| o.kind == kind).count();
        let mut all = vec![];
        for (kind, one) in [
            (Kind::Move, t("taşınacak", "to move")),
            (Kind::Copy, t("kopyalanacak", "to copy")),
            (Kind::Rename, t("adı değişecek", "to rename")),
            (Kind::Delete, t("silinecek", "to delete")),
        ] {
            if count(kind) > 0 {
                all.push(format!("{} {one}", count(kind)));
            }
        }
        format!("{}.", all.join(", "))
    }
}

impl App {
    /// `false`: nothing is done.
    pub fn answer_plan(&mut self, yes: bool) {
        let Some(plan) = self.plan.take() else { return };
        self.last_word = Instant::now();
        let _ = plan.ask.reply.send(yes.then_some(plan.ticks));
        if plan.grown && !self.docked {
            self.docked = true;
            kovan::desktop::dock(true);
        }
    }

    pub fn plan_card(&mut self, ui: &mut Ui) {
        let Some(plan) = &mut self.plan else { return };
        let mut said = None;
        let room = (ui.ctx().screen_rect().height() - 330.0).clamp(140.0, 460.0);
        egui::Frame::new()
            .fill(c().honey_wash)
            .stroke(Stroke::new(1.0_f32, c().honey))
            .corner_radius(14)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let title = if plan.ask.title.is_empty() { t("Bunları yapayım mı?", "Shall I do this?") } else { &plan.ask.title };
                ui.add(egui::Label::new(bold(title, 16.0)).wrap());
                if let Some(who) = &plan.ask.who {
                    ui.label(RichText::new(kovan::tr!("İsteyen: {who}", "Asked by: {who}")).color(c().red));
                }
                let again = plan.ask.ops.iter().filter(|o| o.renumbered).count();
                ui.add(egui::Label::new(plan.summary()).wrap());
                if again > 0 {
                    let text = kovan::tr!(
                        "Zaten var olan ad: {again}. Üstüne yazılmaz, sonuna sayı eklenir.",
                        "Names already taken: {again}. Nothing is overwritten; they get a number."
                    );
                    ui.add(egui::Label::new(small(text).color(c().honey_ink)).wrap());
                }
                ui.add_space(4.0);
                ui.scope(|ui| rows(ui, plan, room));
                ui.add_space(4.0);
                let count = plan.ticks.iter().filter(|on| **on).count();
                let ready = plan.since.elapsed() > Duration::from_millis(700);
                if !ready {
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                }
                ui.horizontal_wrapped(|ui| {
                    let text = kovan::tr!("{count} dosyada yap", "Do {count}");
                    if ui.add_enabled(ready && count > 0, primary(&text)).clicked() {
                        said = Some(true);
                    }
                    if ui.add_enabled(ready, egui::Button::new(t("Hiçbirini yapma", "Do none"))).clicked() {
                        said = Some(false);
                    }
                    ui.label(small(t("Sonradan geri alabilirsin.", "You can undo it afterwards.")));
                });
            });
        ui.add_space(4.0);
        if let Some(yes) = said {
            self.answer_plan(yes);
        }
    }
}

/// Only the lines that are seen are drawn: there may be thousands.
fn rows(ui: &mut Ui, plan: &mut Plan, room: f32) {
    let mut lines: Vec<(usize, Option<usize>)> = vec![];
    for (g, group) in plan.groups.iter().enumerate() {
        lines.push((g, None));
        if group.open {
            lines.extend(group.rows.iter().map(|n| (g, Some(*n))));
        }
    }
    ui.spacing_mut().item_spacing.y = 2.0;
    egui::ScrollArea::vertical().id_salt("plan").max_height(room).auto_shrink([false, true]).show_rows(
        ui,
        24.0,
        lines.len(),
        |ui, seen| {
            for (g, row) in lines[seen].iter().copied() {
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width() - 8.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_height(24.0);
                    match row {
                        None => {
                            let group = &mut plan.groups[g];
                            let on = group.rows.iter().filter(|n| plan.ticks[**n]).count();
                            let mut all = on == group.rows.len();
                            if ui.add(egui::Checkbox::without_text(&mut all).indeterminate(on > 0 && on < group.rows.len())).changed() {
                                group.rows.iter().for_each(|n| plan.ticks[*n] = all);
                            }
                            let color = if group.deletes { c().red } else { c().ink };
                            let (spot, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                            draw(ui.painter(), if group.open { Icon::Down } else { Icon::Right }, spot.center(), 13.0, c().soft);
                            let label = egui::Label::new(RichText::new(&group.title).color(color)).truncate();
                            if ui.add(label.sense(egui::Sense::click())).on_hover_text(&group.about).clicked() {
                                group.open = !group.open;
                            }
                        }
                        Some(n) => {
                            let op = &plan.ask.ops[n];
                            ui.add_space(22.0);
                            ui.checkbox(&mut plan.ticks[n], "");
                            let (old, new) = (last(&op.from), last(&op.to));
                            let text = if op.kind == Kind::Delete || old == new { old } else { format!("{old}  →  {new}") };
                            let size = if op.folder { t("klasör", "folder").to_string() } else { sized(op.size) };
                            let mut text = if plan.ticks[n] { RichText::new(text) } else { soft(text).strikethrough() };
                            if op.renumbered {
                                text = text.color(c().honey_ink);
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(small(size));
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    let about = if op.to.as_os_str().is_empty() {
                                        op.from.display().to_string()
                                    } else {
                                        format!("{}\n→ {}", op.from.display(), op.to.display())
                                    };
                                    ui.add(egui::Label::new(text).truncate()).on_hover_text(about);
                                });
                            });
                        }
                    }
                });
            }
        },
    );
}
