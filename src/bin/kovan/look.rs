//! The look: colours, fonts, icons and how answers are formatted.

use eframe::egui::{
    self, text::LayoutJob, Color32, CornerRadius, FontFamily, FontId, Margin, Pos2, Rect, Response, RichText, Sense, Shape, Stroke,
    TextFormat, Ui, Vec2,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct Palette {
    pub ground: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub edge: Color32,
    pub field: Color32,
    pub ink: Color32,
    pub soft: Color32,
    pub honey: Color32,
    /// Text on honey, and honey-coloured text.
    pub on_honey: Color32,
    pub honey_ink: Color32,
    pub honey_wash: Color32,
    pub red: Color32,
    pub green: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const DARK: Palette = Palette {
    ground: rgb(0x16181c),
    panel: rgb(0x1c1f24),
    raised: rgb(0x272b32),
    hover: rgb(0x31363f),
    edge: rgb(0x343942),
    field: rgb(0x1f2228),
    ink: rgb(0xe9e8e4),
    soft: rgb(0x9da2ac),
    honey: rgb(0xf0b23e),
    on_honey: rgb(0x231a06),
    honey_ink: rgb(0xf0b23e),
    honey_wash: rgb(0x2e2818),
    red: rgb(0xec7063),
    green: rgb(0x7cc48b),
};

const LIGHT: Palette = Palette {
    ground: rgb(0xffffff),
    panel: rgb(0xf4f5f7),
    raised: rgb(0xeceef1),
    hover: rgb(0xe1e4e9),
    edge: rgb(0xd9dce2),
    field: rgb(0xffffff),
    ink: rgb(0x1d2026),
    soft: rgb(0x626873),
    honey: rgb(0xf0b23e),
    on_honey: rgb(0x231a06),
    honey_ink: rgb(0x8a5a00),
    honey_wash: rgb(0xfdf4df),
    red: rgb(0xbf3528),
    green: rgb(0x2b7d44),
};

static BRIGHT: AtomicBool = AtomicBool::new(false);

pub fn c() -> &'static Palette {
    if BRIGHT.load(Ordering::Relaxed) {
        &LIGHT
    } else {
        &DARK
    }
}

pub fn fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.families.insert(FontFamily::Name("bold".into()), fonts.families[&FontFamily::Proportional].clone());
    for (name, file, family) in [
        ("text", "C:\\Windows\\Fonts\\segoeui.ttf", FontFamily::Proportional),
        ("bold", "C:\\Windows\\Fonts\\seguisb.ttf", FontFamily::Name("bold".into())),
        ("code", "C:\\Windows\\Fonts\\consola.ttf", FontFamily::Monospace),
    ] {
        // (Outside Windows, for tests: a similar font.)
        let other = match name {
            "text" => "/usr/share/fonts/opentype/inter/Inter-Regular.otf",
            "bold" => "/usr/share/fonts/opentype/inter/Inter-SemiBold.otf",
            _ => "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        };
        if let Ok(bytes) = std::fs::read(if cfg!(windows) { file } else { other }) {
            fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
            fonts.families.get_mut(&family).unwrap().insert(0, name.into());
        }
    }
    ctx.set_fonts(fonts);
}

pub fn dress(ctx: &egui::Context, light: bool) {
    BRIGHT.store(light, Ordering::Relaxed);
    let theme = if light { egui::Theme::Light } else { egui::Theme::Dark };
    ctx.set_theme(theme);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if light { egui::SystemTheme::Light } else { egui::SystemTheme::Dark }));
    let p = c();
    ctx.style_mut_of(theme, |style| {
        use egui::TextStyle::*;
        style.text_styles = [
            (Heading, FontId::new(20.0, FontFamily::Name("bold".into()))),
            (Body, FontId::proportional(14.5)),
            (Button, FontId::proportional(14.0)),
            (Small, FontId::proportional(12.5)),
            (Monospace, FontId::monospace(13.0)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.menu_margin = Margin::same(6);
        style.spacing.scroll =
            egui::style::ScrollStyle { bar_width: 7.0, floating_allocated_width: 0.0, ..egui::style::ScrollStyle::floating() };
        let v = &mut style.visuals;
        v.dark_mode = !light;
        v.panel_fill = p.ground;
        v.window_fill = p.panel;
        v.window_stroke = Stroke::new(1.0_f32, p.edge);
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(10);
        v.extreme_bg_color = p.field;
        v.faint_bg_color = p.raised;
        v.override_text_color = Some(p.ink);
        v.selection.bg_fill = p.honey.gamma_multiply(if light { 0.45 } else { 0.35 });
        v.selection.stroke = Stroke::new(1.0_f32, p.ink);
        v.hyperlink_color = p.honey_ink;
        for w in
            [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive]
        {
            w.corner_radius = CornerRadius::same(8);
            w.expansion = 0.0;
        }
        v.widgets.inactive.weak_bg_fill = p.raised;
        v.widgets.inactive.bg_fill = p.raised;
        v.widgets.inactive.bg_stroke = Stroke::NONE;
        for w in [&mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.weak_bg_fill = p.hover;
            w.bg_fill = p.hover;
            w.bg_stroke = Stroke::new(1.0_f32, p.edge);
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.edge);
    });
}

pub fn bold(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, FontFamily::Name("bold".into())))
}
pub fn soft(text: impl Into<String>) -> RichText {
    RichText::new(text).color(c().soft)
}
pub fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).small().color(c().soft)
}

pub fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(bold(text, 14.0).color(c().on_honey)).fill(c().honey)
}

/// Kovan's mark: a hollow hexagon.
pub fn hexagon(painter: &egui::Painter, at: Pos2, size: f32, color: Color32) {
    let points: Vec<Pos2> = (0..6).map(|n| at + size * Vec2::angled((n as f32 + 0.5) * std::f32::consts::FRAC_PI_3)).collect();
    painter.add(Shape::closed_line(points, Stroke::new(size * 0.36, color)));
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Plus,
    Send,
    Mic,
    Stop,
    Gear,
    Clock,
    Play,
    Globe,
    Eye,
    Bell,
    Pointer,
    Prompt,
    File,
    Trash,
    Side,
    Pencil,
    Copy,
    Check,
    Cross,
    Expand,
    Window,
    Save,
    Down,
    Right,
}

/// Icons are drawn with lines in a 16-unit square so that they do not depend on a font.
pub fn draw(painter: &egui::Painter, icon: Icon, at: Pos2, size: f32, color: Color32) {
    let u = size / 16.0;
    let p = |x: f32, y: f32| at + Vec2::new((x - 8.0) * u, (y - 8.0) * u);
    let pen = Stroke::new((1.45 * u).max(1.1), color);
    let line = |points: &[(f32, f32)]| {
        painter.add(Shape::line(points.iter().map(|(x, y)| p(*x, *y)).collect(), pen));
    };
    let shut = |points: &[(f32, f32)]| {
        painter.add(Shape::closed_line(points.iter().map(|(x, y)| p(*x, *y)).collect(), pen));
    };
    let arc = |x: f32, y: f32, r: f32, from: f32, to: f32| {
        let points = (0..=14).map(|n| p(x, y) + r * u * Vec2::angled((from + (to - from) * n as f32 / 14.0).to_radians())).collect();
        painter.add(Shape::line(points, pen));
    };
    let ring = |x: f32, y: f32, r: f32| {
        painter.circle_stroke(p(x, y), r * u, pen);
    };
    let frame = |x: f32, y: f32, x2: f32, y2: f32, r: f32| {
        painter.rect_stroke(Rect::from_min_max(p(x, y), p(x2, y2)), r * u, pen, egui::StrokeKind::Middle);
    };
    match icon {
        Icon::Plus => {
            line(&[(8.0, 3.0), (8.0, 13.0)]);
            line(&[(3.0, 8.0), (13.0, 8.0)]);
        }
        Icon::Send => {
            line(&[(8.0, 13.2), (8.0, 3.4)]);
            line(&[(3.8, 7.4), (8.0, 3.2), (12.2, 7.4)]);
        }
        Icon::Mic => {
            frame(5.8, 1.8, 10.2, 9.4, 2.2);
            arc(8.0, 7.4, 4.8, 0.0, 180.0);
            line(&[(8.0, 12.3), (8.0, 14.4)]);
        }
        Icon::Stop => {
            painter.rect_filled(Rect::from_center_size(at, Vec2::splat(8.4 * u)), 1.8 * u, color);
        }
        Icon::Gear => {
            ring(8.0, 8.0, 2.1);
            ring(8.0, 8.0, 4.6);
            for n in 0..8 {
                let way = Vec2::angled(n as f32 * std::f32::consts::FRAC_PI_4 + 0.39);
                painter.line_segment([at + way * 4.8 * u, at + way * 6.7 * u], Stroke::new(2.1 * u, color));
            }
        }
        Icon::Clock => {
            ring(8.0, 8.0, 5.9);
            line(&[(8.0, 4.6), (8.0, 8.2), (10.6, 9.6)]);
        }
        Icon::Play => {
            painter.add(Shape::convex_polygon(vec![p(5.2, 3.2), p(12.8, 8.0), p(5.2, 12.8)], color, Stroke::NONE));
        }
        Icon::Globe => {
            ring(8.0, 8.0, 5.9);
            painter.add(egui::epaint::EllipseShape::stroke(at, Vec2::new(2.7, 5.9) * u, pen));
            line(&[(2.2, 8.0), (13.8, 8.0)]);
        }
        Icon::Eye => {
            arc(8.0, 13.2, 8.2, 222.0, 318.0);
            arc(8.0, 2.8, 8.2, 42.0, 138.0);
            ring(8.0, 8.0, 1.8);
        }
        Icon::Bell => {
            line(&[
                (2.8, 11.4),
                (4.4, 9.6),
                (4.4, 6.6),
                (5.4, 4.2),
                (8.0, 3.0),
                (10.6, 4.2),
                (11.6, 6.6),
                (11.6, 9.6),
                (13.2, 11.4),
                (2.8, 11.4),
            ]);
            line(&[(6.8, 13.6), (9.2, 13.6)]);
        }
        Icon::Pointer => shut(&[(3.6, 2.4), (12.8, 7.2), (8.7, 8.5), (6.9, 12.9)]),
        Icon::Prompt => {
            line(&[(3.0, 4.4), (6.8, 8.0), (3.0, 11.6)]);
            line(&[(8.2, 12.0), (13.2, 12.0)]);
        }
        Icon::File => {
            shut(&[(4.0, 2.0), (9.4, 2.0), (12.4, 5.0), (12.4, 14.0), (4.0, 14.0)]);
            line(&[(9.2, 2.2), (9.2, 5.2), (12.2, 5.2)]);
        }
        Icon::Trash => {
            line(&[(2.8, 4.2), (13.2, 4.2)]);
            line(&[(6.2, 4.0), (6.2, 2.4), (9.8, 2.4), (9.8, 4.0)]);
            line(&[(4.2, 4.4), (4.9, 13.6), (11.1, 13.6), (11.8, 4.4)]);
        }
        Icon::Side => {
            frame(2.2, 3.0, 13.8, 13.0, 1.8);
            line(&[(6.4, 3.0), (6.4, 13.0)]);
        }
        Icon::Pencil => {
            shut(&[(3.0, 13.0), (3.6, 10.2), (10.8, 3.0), (13.0, 5.2), (5.8, 12.4)]);
        }
        Icon::Copy => {
            frame(5.4, 5.4, 13.4, 13.4, 1.6);
            line(&[(3.6, 10.6), (2.6, 10.6), (2.6, 2.6), (10.6, 2.6), (10.6, 3.6)]);
        }
        Icon::Check => line(&[(3.2, 8.6), (6.6, 11.8), (12.8, 4.6)]),
        Icon::Cross => {
            line(&[(4.0, 4.0), (12.0, 12.0)]);
            line(&[(12.0, 4.0), (4.0, 12.0)]);
        }
        Icon::Expand => {
            line(&[(9.4, 2.8), (13.2, 2.8), (13.2, 6.6)]);
            line(&[(6.6, 13.2), (2.8, 13.2), (2.8, 9.4)]);
            line(&[(13.0, 3.0), (9.4, 6.6)]);
            line(&[(3.0, 13.0), (6.6, 9.4)]);
        }
        Icon::Window => {
            frame(2.2, 3.0, 13.8, 13.0, 1.6);
            line(&[(2.4, 6.0), (13.6, 6.0)]);
        }
        Icon::Save => {
            shut(&[(4.2, 2.4), (11.8, 2.4), (11.8, 13.6), (8.0, 10.6), (4.2, 13.6)]);
        }
        Icon::Down => line(&[(4.4, 6.4), (8.0, 10.0), (11.6, 6.4)]),
        Icon::Right => line(&[(6.4, 4.4), (10.0, 8.0), (6.4, 11.6)]),
    }
}

/// A button with only an icon; what it does is in the tooltip and for screen readers.
pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32, hint: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), hint));
    if ui.is_rect_visible(rect) {
        let lit = response.hovered() || response.has_focus();
        if lit {
            ui.painter().rect_filled(rect, 7.0, c().hover);
        }
        let color = if !ui.is_enabled() {
            c().soft.gamma_multiply(0.5)
        } else if lit {
            c().ink
        } else {
            c().soft
        };
        draw(ui.painter(), icon, rect.center(), (size * 0.56).min(17.0), color);
    }
    response.on_hover_text(hint)
}

/// A row in the sidebar: icon and name. `more` is written at its right if there is room.
pub fn row(ui: &mut Ui, icon: Option<(Icon, Color32)>, text: &str, more: &str, chosen: bool, room: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, text));
    if ui.is_rect_visible(rect) {
        let over = ui.rect_contains_pointer(rect);
        if chosen || over || response.has_focus() {
            ui.painter().rect_filled(rect, 8.0, if chosen { c().raised } else { c().hover.gamma_multiply(0.7) });
        }
        let mut left = rect.left() + 10.0;
        if let Some((icon, color)) = icon {
            draw(ui.painter(), icon, Pos2::new(left + 7.0, rect.center().y), 14.0, color);
            left += 24.0;
        }
        let mut right = rect.right() - 10.0 - if over { room } else { 0.0 };
        if !more.is_empty() && !over {
            let more = ui.painter().text(
                Pos2::new(right, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                more,
                FontId::proportional(12.0),
                c().soft,
            );
            right = more.left() - 8.0;
        }
        let mut job = LayoutJob::simple_singleline(
            text.into(),
            FontId::proportional(14.0),
            if chosen { c().ink } else { c().ink.gamma_multiply(0.88) },
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - left).max(10.0));
        let galley = ui.fonts(|f| f.layout_job(job));
        ui.painter().galley(Pos2::new(left, rect.center().y - galley.size().y / 2.0), galley, c().ink);
    }
    response
}

/// An on/off switch, with its name beside it and an explanation below.
pub fn switch(ui: &mut Ui, on: &mut bool, text: &str, about: &str) -> bool {
    let mut changed = false;
    ui.horizontal_top(|ui| {
        let width = ui.available_width() - 52.0;
        let label = ui.allocate_ui_with_layout(Vec2::new(width, 0.0), egui::Layout::top_down(egui::Align::LEFT), |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 2.0;
            let label = ui.add(egui::Label::new(text).wrap().sense(Sense::click()));
            if !about.is_empty() {
                ui.add(egui::Label::new(small(about)).wrap());
            }
            label
        });
        let (rect, response) = ui.allocate_exact_size(Vec2::new(38.0, 22.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, text));
        if response.clicked() || label.inner.clicked() {
            *on = !*on;
            changed = true;
        }
        let far = ui.ctx().animate_bool(response.id, *on);
        let p = c();
        ui.painter().rect_filled(rect, 11.0, if *on { p.honey } else { p.hover });
        if response.has_focus() {
            ui.painter().rect_stroke(rect.expand(2.0), 13.0, Stroke::new(1.0_f32, p.honey_ink), egui::StrokeKind::Outside);
        }
        let knob = Pos2::new(egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, far), rect.center().y);
        ui.painter().circle_filled(knob, 8.0, if *on { p.on_honey } else { p.soft });
    });
    changed
}

/// Options side by side, one of them chosen.
pub fn choice<T: PartialEq + Clone>(ui: &mut Ui, value: &mut T, all: &[(T, &str)]) -> bool {
    let mut changed = false;
    egui::Frame::new().fill(c().raised).corner_radius(9).inner_margin(Margin::same(3)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (one, name) in all {
                let chosen = value == one;
                let text = RichText::new(*name).color(if chosen { c().ink } else { c().soft });
                let button = egui::Button::new(text)
                    .fill(if chosen {
                        if BRIGHT.load(Ordering::Relaxed) {
                            c().ground
                        } else {
                            c().hover
                        }
                    } else {
                        Color32::TRANSPARENT
                    })
                    .stroke(Stroke::NONE)
                    .corner_radius(7);
                if ui.add(button).clicked() && !chosen {
                    *value = one.clone();
                    changed = true;
                }
            }
        });
    });
    changed
}

// --- formatting of answers -----------------------------------------------------------------------

/// Inline format: **bold**, *italic*, `code`, [name](address).
fn inline(text: &str, size: f32, strong: bool) -> LayoutJob {
    let mut job = LayoutJob::default();
    let p = c();
    let plain = |bold: bool, slanted: bool| TextFormat {
        font_id: if bold { FontId::new(size, FontFamily::Name("bold".into())) } else { FontId::proportional(size) },
        color: p.ink,
        italics: slanted,
        line_height: Some(size * 1.52),
        valign: egui::Align::Center,
        ..Default::default()
    };
    let mut rest = text;
    let mut now = String::new();
    let push = |job: &mut LayoutJob, now: &mut String| {
        if !now.is_empty() {
            job.append(now, 0.0, plain(strong, false));
            now.clear();
        }
    };
    while let Some(ch) = rest.chars().next() {
        if let Some((inner, after)) =
            rest.strip_prefix("**").and_then(|r| r.split_once("**")).filter(|(i, _)| !i.is_empty() && !i.starts_with(' '))
        {
            push(&mut job, &mut now);
            job.append(&inner.replace('`', ""), 0.0, plain(true, false));
            rest = after;
        } else if let Some((inner, after)) = rest.strip_prefix('`').and_then(|r| r.split_once('`')).filter(|(i, _)| !i.is_empty()) {
            push(&mut job, &mut now);
            job.append(
                inner,
                0.0,
                TextFormat {
                    font_id: FontId::monospace(size - 1.0),
                    color: p.ink,
                    background: p.raised,
                    line_height: Some(size * 1.52),
                    valign: egui::Align::Center,
                    ..Default::default()
                },
            );
            rest = after;
        } else if let Some((name, address, after)) = rest
            .strip_prefix('[')
            .and_then(|r| r.split_once("]("))
            .and_then(|(n, r)| r.split_once(')').map(|(a, r)| (n, a, r)))
            .filter(|(n, a, _)| !n.contains('\n') && a.contains("://"))
        {
            push(&mut job, &mut now);
            job.append(name, 0.0, TextFormat { color: p.honey_ink, ..plain(strong, false) });
            job.append(
                &format!(" ({address})"),
                0.0,
                TextFormat { color: p.soft, font_id: FontId::proportional(size - 2.0), ..plain(false, false) },
            );
            rest = after;
        } else if let Some((inner, after)) = rest.strip_prefix('*').and_then(|r| r.split_once('*')).filter(|(i, a)| {
            !i.is_empty()
                && !i.starts_with([' ', '*'])
                && !i.ends_with(' ')
                && !a.starts_with(char::is_alphanumeric)
                && !now.ends_with(char::is_alphanumeric)
        }) {
            push(&mut job, &mut now);
            job.append(inner, 0.0, plain(strong, true));
            rest = after;
        } else {
            now.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    push(&mut job, &mut now);
    job
}

fn cells(line: &str) -> Vec<&str> {
    line.trim().trim_matches('|').split('|').map(str::trim).collect()
}

pub fn markdown(ui: &mut Ui, text: &str) {
    let lines: Vec<&str> = text.lines().collect();
    let mut at = 0;
    let put = |ui: &mut Ui, job: LayoutJob| {
        ui.add(egui::Label::new(job).wrap().selectable(true));
    };
    while at < lines.len() {
        let line = lines[at];
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            let end = lines[at + 1..].iter().position(|l| l.trim().starts_with("```")).map_or(lines.len(), |n| at + 1 + n);
            let code = lines[at + 1..end.max(at + 1).min(lines.len())].join("\n");
            egui::Frame::new().fill(c().panel).stroke(Stroke::new(1.0_f32, c().edge)).corner_radius(8).inner_margin(Margin::same(10)).show(
                ui,
                |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::horizontal().id_salt(at).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(&code).monospace()).extend());
                    });
                },
            );
            at = end + 1;
            continue;
        }
        if trimmed.starts_with('|') && lines.get(at + 1).is_some_and(|l| l.contains("--") && l.chars().all(|ch| "|-: ".contains(ch))) {
            let end = lines[at..].iter().position(|l| !l.trim().starts_with('|')).map_or(lines.len(), |n| at + n);
            table(ui, at, &lines[at..end]);
            at = end;
            continue;
        }
        at += 1;
        if trimmed.is_empty() {
            ui.add_space(2.0);
            continue;
        }
        if trimmed.len() >= 3 && trimmed.chars().all(|ch| "-*_".contains(ch)) {
            ui.separator();
            continue;
        }
        let level = trimmed.chars().take_while(|ch| *ch == '#').count();
        if (1..=6).contains(&level) && trimmed[level..].starts_with(' ') {
            ui.add_space(4.0);
            put(ui, inline(trimmed[level..].trim(), [20.0, 18.0, 16.0][level.min(3) - 1], true));
            continue;
        }
        let deep = (line.len() - line.trim_start().len()) / 2;
        let number = trimmed.split_once(". ").filter(|(n, _)| n.len() <= 3 && !n.is_empty() && n.chars().all(|ch| ch.is_ascii_digit()));
        let bullet = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")).or_else(|| trimmed.strip_prefix("• "));
        if let Some((mark, rest)) = number.map(|(n, r)| (format!("{n}."), r)).or(bullet.map(|r| ("•".to_string(), r))) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add_space(4.0 + deep as f32 * 16.0);
                let mut head = inline(&mark, 14.5, false);
                head.sections.iter_mut().for_each(|s| s.format.color = c().honey_ink);
                ui.add_sized([if mark.len() > 3 { 24.0 } else { 16.0 }, 22.0], egui::Label::new(head));
                ui.vertical(|ui| put(ui, inline(rest, 14.5, false)));
            });
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("> ") {
            let mut job = inline(rest, 14.5, false);
            job.sections.iter_mut().for_each(|s| s.format.color = c().soft);
            ui.horizontal_top(|ui| {
                ui.add_space(12.0);
                ui.vertical(|ui| put(ui, job));
            });
            continue;
        }
        put(ui, inline(trimmed, 14.5, false));
    }
}

fn table(ui: &mut Ui, id: usize, lines: &[&str]) {
    egui::Frame::new().stroke(Stroke::new(1.0_f32, c().edge)).corner_radius(8).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        egui::ScrollArea::horizontal().id_salt(("table", id)).show(ui, |ui| {
            let columns = cells(lines[0]).len().max(1);
            let most = (ui.available_width() / columns as f32 * 1.6).clamp(120.0, 460.0);
            egui::Grid::new(("grid", id)).num_columns(columns).spacing([22.0, 7.0]).max_col_width(most).show(ui, |ui| {
                for (n, line) in lines.iter().enumerate().filter(|(n, _)| *n != 1) {
                    for cell in cells(line).into_iter().take(columns) {
                        ui.add(egui::Label::new(inline(cell, 13.5, n == 0)).wrap());
                    }
                    ui.end_row();
                }
            });
        });
    });
}
