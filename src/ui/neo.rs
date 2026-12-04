//! The settings window, redrawn from the reference pictures: a dark sidebar of
//! seven pages, a slim title bar with its own window buttons, flat cards with
//! rows, cyan toggles, and the service list with its add/edit dialogs.
//!
//! Sizes and colours are measured from `reference/picture-1.png` …
//! `picture-5.png`: window 800x600, sidebar 228 wide, title bar 48 high, cards
//! #303030 on a #282828 window, toggles 44x24 in #47c7e2.

use super::*;
use egui::{pos2, vec2, Rect, Sense, StrokeKind};

const SIDEBAR_W: f32 = 228.0;
const HEADER_H: f32 = 44.0;
const TAB_ROW_H: f32 = 52.0;
const BG: Color32 = Color32::from_rgb(0x28, 0x28, 0x28);
const HEADER_BG: Color32 = Color32::from_rgb(0x20, 0x20, 0x20);
const CARD: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
const CARD_SOFT: Color32 = Color32::from_rgb(0x2b, 0x2b, 0x2b);
const LINE: Color32 = Color32::from_rgb(0x3b, 0x3b, 0x3b);
const TEXT: Color32 = Color32::from_rgb(0xe8, 0xe8, 0xe8);
const DIM: Color32 = Color32::from_rgb(0x9a, 0x9a, 0x9a);
const FAINT: Color32 = Color32::from_rgb(0x7a, 0x7a, 0x7a);
const ACCENT: Color32 = Color32::from_rgb(0x47, 0xc7, 0xe2);
const DANGER: Color32 = Color32::from_rgb(0xe0, 0x5a, 0x72);
const CHIP: Color32 = Color32::from_rgb(0x2f, 0x2f, 0x2f);
const BTN: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3a);
const TAB_TRACK: Color32 = Color32::from_rgb(0x38, 0x38, 0x38);
const TAB_ON: Color32 = Color32::from_rgb(0x48, 0x48, 0x48);

#[derive(Clone, Copy, PartialEq, Eq)]
enum NavIcon {
    Grid,
    Translate,
    Recognize,
    Hotkey,
    Service,
    Plugin,
    About,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Modal {
    None,
    Add,
    Edit,
}

pub(super) struct NeoState {
    /// 0 translate, 1 recognize, 2 speech
    service_tab: usize,
    modal: Modal,
    add_plugins: bool,
    edit_key: Option<String>,
    edit_name: String,
    edit_url: String,
    /// The `needs` rows of the plugin being edited (empty for built-ins).
    edit_needs: Vec<crate::plugin::Need>,
    /// Values typed into those rows, keyed by the need's key.
    edit_values: std::collections::BTreeMap<String, String>,
    /// Folder name of the plugin being edited, used to save its settings.
    edit_plugin: Option<String>,
    /// Service keys switched off in this session but still shown in the list.
    disabled: BTreeSet<String>,
    /// Display names typed in the edit dialog.
    names: std::collections::BTreeMap<String, String>,
    /// Custom endpoints typed in the edit dialog.
    urls: std::collections::BTreeMap<String, String>,
}

impl Default for NeoState {
    fn default() -> Self {
        Self {
            service_tab: 0,
            modal: Modal::None,
            add_plugins: false,
            edit_key: None,
            edit_name: String::new(),
            edit_url: String::new(),
            edit_needs: Vec::new(),
            edit_values: Default::default(),
            edit_plugin: None,
            disabled: BTreeSet::new(),
            names: Default::default(),
            urls: Default::default(),
        }
    }
}

#[derive(Clone)]
struct ServiceItem {
    key: String,
    name: String,
    color: Color32,
    badge: String,
    enabled: bool,
    plugin: bool,
}

// ---------------------------------------------------------------------------
// Small widgets
// ---------------------------------------------------------------------------

fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(44.0, 24.0), Sense::click());
    let value = *on;
    let track = if value {
        ACCENT
    } else if resp.hovered() {
        Color32::from_rgb(0x45, 0x45, 0x45)
    } else {
        Color32::from_rgb(0x3a, 0x3a, 0x3a)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(12), track);
    let cx = if value {
        rect.right() - 12.0
    } else {
        rect.left() + 12.0
    };
    ui.painter()
        .circle_filled(pos2(cx, rect.center().y), 9.0, Color32::WHITE);
    if resp.clicked() {
        *on = !value;
        resp.mark_changed();
    }
    resp
}

fn row(ui: &mut Ui, label: &str, height: f32, control: impl FnOnce(&mut Ui)) {
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        vec2(width, height),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.add_space(14.0);
            ui.label(RichText::new(label).size(13.0).color(TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(12.0);
                control(ui);
            });
        },
    );
}

fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(Color32::from_rgb(0x2a, 0x2a, 0x2a))
        .stroke(Stroke::new(1.0, Color32::from_rgb(0x35, 0x35, 0x35)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin { left: 0, right: 0, top: 10, bottom: 10 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

fn soft_card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(14, 11))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

fn chip_style(ui: &mut Ui) {
    let mut style = ui.style().as_ref().clone();
    let w = &mut style.visuals.widgets;
    w.inactive.weak_bg_fill = CHIP;
    w.inactive.bg_stroke = Stroke::new(1.0, LINE);
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.hovered.weak_bg_fill = Color32::from_rgb(0x3a, 0x3a, 0x3a);
    w.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x4a, 0x4a, 0x4a));
    w.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    w.active.weak_bg_fill = TAB_ON;
    w.active.bg_stroke = Stroke::new(1.0, LINE);
    w.active.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.corner_radius = CornerRadius::same(8);
    w.hovered.corner_radius = CornerRadius::same(8);
    w.active.corner_radius = CornerRadius::same(8);
    style.spacing.button_padding = vec2(12.0, 8.0);
    style.visuals.selection.bg_fill = ACCENT.gamma_multiply(0.3);
    ui.set_style(style);
}

fn select(ui: &mut Ui, id: &str, width: f32, current: &str, options: &[(String, String)]) -> Option<String> {
    let mut picked: Option<String> = None;
    ui.scope(|ui| {
        chip_style(ui);
        egui::ComboBox::from_id_salt(id)
            .width(width)
            .selected_text(RichText::new(current.to_string()).size(12.0).color(TEXT))
            .show_ui(ui, |ui| {
                for (key, label) in options {
                    if ui.selectable_label(key == current, label).clicked() {
                        picked = Some(key.clone());
                    }
                }
            });
    });
    picked
}

fn plain_chip(ui: &mut Ui, text: &str) -> Response {
    ui.scope(|ui| {
        chip_style(ui);
        ui.add(egui::Button::new(RichText::new(text).size(12.0).color(TEXT)))
    })
    .inner
}

fn inline_input(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, width: f32, value: &mut String, hint: &str) -> Response {
    let mut style = ui.style().as_ref().clone();
    style.visuals.extreme_bg_color = BG;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x4d, 0x4d, 0x4d));
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT.gamma_multiply(0.7));
    style.visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
    style.visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
    style.visuals.widgets.active.corner_radius = CornerRadius::same(8);
    style.spacing.button_padding = vec2(8.0, 5.0);
    let mut resp = None;
    ui.scope(|ui| {
        ui.set_style(style);
        let r = ui.add_sized(
            [width, 30.0],
            egui::TextEdit::singleline(value)
                .id_salt(id)
                .hint_text(RichText::new(hint).size(12.0).color(FAINT))
                .font(FontId::proportional(12.0))
                .margin(Margin::symmetric(8, 5)),
        );
        resp = Some(r);
    });
    resp.unwrap()
}

/// A bordered box with a small caption inside, like the proxy fields in the
/// reference: caption on top, editable value underneath.
fn labeled_field(ui: &mut Ui, id: &str, width: f32, label: &str, value: &mut String, hint: &str, password: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 56.0), Sense::click());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), BG);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0, LINE),
        StrokeKind::Inside,
    );
    ui.painter().text(
        pos2(rect.left() + 12.0, rect.top() + 9.0),
        Align2::LEFT_TOP,
        label,
        FontId::proportional(10.0),
        DIM,
    );
    let edit_rect = Rect::from_min_max(
        pos2(rect.left() + 10.0, rect.top() + 22.0),
        pos2(rect.right() - 8.0, rect.bottom() - 3.0),
    );
    let mut style = ui.style().as_ref().clone();
    style.visuals.extreme_bg_color = BG;
    style.spacing.button_padding = vec2(0.0, 0.0);
    ui.scope_builder(egui::UiBuilder::new().max_rect(edit_rect), |ui| {
        ui.set_style(style);
        let mut te = egui::TextEdit::singleline(value)
            .id_salt(id)
            .frame(Frame::new())
            .hint_text(RichText::new(hint).size(12.0).color(FAINT))
            .font(FontId::proportional(12.5))
            .margin(Margin::ZERO);
        if password {
            te = te.password(true);
        }
        ui.add_sized(edit_rect.size(), te);
    });
    resp
}

fn button(ui: &mut Ui, width: f32, height: f32, label: &str, fill: Color32, fg: Color32, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let hover = if resp.hovered() {
        fill.gamma_multiply(1.18)
    } else {
        fill
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), hover);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(size),
        fg,
    );
    resp
}

fn paint_badge(painter: &egui::Painter, rect: Rect, color: Color32, badge: &str) {
    painter.rect_filled(rect, CornerRadius::same(8), color);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        badge,
        FontId::proportional(14.0),
        Color32::WHITE,
    );
}

fn paint_pencil(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let s = rect.width();
    let stroke = Stroke::new(1.4, color);
    let body = Rect::from_center_size(c + vec2(-s * 0.06, s * 0.04), vec2(s * 0.52, s * 0.52));
    painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Inside);
    // pen crossing from the lower-left corner to the upper-right
    painter.line_segment([c + vec2(-s * 0.34, s * 0.30), c + vec2(s * 0.14, -s * 0.18)], stroke);
    painter.line_segment([c + vec2(s * 0.14, -s * 0.18), c + vec2(s * 0.34, -s * 0.34)], stroke);
    painter.line_segment([c + vec2(s * 0.14, -s * 0.18), c + vec2(s * 0.25, -s * 0.07)], stroke);
}

fn paint_trash(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let s = rect.width();
    let stroke = Stroke::new(1.4, color);
    // lid
    painter.line_segment([c + vec2(-s * 0.30, -s * 0.20), c + vec2(s * 0.30, -s * 0.20)], stroke);
    painter.line_segment([c + vec2(-s * 0.12, -s * 0.32), c + vec2(s * 0.12, -s * 0.32)], stroke);
    painter.line_segment([c + vec2(-s * 0.07, -s * 0.32), c + vec2(-s * 0.07, -s * 0.20)], stroke);
    painter.line_segment([c + vec2(s * 0.07, -s * 0.32), c + vec2(s * 0.07, -s * 0.20)], stroke);
    // bin: slightly tapered body
    painter.add(egui::Shape::line(
        vec![
            c + vec2(-s * 0.22, -s * 0.20),
            c + vec2(-s * 0.18, s * 0.34),
            c + vec2(s * 0.18, s * 0.34),
            c + vec2(s * 0.22, -s * 0.20),
        ],
        stroke,
    ));
    painter.line_segment([c + vec2(-s * 0.07, -s * 0.08), c + vec2(-s * 0.05, s * 0.22)], Stroke::new(1.1, color));
    painter.line_segment([c + vec2(s * 0.07, -s * 0.08), c + vec2(s * 0.05, s * 0.22)], Stroke::new(1.1, color));
}

fn paint_close(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let d = 4.5;
    let stroke = Stroke::new(1.3, color);
    painter.line_segment([c + vec2(-d, -d), c + vec2(d, d)], stroke);
    painter.line_segment([c + vec2(d, -d), c + vec2(-d, d)], stroke);
}

fn paint_nav_icon(painter: &egui::Painter, rect: Rect, kind: NavIcon, color: Color32) {
    let c = rect.center();
    let s = rect.width();
    let stroke = Stroke::new(1.5, color);
    match kind {
        NavIcon::Grid => {
            let d = s * 0.26;
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let r = Rect::from_center_size(c + vec2(dx * s * 0.22, dy * s * 0.22), Vec2::splat(s * 0.30));
                painter.rect_filled(r, CornerRadius::same(1), color);
                let _ = d;
            }
        }
        NavIcon::Translate => {
            painter.text(c + vec2(-s * 0.10, s * 0.06), Align2::CENTER_CENTER, "文", FontId::proportional(s * 0.62), color);
            painter.text(c + vec2(s * 0.26, -s * 0.24), Align2::CENTER_CENTER, "A", FontId::proportional(s * 0.34), color);
        }
        NavIcon::Recognize => {
            let r = Rect::from_center_size(c, Vec2::splat(s * 0.64));
            let d = s * 0.22;
            for (a, b) in [
                (r.left_top(), r.left_top() + vec2(d, 0.0)),
                (r.left_top(), r.left_top() + vec2(0.0, d)),
                (r.right_top(), r.right_top() + vec2(-d, 0.0)),
                (r.right_top(), r.right_top() + vec2(0.0, d)),
                (r.left_bottom(), r.left_bottom() + vec2(d, 0.0)),
                (r.left_bottom(), r.left_bottom() + vec2(0.0, -d)),
                (r.right_bottom(), r.right_bottom() + vec2(-d, 0.0)),
                (r.right_bottom(), r.right_bottom() + vec2(0.0, -d)),
            ] {
                painter.line_segment([a, b], stroke);
            }
            painter.line_segment([c + vec2(-s * 0.14, 0.0), c + vec2(s * 0.14, 0.0)], stroke);
        }
        NavIcon::Hotkey => {
            let r = Rect::from_center_size(c, vec2(s * 0.78, s * 0.52));
            painter.rect_stroke(r, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment(
                [c + vec2(-s * 0.24, s * 0.10), c + vec2(s * 0.24, s * 0.10)],
                stroke,
            );
            for dx in [-0.22, 0.0, 0.22] {
                painter.line_segment(
                    [c + vec2(s * dx, -s * 0.12), c + vec2(s * dx, -s * 0.12)],
                    Stroke::new(2.0, color),
                );
            }
        }
        NavIcon::Service => {
            painter.circle_stroke(c, s * 0.30, stroke);
            painter.circle_filled(c, s * 0.10, color);
            for i in 0..6 {
                let a = std::f32::consts::TAU * i as f32 / 6.0;
                painter.line_segment(
                    [c + vec2(a.cos(), a.sin()) * s * 0.34, c + vec2(a.cos(), a.sin()) * s * 0.44],
                    stroke,
                );
            }
        }
        NavIcon::Plugin => {
            let r = Rect::from_center_size(c + vec2(0.0, s * 0.05), Vec2::splat(s * 0.46));
            painter.rect_stroke(r, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.circle_stroke(pos2(c.x, r.top()), s * 0.10, stroke);
            painter.circle_stroke(pos2(r.right(), c.y + s * 0.05), s * 0.09, stroke);
        }
        NavIcon::About => {
            painter.circle_stroke(c, s * 0.36, stroke);
            painter.text(c + vec2(0.0, -s * 0.06), Align2::CENTER_CENTER, "i", FontId::proportional(s * 0.5), color);
        }
    }
}

/// Our own mark: a soft teal tile with two overlapping speech bubbles, so the
/// sidebar keeps the reference's logo-sized anchor without reusing its artwork.
fn paint_logo(painter: &egui::Painter, rect: Rect) {
    let r = rect.width();
    let radius = CornerRadius::same((r * 0.26) as u8);
    painter.rect_filled(rect, radius, Color32::from_rgb(0x57, 0xb6, 0xc8));
    painter.rect_filled(
        Rect::from_min_max(rect.min, pos2(rect.left() + r * 0.72, rect.bottom() - r * 0.04)),
        CornerRadius::same((r * 0.24) as u8),
        Color32::from_rgb(0x6c, 0xc3, 0xc7),
    );
    painter.rect_filled(
        Rect::from_min_max(rect.min + vec2(r * 0.02, r * 0.02), pos2(rect.left() + r * 0.50, rect.top() + r * 0.74)),
        CornerRadius::same((r * 0.22) as u8),
        Color32::from_rgb(0x84, 0xd1, 0xc9),
    );
    painter.rect_filled(
        Rect::from_min_max(rect.min + vec2(r * 0.04, r * 0.03), pos2(rect.left() + r * 0.34, rect.top() + r * 0.46)),
        CornerRadius::same((r * 0.18) as u8),
        Color32::from_rgb(0x9e, 0xdf, 0xcf),
    );

    let white = Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0xe8);
    let front = Rect::from_min_size(
        rect.min + vec2(r * 0.17, r * 0.22),
        vec2(r * 0.50, r * 0.34),
    );
    painter.rect_filled(front, CornerRadius::same((r * 0.09) as u8), white);
    painter.circle_filled(
        pos2(front.left() + r * 0.10, front.bottom() + r * 0.02),
        r * 0.06,
        white,
    );
    for i in 0..3 {
        let y = front.top() + r * (0.10 + 0.07 * i as f32);
        painter.line_segment(
            [
                pos2(front.left() + r * 0.09, y),
                pos2(front.left() + r * (0.24 + 0.06 * i as f32), y),
            ],
            Stroke::new((r * 0.035).max(1.0), Color32::from_rgb(0x5f, 0xb9, 0xc6)),
        );
    }
    let back = Rect::from_min_size(
        rect.min + vec2(r * 0.38, r * 0.50),
        vec2(r * 0.46, r * 0.30),
    );
    painter.rect_stroke(
        back,
        CornerRadius::same((r * 0.08) as u8),
        Stroke::new((r * 0.035).max(1.0), white),
        StrokeKind::Inside,
    );
}

// ---------------------------------------------------------------------------
// Window shell
// ---------------------------------------------------------------------------

pub(super) fn settings_view(app: &mut PotApp, ui: &mut Ui) {
    let rect = ui.max_rect();
    let t = app.theme;
    ui.painter().rect_filled(rect, CornerRadius::same(12), BG);

    let side = Rect::from_min_max(rect.min, pos2(rect.left() + SIDEBAR_W, rect.bottom()));
    ui.painter().rect_filled(
        side,
        CornerRadius { nw: 12, sw: 12, ne: 0, se: 0 },
        BG,
    );

    let services = app.tab == Tab::Services;
    let header_h = if services { 48.0 + TAB_ROW_H } else { HEADER_H };
    let content_x = rect.left() + SIDEBAR_W;
    let header = Rect::from_min_max(pos2(content_x, rect.top()), pos2(rect.right(), rect.top() + header_h));
    ui.painter().rect_filled(
        header,
        CornerRadius { nw: 0, sw: 0, ne: 12, se: 0 },
        HEADER_BG,
    );

    // Title bar: page name on the left, the window buttons on the right.
    let title = page_title(app.tab);
    ui.painter().text(
        pos2(content_x + 20.0, rect.top() + 22.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(13.0),
        Color32::from_rgb(0xa8, 0xa8, 0xa8),
    );
    window_buttons(app, ui, rect);

    if services {
        service_tabs(app, ui, rect, content_x);
    }

    // Body below the header.
    let body = Rect::from_min_max(
        pos2(content_x, rect.top() + header_h),
        pos2(rect.right(), rect.bottom()),
    );
    let content = Rect::from_min_max(
        pos2(body.left() + 16.0, body.top() - 4.0),
        pos2(body.right() - 16.0, body.bottom() - 12.0),
    );
    match app.tab {
        Tab::Services => services_page(app, ui, body),
        Tab::General => general_page(app, ui, content),
        Tab::Translate => translate_page(app, ui, content),
        Tab::Recognize => recognize_page(app, ui, content),
        Tab::Hotkey => hotkey_page(app, ui, content),
        Tab::About => about_page(app, ui, content),
        _ => plugins_page(app, ui, content),
    }

    sidebar(app, ui, rect);

    if app.shot.path.is_some() && app.neo.modal == Modal::None {
        match std::env::var("POT_SHOT_MODAL").as_deref() {
            Ok("add") => {
                app.neo.modal = Modal::Add;
            }
            Ok("edit") => {
                if let Some(first) = service_items(app, app.neo.service_tab).first() {
                    let key = first.key.clone();
                    let name = first.name.clone();
                    open_edit(app, &key, &name);
                }
            }
            _ => {}
        }
    }
    if app.neo.modal != Modal::None {
        modal(app, ui, rect);
    }
    let _ = t;
}

fn page_title(tab: Tab) -> &'static str {
    match tab {
        Tab::General => "通用设置",
        Tab::Translate => "翻译设置",
        Tab::Recognize => "文字识别",
        Tab::Hotkey => "热键设置",
        Tab::Services => "服务设置",
        Tab::About => "关于应用",
        _ => "插件管理",
    }
}

fn window_buttons(app: &mut PotApp, ui: &mut Ui, rect: Rect) {
    let y = rect.top() + 22.0;
    let centers = [rect.right() - 118.0, rect.right() - 68.0, rect.right() - 18.0];
    let ids = ["neo_min", "neo_max", "neo_close"];
    for (i, (cx, id)) in centers.iter().zip(ids).enumerate() {
        let hit = Rect::from_center_size(pos2(*cx, y), vec2(30.0, 26.0));
        let resp = ui.interact(hit, Id::new(id), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(hit, CornerRadius::same(6), Color32::from_rgb(0x32, 0x32, 0x32));
        }
        let c = pos2(*cx, y);
        match i {
            0 => {
                ui.painter().line_segment(
                    [c + vec2(-5.0, 0.0), c + vec2(5.0, 0.0)],
                    Stroke::new(1.2, Color32::from_rgb(0xc8, 0xc8, 0xc8)),
                );
            }
            1 => {
                ui.painter().rect_stroke(
                    Rect::from_center_size(c, Vec2::splat(9.0)),
                    CornerRadius::same(1),
                    Stroke::new(1.2, Color32::from_rgb(0xc8, 0xc8, 0xc8)),
                    StrokeKind::Inside,
                );
            }
            _ => paint_close(ui.painter(), hit, Color32::from_rgb(0xc8, 0xc8, 0xc8)),
        }
        if resp.clicked() {
            match i {
                0 => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                1 => {
                    let now = ui.ctx().input(|i| i.viewport().maximized).unwrap_or(false);
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!now));
                }
                _ => {
                    if app.shot.path.is_some() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    } else {
                        app.close_settings(ui.ctx());
                    }
                }
            }
        }
    }
    // Dragging the empty part of the title bar moves the window.
    let drag_area = Rect::from_min_max(
        pos2(rect.left() + SIDEBAR_W + 140.0, rect.top()),
        pos2(rect.right() - 120.0, rect.top() + 46.0),
    );
    let drag = ui.interact(drag_area, Id::new("neo_drag"), Sense::click_and_drag());
    if drag.drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

fn service_tabs(app: &mut PotApp, ui: &mut Ui, rect: Rect, content_x: f32) {
    let width = 286.0;
    let height = 36.0;
    let track = Rect::from_center_size(
        pos2((content_x + rect.right()) * 0.5, rect.top() + 65.0),
        vec2(width, height),
    );
    ui.painter().rect_filled(track, CornerRadius::same(8), TAB_TRACK);
    let labels = ["文本翻译", "文字识别", "语音合成"];
    let tab_w = (width - 8.0) / 3.0;
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::from_min_size(
            pos2(track.left() + 4.0 + tab_w * i as f32, track.top() + 4.0),
            vec2(tab_w, height - 8.0),
        );
        let resp = ui.interact(r, Id::new(("neo_stab", i)), Sense::click());
        if app.neo.service_tab == i {
            ui.painter().rect_filled(r, CornerRadius::same(6), TAB_ON);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(6), Color32::from_rgb(0x3e, 0x3e, 0x3e));
        }
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::proportional(12.0),
            if app.neo.service_tab == i { TEXT } else { Color32::from_rgb(0x8a, 0x8a, 0x8a) },
        );
        if resp.clicked() {
            app.neo.service_tab = i;
        }
    }
}

fn sidebar(app: &mut PotApp, ui: &mut Ui, rect: Rect) {
    let side = Rect::from_min_max(rect.min, pos2(rect.left() + SIDEBAR_W, rect.bottom()));
    // Our own mark keeps the reference's 56 px logo slot; the original artwork
    // is not reused.
    if rect.height() >= 540.0 {
        let logo = Rect::from_center_size(pos2(side.center().x, rect.top() + 66.0), Vec2::splat(56.0));
        paint_logo(ui.painter(), logo);
    }

    let entries: [(Tab, NavIcon, &str); 7] = [
        (Tab::General, NavIcon::Grid, "通用设置"),
        (Tab::Translate, NavIcon::Translate, "翻译设置"),
        (Tab::Recognize, NavIcon::Recognize, "文字识别"),
        (Tab::Hotkey, NavIcon::Hotkey, "热键设置"),
        (Tab::Services, NavIcon::Service, "服务设置"),
        (Tab::Plugin, NavIcon::Plugin, "插件管理"),
        (Tab::About, NavIcon::About, "关于应用"),
    ];
    // Keep all seven pages reachable when the zoom makes the logical window
    // shorter: at 100% this is the reference's 138/55/50 layout unchanged.
    let top = if rect.height() < 540.0 { 100.0 } else { 138.0 };
    let step = ((rect.bottom() - 24.0 - top) / 7.0).clamp(34.0, 55.0);
    let row_h = (step - 5.0).max(28.0);
    for (i, (tab, icon, label)) in entries.iter().enumerate() {
        let r = Rect::from_min_size(
            pos2(side.left() + 9.0, rect.top() + top + step * i as f32),
            vec2(210.0, row_h),
        );
        let resp = ui.interact(r, Id::new(("neo_nav", i)), Sense::click());
        let active = app.tab == *tab;
        if active {
            ui.painter().rect_filled(r, CornerRadius::same(8), Color32::from_rgb(0x35, 0x35, 0x35));
        } else if resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(8), Color32::from_rgb(0x2d, 0x2d, 0x2d));
        }
        let irect = Rect::from_center_size(pos2(r.left() + 37.0, r.center().y), Vec2::splat(20.0));
        paint_nav_icon(
            ui.painter(),
            irect,
            *icon,
            if active { Color32::from_rgb(0xdc, 0xdc, 0xdc) } else { Color32::from_rgb(0xb6, 0xb6, 0xb6) },
        );
        ui.painter().text(
            pos2(r.left() + 88.0, r.center().y),
            Align2::LEFT_CENTER,
            *label,
            FontId::proportional(14.0),
            if active { TEXT } else { Color32::from_rgb(0xd6, 0xd6, 0xd6) },
        );
        if resp.clicked() {
            app.tab = *tab;
            app.neo.modal = Modal::None;
        }
    }
}

// ---------------------------------------------------------------------------
// Pages
// ---------------------------------------------------------------------------

fn page_scroll(ui: &mut Ui, content: Rect, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
        let mut area = egui::ScrollArea::vertical()
            .id_salt("neo_page")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .auto_shrink([false, false]);
        // Saved-picture helper: draw a page further down without input.
        if let Ok(offset) = std::env::var("POT_SHOT_SCROLL") {
            if let Ok(px) = offset.parse::<f32>() {
                area = area.vertical_scroll_offset(px);
            }
        }
        area.show(ui, |ui| {
            ui.set_width(content.width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui);
            ui.add_space(18.0);
        });
    });
}

fn general_page(app: &mut PotApp, ui: &mut Ui, content: Rect) {
    page_scroll(ui, content, |ui| {
        card(ui, |ui| {
            row(ui, "开机自启", 65.0, |ui| {
                let mut on = autostart_enabled();
                if toggle(ui, &mut on).clicked() {
                    match set_autostart(on) {
                        Ok(()) => app.show_toast(if on { "已开启开机自启" } else { "已关闭开机自启" }),
                        Err(e) => app.show_toast(&e),
                    }
                }
            });
            row(ui, "检查更新", 65.0, |ui| {
                let mut on = app.cfg.check_update;
                if toggle(ui, &mut on).clicked() {
                    app.cfg.check_update = on;
                    app.cfg.save();
                }
            });
            row(ui, "关闭时最小化到托盘", 65.0, |ui| {
                let mut on = true;
                let _ = toggle(ui, &mut on);
            });
            row(ui, "监听端口", 65.0, |ui| {
                let mut port = app.cfg.server_port.to_string();
                if inline_input(ui, "neo_port", 96.0, &mut port, "60828").changed() {
                    if let Ok(p) = port.parse::<u16>() {
                        app.cfg.server_port = p;
                        app.cfg.save();
                    }
                }
            });
        });
        ui.add_space(20.0);
        card(ui, |ui| {
            row(ui, "显示语言", 65.0, |ui| {
                let labels = [("zh_cn".to_string(), "简体中文".to_string()), ("en".to_string(), "English".to_string())];
                let current = labels.iter().find(|(k, _)| *k == app.cfg.app_language).map(|(_, v)| v.as_str()).unwrap_or("简体中文");
                if let Some(picked) = select(ui, "neo_lang", 116.0, current, &labels) {
                    app.cfg.app_language = picked;
                    app.cfg.save();
                }
            });
            row(ui, "主题", 65.0, |ui| {
                let labels = [
                    ("system".to_string(), "跟随系统".to_string()),
                    ("dark".to_string(), "深色".to_string()),
                    ("light".to_string(), "浅色".to_string()),
                ];
                let current = labels.iter().find(|(k, _)| *k == app.cfg.app_theme).map(|(_, v)| v.as_str()).unwrap_or("跟随系统");
                if let Some(picked) = select(ui, "neo_theme", 116.0, current, &labels) {
                    app.cfg.app_theme = picked;
                    app.cfg.save();
                }
            });
            row(ui, "字体", 65.0, |ui| {
                let mut families = vec![("default".to_string(), "默认".to_string())];
                families.extend(font_families().iter().map(|f| (f.clone(), f.clone())));
                let current = if app.cfg.app_font == "default" { "默认".to_string() } else { app.cfg.app_font.clone() };
                if let Some(picked) = select(ui, "neo_font", 116.0, &current, &families) {
                    app.cfg.app_font = picked;
                    app.cfg.save();
                }
            });
            row(ui, "备用字体", 65.0, |ui| {
                let mut families = vec![("default".to_string(), "默认".to_string())];
                families.extend(font_families().iter().map(|f| (f.clone(), f.clone())));
                let current = if app.cfg.app_fallback_font == "default" { "默认".to_string() } else { app.cfg.app_fallback_font.clone() };
                if let Some(picked) = select(ui, "neo_fallback_font", 116.0, &current, &families) {
                    app.cfg.app_fallback_font = picked;
                    app.cfg.save();
                }
            });
            row(ui, "字体大小", 65.0, |ui| {
                let options: Vec<(String, String)> = [(12, "小 (12px)"), (14, "较小 (14px)"), (16, "标准 (16px)"), (18, "较大 (18px)"), (20, "大 (20px)")]
                    .iter()
                    .map(|(n, l)| (n.to_string(), l.to_string()))
                    .collect();
                let current = options.iter().find(|(k, _)| *k == format!("{}", app.cfg.app_font_size as i32)).map(|(_, v)| v.clone()).unwrap_or_else(|| "标准 (16px)".into());
                if let Some(picked) = select(ui, "neo_font_size", 126.0, &current, &options) {
                    app.cfg.app_font_size = picked.parse().unwrap_or(16.0);
                    app.cfg.save();
                }
            });
            row(ui, "字重", 65.0, |ui| {
                let options = [
                    ("regular".to_string(), "常规".to_string()),
                    ("medium".to_string(), "中等".to_string()),
                    ("bold".to_string(), "加粗".to_string()),
                ];
                let current = options
                    .iter()
                    .find(|(k, _)| *k == app.cfg.app_font_weight)
                    .map(|(_, v)| v.as_str())
                    .unwrap_or("常规");
                if let Some(picked) = select(ui, "neo_font_weight", 116.0, current, &options) {
                    app.cfg.app_font_weight = picked;
                    app.cfg.save();
                }
            });
            row(ui, "软件 UI 缩放", 65.0, |ui| {
                let options: Vec<(String, String)> = [80, 90, 100, 110, 125, 150]
                    .iter()
                    .map(|n| (n.to_string(), format!("{n}%")))
                    .collect();
                let current = format!("{}", app.cfg.app_ui_scale.round() as i32);
                let shown = options
                    .iter()
                    .find(|(k, _)| *k == current)
                    .map(|(_, v)| v.clone())
                    .unwrap_or_else(|| format!("{current}%"));
                if let Some(picked) = select(ui, "neo_ui_scale", 116.0, &shown, &options) {
                    app.cfg.app_ui_scale = picked.parse().unwrap_or(100.0);
                    app.cfg.save();
                }
            });
            row(ui, "开发模式", 65.0, |ui| {
                let mut on = app.cfg.dev_mode;
                if toggle(ui, &mut on).clicked() {
                    app.cfg.dev_mode = on;
                    app.cfg.save();
                }
            });
            row(ui, "日志级别", 65.0, |ui| {
                let options = [("debug".to_string(), "debug".to_string()), ("info".to_string(), "info".to_string()), ("warn".to_string(), "warn".to_string()), ("error".to_string(), "error".to_string())];
                if select(ui, "neo_log", 92.0, "debug", &options).is_some() {}
            });
        });
        ui.add_space(20.0);
        card(ui, |ui| {
            row(ui, "代理设置", 60.0, |ui| {
                let mut on = app.cfg.proxy_enable;
                if toggle(ui, &mut on).clicked() {
                    app.cfg.proxy_enable = on;
                    app.cfg.save();
                }
            });
            let w = ui.available_width();
            let half = (w - 44.0) / 2.0 - 14.0;
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    labeled_field(ui, "neo_proxy_host", half, "主机 *", &mut app.cfg.proxy_host, "127.0.0.1", false);
                    ui.add_space(10.0);
                    labeled_field(ui, "neo_proxy_user", half, "用户名", &mut app.cfg.proxy_username, "", false);
                });
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    let resp = labeled_field(ui, "neo_proxy_port", half, "端口 *", &mut app.cfg.proxy_port, "", false);
                    if resp.clicked() {}
                    ui.add_space(10.0);
                    labeled_field(ui, "neo_proxy_pass", half, "密码", &mut app.cfg.proxy_password, "", true);
                });
            });
            ui.add_space(12.0);
        });
    });
}

fn translate_page(app: &mut PotApp, ui: &mut Ui, content: Rect) {
    let languages: Vec<(String, String)> =
        LANGUAGES.iter().map(|l| (l.code.to_string(), lang::lang_name(l.code, true))).collect();
    page_scroll(ui, content, |ui| {
        card(ui, |ui| {
            let opts = |extra: bool| -> Vec<(String, String)> {
                let mut v = Vec::new();
                if extra {
                    v.push(("auto".into(), "自动检测".into()));
                }
                v.extend(languages.clone());
                v
            };
            row(ui, "源语言", 66.0, |ui| {
                let cur = lang::lang_name(&app.cfg.translate_source_language, true);
                if let Some(p) = select(ui, "neo_src_lang", 130.0, &cur, &opts(true)) {
                    app.cfg.translate_source_language = p;
                    app.cfg.save();
                }
            });
            row(ui, "目标语言", 66.0, |ui| {
                let cur = lang::lang_name(&app.cfg.translate_target_language, true);
                if let Some(p) = select(ui, "neo_dst_lang", 130.0, &cur, &opts(false)) {
                    app.cfg.translate_target_language = p;
                    app.cfg.save();
                }
            });
            row(ui, "第二目标语言", 66.0, |ui| {
                let cur = lang::lang_name(&app.cfg.translate_second_language, true);
                if let Some(p) = select(ui, "neo_second_lang", 130.0, &cur, &opts(false)) {
                    app.cfg.translate_second_language = p;
                    app.cfg.save();
                }
            });
            row(ui, "语言检测", 66.0, |ui| {
                let options = [("local".to_string(), "本地检测".to_string()), ("baidu".to_string(), "百度".to_string()), ("google".to_string(), "Google".to_string())];
                let cur = if app.cfg.translate_detect_engine == "local" { "本地检测".to_string() } else { app.cfg.translate_detect_engine.clone() };
                if let Some(p) = select(ui, "neo_detect", 116.0, &cur, &options) {
                    app.cfg.translate_detect_engine = p;
                    app.cfg.save();
                }
            });
            row(ui, "自动复制", 66.0, |ui| {
                let options = [("disable".to_string(), "关闭".to_string()), ("source".to_string(), "原文".to_string()), ("target".to_string(), "译文".to_string()), ("source_target".to_string(), "原文和译文".to_string())];
                let cur = options.iter().find(|(k, _)| *k == app.cfg.translate_auto_copy).map(|(_, v)| v.clone()).unwrap_or_else(|| "关闭".into());
                if let Some(p) = select(ui, "neo_copy", 116.0, &cur, &options) {
                    app.cfg.translate_auto_copy = p;
                    app.cfg.save();
                }
            });
        });
        ui.add_space(20.0);
        card(ui, |ui| {
            row(ui, "划词翻译自检", 40.0, |ui| {
                if plain_chip(ui, "读取当前选区").clicked() {
                    let (_, report) = crate::selection::read_text(false);
                    app.selection_report = Some(report);
                }
            });
            ui.add_space(6.0);
            match app.selection_report.clone() {
                Some(report) => {
                    let method = match report.method.as_str() {
                        "wayland-primary" => "Wayland 主选区",
                        "x11-primary" => "X11 主选区",
                        "clipboard-copy" => "模拟复制 + 剪贴板",
                        _ => "未读到",
                    };
                    ui.horizontal(|ui| {
                        ui.add_space(14.0);
                        ui.label(
                            RichText::new(format!("环境：{}", report.environment_line()))
                                .size(11.5)
                                .color(DIM),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.add_space(14.0);
                        ui.label(
                            RichText::new(format!("主选区：{}", report.primary_summary()))
                                .size(11.5)
                                .color(DIM),
                        );
                    });
                    if report.chosen.is_empty() {
                        ui.horizontal(|ui| {
                            ui.add_space(14.0);
                            ui.label(
                                RichText::new(format!("结果：{method}"))
                                    .size(11.5)
                                    .color(Color32::from_rgb(0xe0, 0x7c, 0x8a)),
                            );
                        });
                        ui.add_space(2.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(14.0);
                            ui.label(
                                RichText::new(report.failure_hint())
                                    .size(11.0)
                                    .color(FAINT),
                            );
                        });
                    } else {
                        let preview: String = report.chosen.chars().take(80).collect();
                        ui.horizontal(|ui| {
                            ui.add_space(14.0);
                            ui.label(
                                RichText::new(format!(
                                    "结果：{method}，{} 字",
                                    report.chosen.chars().count()
                                ))
                                .size(11.5)
                                .color(ACCENT),
                            );
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(14.0);
                            ui.label(RichText::new(preview).size(11.5).color(TEXT));
                        });
                    }
                }
                None => {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(14.0);
                        ui.label(
                            RichText::new(
                                "先在别的程序里选中文字，再点“读取当前选区”。Linux 原版只读主选区（PRIMARY）；读不到时本版会再模拟一次 Ctrl+C。",
                            )
                            .size(11.0)
                            .color(FAINT),
                        );
                    });
                }
            }
            ui.add_space(8.0);
        });
        ui.add_space(20.0);
        card(ui, |ui| {
            let toggles: [(&str, bool); 10] = [
                ("禁用历史记录", app.cfg.history_disable),
                ("增量翻译", app.cfg.incremental_translate),
                ("动态翻译", app.cfg.dynamic_translate),
                ("删除换行", app.cfg.translate_delete_newline),
                ("记住目标语言", app.cfg.translate_remember_language),
                ("记住窗口大小", app.cfg.translate_remember_window_size),
                ("失去焦点时隐藏", app.cfg.translate_close_on_blur),
                ("窗口置顶", app.cfg.translate_always_on_top),
                ("隐藏原文区", app.cfg.hide_source),
                ("隐藏语言区", app.cfg.hide_language),
            ];
            for (label, mut value) in toggles {
                let mut next = value;
                row(ui, label, 58.0, |ui| {
                    if toggle(ui, &mut next).clicked() {
                        value = next;
                    }
                });
                if value != next {
                    // saved below by matching the label
                }
                match label {
                    "禁用历史记录" => app.cfg.history_disable = next,
                    "增量翻译" => app.cfg.incremental_translate = next,
                    "动态翻译" => app.cfg.dynamic_translate = next,
                    "删除换行" => app.cfg.translate_delete_newline = next,
                    "记住目标语言" => app.cfg.translate_remember_language = next,
                    "记住窗口大小" => app.cfg.translate_remember_window_size = next,
                    "失去焦点时隐藏" => app.cfg.translate_close_on_blur = next,
                    "窗口置顶" => app.cfg.translate_always_on_top = next,
                    "隐藏原文区" => app.cfg.hide_source = next,
                    "隐藏语言区" => app.cfg.hide_language = next,
                    _ => {}
                }
            }
            row(ui, "原文区占比", 58.0, |ui| {
                let mut ratio = app.cfg.translate_source_ratio.clamp(0.15, 0.85);
                let resp = ui.add_sized(
                    [170.0, 22.0],
                    egui::Slider::new(&mut ratio, 0.15..=0.85)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                );
                if resp.changed() {
                    app.cfg.translate_source_ratio = ratio;
                }
            });
            app.cfg.save();
        });
        ui.add_space(20.0);
        card(ui, |ui| {
            row(ui, "窗口位置", 66.0, |ui| {
                let options = [("mouse".to_string(), "跟随鼠标".to_string()), ("previous".to_string(), "上次位置".to_string())];
                let cur = if app.cfg.translate_window_position == "previous" { "上次位置".to_string() } else { "跟随鼠标".to_string() };
                if let Some(p) = select(ui, "neo_pos", 116.0, &cur, &options) {
                    app.cfg.translate_window_position = p;
                    app.cfg.save();
                }
            });
            row(ui, "翻译窗口大小", 66.0, |ui| {
                ui.label(RichText::new(format!("{} x {}", app.cfg.translate_window_width as i32, app.cfg.translate_window_height as i32)).size(12.0).color(DIM));
            });
            row(ui, "长按Mod右键移动", 66.0, |ui| {
                ui.label(RichText::new("由系统窗口管理器处理").size(12.0).color(DIM));
            });
            ui.label(
                RichText::new("移动与缩放交给窗口管理器，和原作一致：niri 用 Mod + 左键拖动移动、Mod + 右键拖动缩放。")
                    .size(11.0)
                    .color(FAINT),
            );
        });
    });
}

fn recognize_page(app: &mut PotApp, ui: &mut Ui, content: Rect) {
    page_scroll(ui, content, |ui| {
        card(ui, |ui| {
            row(ui, "识别语言", 66.0, |ui| {
                let options = [("auto".to_string(), "自动检测".to_string()), ("zh_cn".to_string(), "简体中文".to_string()), ("en".to_string(), "English".to_string()), ("ja".to_string(), "日本語".to_string())];
                let cur = options.iter().find(|(k, _)| *k == app.cfg.recognize_language).map(|(_, v)| v.clone()).unwrap_or_else(|| "自动检测".into());
                if let Some(p) = select(ui, "neo_rec_lang", 116.0, &cur, &options) {
                    app.cfg.recognize_language = p;
                    app.cfg.save();
                }
            });
            let items: [(&str, bool); 4] = [
                ("删除换行", app.cfg.recognize_delete_newline),
                ("自动复制", app.cfg.recognize_auto_copy),
                ("隐藏识别窗口", app.cfg.recognize_hide_window),
                ("失去焦点时隐藏", app.cfg.recognize_close_on_blur),
            ];
            for (label, current) in items {
                let mut on = current;
                row(ui, label, 58.0, |ui| {
                    let _ = toggle(ui, &mut on);
                });
                if on != current {
                    match label {
                        "删除换行" => app.cfg.recognize_delete_newline = on,
                        "自动复制" => app.cfg.recognize_auto_copy = on,
                        "隐藏识别窗口" => app.cfg.recognize_hide_window = on,
                        _ => app.cfg.recognize_close_on_blur = on,
                    }
                    app.cfg.save();
                }
            }
        });
        ui.add_space(20.0);
        card(ui, |ui| {
            row(ui, "识别服务", 66.0, |ui| {
                let names: Vec<String> = app.cfg.recognize_service_list.iter().map(|k| engine::service_style(k).0).collect();
                ui.label(RichText::new(if names.is_empty() { "未配置".to_string() } else { names.join("、") }).size(12.5).color(DIM));
            });
            row(ui, "截图方式", 66.0, |ui| {
                ui.label(RichText::new("系统截图（grim / slurp）").size(12.5).color(DIM));
            });
        });
    });
}

fn hotkey_page(app: &mut PotApp, ui: &mut Ui, content: Rect) {
    page_scroll(ui, content, |ui| {
        card(ui, |ui| {
            let labels = ["划词翻译", "输入翻译", "文字识别", "截图翻译"];
            let mut values = [
                app.cfg.hotkey_selection_translate.clone(),
                app.cfg.hotkey_input_translate.clone(),
                app.cfg.hotkey_ocr_recognize.clone(),
                app.cfg.hotkey_ocr_translate.clone(),
            ];
            let mut changed = false;
            for (i, label) in labels.iter().enumerate() {
                row(ui, label, 66.0, |ui| {
                    if inline_input(ui, ("neo_hotkey", i), 190.0, &mut values[i], "未设置").changed() {
                        changed = true;
                    }
                });
            }
            if changed {
                app.cfg.hotkey_selection_translate = values[0].clone();
                app.cfg.hotkey_input_translate = values[1].clone();
                app.cfg.hotkey_ocr_recognize = values[2].clone();
                app.cfg.hotkey_ocr_translate = values[3].clone();
                app.cfg.save();
            }
        });
        ui.add_space(20.0);
        card(ui, |ui| {
            let base = format!("http://127.0.0.1:{}", app.cfg.server_port);
            for (title, route) in [
                ("划词翻译", "/selection_translate"),
                ("输入翻译", "/input_translate"),
                ("文字识别", "/ocr_recognize"),
                ("截图翻译", "/ocr_translate"),
            ] {
                row(ui, title, 60.0, |ui| {
                    ui.label(RichText::new(format!("{base}{route}")).size(12.0).color(DIM));
                });
            }
            ui.add_space(8.0);
        });
    });
}

// ---------------------------------------------------------------------------
// Services
// ---------------------------------------------------------------------------

fn service_items(app: &PotApp, tab: usize) -> Vec<ServiceItem> {
    let (keys, builtin): (Vec<String>, Vec<(&str, &str, u32, &str)>) = match tab {
        1 => (
            app.cfg.recognize_service_list.clone(),
            vec![("tesseract", "Tesseract OCR", 0x2f6feb, "T")],
        ),
        2 => (
            app.cfg.tts_service_list.clone(),
            vec![("lingva_tts", "Lingva 语音", 0x7c5cff, "L")],
        ),
        _ => (app.cfg.translate_engines.clone(), Vec::new()),
    };
    let mut items = Vec::new();
    for key in keys {
        if items.iter().any(|i: &ServiceItem| i.key == key) {
            continue;
        }
        let enabled = !app.neo.disabled.contains(&key);
        let name = app.neo.names.get(&key).cloned();
        if let Some((k, label, color, badge)) = builtin.iter().find(|(k, _, _, _)| *k == key) {
            items.push(ServiceItem {
                key,
                name: name.unwrap_or_else(|| label.to_string()),
                color: Color32::from_rgb(((color >> 16) & 0xff) as u8, ((color >> 8) & 0xff) as u8, (color & 0xff) as u8),
                badge: badge.to_string(),
                enabled,
                plugin: false,
            });
            continue;
        }
        let (mut label, mut color, badge) = engine::service_style(&key);
        let plugin = crate::plugin::is_plugin_key(crate::plugin::service_name(&key));
        if !plugin {
            label = engine::engine_info(&key).zh.to_string();
        } else {
            // Neutral brand-free badge colours that sit where the reference's
            // Baidu (blue) and DeepSeek (purple) icons are.
            let folder = crate::plugin::service_name(&key).to_lowercase();
            if folder.contains("baidu") {
                color = 0x2d6cf6;
            } else if folder.contains("deepseek") {
                color = 0x6d5dfc;
            }
            label = format!("{label}[插件]");
        }
        if let Some(custom) = name {
            label = custom;
        }
        items.push(ServiceItem {
            key,
            name: label,
            color: Color32::from_rgb(((color >> 16) & 0xff) as u8, ((color >> 8) & 0xff) as u8, (color & 0xff) as u8),
            badge,
            enabled,
            plugin,
        });
    }
    for key in &app.neo.disabled {
        if items.iter().any(|i| &i.key == key) {
            continue;
        }
        let (label, color, badge) = engine::service_style(key);
        items.push(ServiceItem {
            key: key.clone(),
            name: label,
            color: Color32::from_rgb(((color >> 16) & 0xff) as u8, ((color >> 8) & 0xff) as u8, (color & 0xff) as u8),
            badge,
            enabled: false,
            plugin: false,
        });
    }
    items
}

fn plugin_of(key: &str) -> Option<crate::plugin::Plugin> {
    let name = crate::plugin::service_name(key);
    crate::plugin::installed()
        .into_iter()
        .find(|p| p.name == name)
}

/// Opens the edit dialog for one service. A plugin brings its own `needs`
/// rows from info.json (API keys, app ids, selects), so the dialog shows the
/// same fields the service actually reads from the config.
fn open_edit(app: &mut PotApp, key: &str, display: &str) {
    let plugin = plugin_of(key);
    app.neo.edit_key = Some(key.to_string());
    app.neo.edit_name = app
        .neo
        .names
        .get(key)
        .cloned()
        .unwrap_or_else(|| display.to_string());
    app.neo.edit_url = default_url(app, key);
    app.neo.edit_needs = plugin
        .as_ref()
        .map(|p| p.info.needs.clone())
        .unwrap_or_default();
    app.neo.edit_plugin = plugin.as_ref().map(|p| p.name.clone());
    app.neo.edit_values.clear();
    if let Some(plugin) = &plugin {
        let config = app.cfg.plugin_config(&plugin.name, false);
        for need in &plugin.info.needs {
            app.neo
                .edit_values
                .insert(need.key.clone(), crate::plugin::need_value(&config, &need.key));
        }
    }
    app.neo.modal = Modal::Edit;
}

fn services_page(app: &mut PotApp, ui: &mut Ui, body: Rect) {
    let inner = Rect::from_min_max(
        pos2(body.left() + 20.0, body.top() + 5.0),
        pos2(body.right() - 8.0, body.bottom() - 37.0),
    );
    let button_h = 30.0;
    let list_bottom = inner.bottom() - button_h - 16.0;
    let list_rect = Rect::from_min_max(inner.min, pos2(inner.right(), list_bottom));

    let items = service_items(app, app.neo.service_tab);
    let mut action: Option<(Action, String)> = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(list_rect), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("neo_service_list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(list_rect.width());
                ui.spacing_mut().item_spacing.y = 0.0;
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        ui.add_space(8.0);
                    }
                    Frame::new()
                        .fill(CARD)
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(14, 5))
                        .show(ui, |ui| {
                            ui.set_width(list_rect.width() - 28.0);
                            if let Some(a) = service_row(app, ui, item, index) {
                                action = Some(a);
                            }
                        });
                }
                if items.is_empty() {
                    ui.add_space(10.0);
                    ui.label(RichText::new("还没有服务，点击下方按钮添加。").size(12.5).color(DIM));
                    ui.add_space(10.0);
                }
            });
    });

    let gap = 12.0;
    let half = (inner.width() - gap) / 2.0;
    let y = inner.bottom() - button_h;
    let left = Rect::from_min_size(pos2(inner.left(), y), vec2(half, button_h));
    let right = Rect::from_min_size(pos2(inner.left() + half + gap, y), vec2(half, button_h));
    if paint_bar_button(ui, left, "添加内置服务") {
        app.neo.add_plugins = false;
        app.neo.modal = Modal::Add;
    }
    if paint_bar_button(ui, right, "添加已安装插件") {
        app.neo.add_plugins = true;
        app.neo.modal = Modal::Add;
    }

    if let Some((act, key)) = action {
        match act {
            Action::Toggle(on) => toggle_service(app, &key, on),
            Action::Edit => {
                let display = items.iter().find(|i| i.key == key).map(|i| i.name.clone()).unwrap_or_default();
                open_edit(app, &key, &display);
            }
            Action::Delete => delete_service(app, &key),
        }
    }
}

enum Action {
    Toggle(bool),
    Edit,
    Delete,
}

fn paint_bar_button(ui: &mut Ui, rect: Rect, label: &str) -> bool {
    let resp = ui.interact(rect, Id::new(("neo_bar_btn", label)), Sense::click());
    let fill = if resp.hovered() { Color32::from_rgb(0x42, 0x42, 0x42) } else { BTN };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.0),
        Color32::from_rgb(0xac, 0xac, 0xac),
    );
    resp.clicked()
}

fn service_row(app: &mut PotApp, ui: &mut Ui, item: &ServiceItem, index: usize) -> Option<(Action, String)> {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 68.0), Sense::hover());
    let icon = Rect::from_min_size(pos2(rect.left() + 2.0, rect.center().y - 15.0), Vec2::splat(30.0));
    paint_badge(ui.painter(), icon, item.color, &item.badge);
    ui.painter().text(
        pos2(icon.right() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        &item.name,
        FontId::proportional(14.5),
        if item.enabled { Color32::WHITE } else { DIM },
    );

    let tog_rect = Rect::from_center_size(pos2(rect.right() - 124.0, rect.center().y), vec2(44.0, 24.0));
    let edit_rect = Rect::from_center_size(pos2(rect.right() - 78.0, rect.center().y), vec2(22.0, 22.0));
    let del_rect = Rect::from_center_size(pos2(rect.right() - 44.0, rect.center().y), vec2(22.0, 22.0));

    let mut enabled = item.enabled;
    let tr = ui.interact(tog_rect, Id::new(("neo_tog", index, &item.key)), Sense::click());
    let track = if enabled { ACCENT } else { Color32::from_rgb(0x3a, 0x3a, 0x3a) };
    ui.painter().rect_filled(tog_rect, CornerRadius::same(12), track);
    ui.painter().circle_filled(
        pos2(if enabled { tog_rect.right() - 12.0 } else { tog_rect.left() + 12.0 }, tog_rect.center().y),
        9.0,
        Color32::WHITE,
    );
    let er = ui.interact(edit_rect, Id::new(("neo_edit", index, &item.key)), Sense::click());
    paint_pencil(ui.painter(), edit_rect, Color32::from_rgb(0xc4, 0xc4, 0xc4));
    let dr = ui.interact(del_rect, Id::new(("neo_del", index, &item.key)), Sense::click());
    paint_trash(ui.painter(), del_rect, DANGER);

    if tr.clicked() {
        enabled = !enabled;
        return Some((Action::Toggle(enabled), item.key.clone()));
    }
    if er.clicked() {
        return Some((Action::Edit, item.key.clone()));
    }
    if dr.clicked() {
        return Some((Action::Delete, item.key.clone()));
    }
    let _ = app;
    None
}

fn list_for<'a>(app: &'a mut PotApp, tab: usize) -> &'a mut Vec<String> {
    match tab {
        1 => &mut app.cfg.recognize_service_list,
        2 => &mut app.cfg.tts_service_list,
        _ => &mut app.cfg.translate_engines,
    }
}

fn toggle_service(app: &mut PotApp, key: &str, on: bool) {
    let tab = app.neo.service_tab;
    let list = list_for(app, tab);
    if on {
        if !list.iter().any(|k| k == key) {
            list.push(key.to_string());
        }
        app.neo.disabled.remove(key);
    } else {
        list.retain(|k| k != key);
        app.neo.disabled.insert(key.to_string());
    }
    app.cfg.save();
}

fn delete_service(app: &mut PotApp, key: &str) {
    let tab = app.neo.service_tab;
    list_for(app, tab).retain(|k| k != key);
    app.neo.disabled.remove(key);
    app.cfg.save();
}

fn default_url(app: &PotApp, key: &str) -> String {
    if let Some(url) = app.neo.urls.get(key) {
        return url.clone();
    }
    match key {
        "google" => app.cfg.google_url.clone(),
        "mymemory" => app.cfg.mymemory_url.clone(),
        "lingva_tts" | "lingva" => app.cfg.lingva_url.clone(),
        _ => String::new(),
    }
}

fn available_services(app: &PotApp, tab: usize) -> Vec<(&'static str, &'static str, u32, &'static str)> {
    match tab {
        1 => vec![("tesseract", "Tesseract OCR", 0x2f6feb, "T")],
        2 => vec![("lingva_tts", "Lingva 语音", 0x7c5cff, "L")],
        _ => ENGINES.iter().map(|e| (e.key, e.zh, e.color, e.badge)).collect(),
    }
}

fn add_service(app: &mut PotApp, key: &str) {
    let tab = app.neo.service_tab;
    let list = list_for(app, tab);
    if !list.iter().any(|k| k == key) {
        list.push(key.to_string());
    }
    app.neo.disabled.remove(key);
    app.cfg.save();
    app.neo.modal = Modal::None;
}

// ---------------------------------------------------------------------------
// Plugins / About
// ---------------------------------------------------------------------------

fn plugins_page(app: &mut PotApp, ui: &mut Ui, content: Rect) {
    page_scroll(ui, content, |ui| {
        card(ui, |ui| {
            row(ui, "插件目录", 62.0, |ui| {
                if plain_chip(ui, "打开目录").clicked() {
                    open_folder(&crate::plugin::folder_text());
                }
            });
            let plugins = crate::plugin::installed();
            if plugins.is_empty() {
                ui.add_space(8.0);
                ui.label(RichText::new("还没有安装插件。把 .potext 文件放入插件目录即可。").size(12.5).color(DIM));
                ui.add_space(12.0);
            } else {
                let list: Vec<(String, String, String, usize)> = plugins
                    .iter()
                    .map(|p| (p.title(), p.info.plugin_type.clone(), p.name.clone(), p.info.language.len()))
                    .collect();
                for (title, kind, name, langs) in list {
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), 62.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add_space(14.0);
                            ui.vertical(|ui| {
                                ui.label(RichText::new(title).size(13.5).color(TEXT));
                                ui.label(
                                    RichText::new(format!("{kind} · {name} · {langs} 种语言"))
                                        .size(11.0)
                                        .color(DIM),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add_space(12.0);
                                if ui.add(egui::Button::new(RichText::new("移除").size(12.0).color(DANGER))).clicked() {
                                    if let Some(p) = crate::plugin::installed().iter().find(|p| p.name == name) {
                                        if let Err(e) = crate::plugin::remove(&p.info.plugin_type, &p.name) {
                                            app.show_toast(&e);
                                        }
                                    }
                                }
                            });
                        },
                    );
                }
            }
        });
    });
}

fn about_page(app: &mut PotApp, ui: &mut Ui, content: Rect) {
    let center_x = content.center().x;
    let top = content.top() + 61.0;
    paint_logo(
        ui.painter(),
        Rect::from_center_size(pos2(center_x, top + 44.0), Vec2::splat(88.0)),
    );

    ui.painter().text(
        pos2(center_x, top + 116.0),
        Align2::CENTER_CENTER,
        crate::config::APP_NAME,
        FontId::proportional(24.0),
        TEXT,
    );
    ui.painter().text(
        pos2(center_x, top + 144.0),
        Align2::CENTER_CENTER,
        APP_VERSION,
        FontId::proportional(14.0),
        DIM,
    );
    let line_y = top + 161.0;
    ui.painter().line_segment(
        [pos2(center_x - 230.0, line_y), pos2(center_x + 230.0, line_y)],
        Stroke::new(1.0, LINE),
    );

    // Only the two local actions the person asked for: no homepage, GitHub,
    // feedback, community or update links.
    let links = ["查看日志", "查看配置"];
    link_row(app, ui, center_x, line_y + 18.0, &links);
    let line2 = line_y + 49.0;
    ui.painter().line_segment(
        [pos2(center_x - 230.0, line2), pos2(center_x + 230.0, line2)],
        Stroke::new(1.0, LINE),
    );

    let intro = "pot-rust 是使用 Rust 重写的跨平台翻译与文字识别工具，支持 Windows 与 Linux。\
它保留紧凑翻译窗口、多服务并行结果、历史记录、截图识别与托盘运行，\
设置与历史保存在本机，不包含账号、更新服务器或在线社区入口。";
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(Rect::from_min_max(
            pos2(center_x - 240.0, line2 + 20.0),
            pos2(center_x + 240.0, content.bottom()),
        )),
        |ui| {
            ui.add(
                egui::Label::new(RichText::new(intro).size(13.0).color(DIM))
                    .wrap()
                    .halign(egui::Align::Center),
            );
        },
    );
}

fn link_row(app: &mut PotApp, ui: &mut Ui, center_x: f32, y: f32, labels: &[&str]) {
    let count = labels.len();
    let slot = 140.0;
    let start = center_x - slot * count as f32 * 0.5;
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::from_min_size(pos2(start + slot * i as f32, y - 4.0), vec2(slot, 28.0));
        let resp = ui.interact(r, Id::new(("neo_link", label)), Sense::click());
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::proportional(12.5),
            if resp.hovered() { TEXT } else { DIM },
        );
        if resp.clicked() {
            match *label {
                "查看日志" => {
                    crate::config::append_log("log opened from About");
                    open_path(&crate::config::log_path().display().to_string());
                }
                _ => open_folder(&crate::config::base_dir().display().to_string()),
            }
        }
    }
    let _ = app;
}

// ---------------------------------------------------------------------------
// Dialogs
// ---------------------------------------------------------------------------

fn modal(app: &mut PotApp, ui: &mut Ui, screen: Rect) {
    let add = app.neo.modal == Modal::Add;
    // A plugin dialog grows with its `needs` rows so every key field fits.
    let need_rows = app.neo.edit_needs.len() as f32;
    let mut size = if add {
        vec2(448.0, 330.0)
    } else if need_rows > 0.0 {
        vec2(448.0, 250.0 + 54.0 * need_rows)
    } else {
        vec2(448.0, 300.0)
    };
    // At 150% the logical screen is 533x400, so a fixed 448x412 dialog would
    // otherwise lose its top and bottom edges. Keep it inside the window.
    size = vec2(
        size.x.min(screen.width() - 8.0),
        size.y.min(screen.height() - 8.0),
    );
    let modal_rect = Rect::from_center_size(screen.center(), size);
    let ctx = ui.ctx().clone();

    egui::Area::new(Id::new("neo_modal"))
        .fixed_pos(screen.min)
        .order(egui::Order::Foreground)
        .show(&ctx, |ui| {
            ui.painter()
                .rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha(120));
            let _ = ui.interact(screen, Id::new("neo_modal_dim"), Sense::click());
            ui.painter().rect_filled(modal_rect, CornerRadius::same(12), Color32::from_rgb(0x30, 0x30, 0x30));

            let close = Rect::from_center_size(pos2(modal_rect.right() - 24.0, modal_rect.top() + 24.0), Vec2::splat(22.0));
            let cr = ui.interact(close, Id::new("neo_modal_close"), Sense::click());
            paint_close(ui.painter(), close, Color32::from_rgb(0x9a, 0x9a, 0x9a));

            if add {
                add_dialog(app, ui, modal_rect);
            } else {
                edit_dialog(app, ui, modal_rect);
            }
            if cr.clicked() {
                app.neo.modal = Modal::None;
            }
        });
}

fn add_dialog(app: &mut PotApp, ui: &mut Ui, rect: Rect) {
    ui.painter().text(
        pos2(rect.left() + 26.0, rect.top() + 30.0),
        Align2::LEFT_CENTER,
        if app.neo.add_plugins { "添加插件" } else { "添加服务" },
        FontId::proportional(16.0),
        TEXT,
    );
    let tab = app.neo.service_tab;
    let plugins = if app.neo.add_plugins {
        crate::plugin::installed()
            .iter()
            .filter(|p| match tab {
                1 => p.info.plugin_type == "recognize",
                2 => p.info.plugin_type == "tts",
                _ => p.info.plugin_type == "translate",
            })
            .map(|p| (p.name.clone(), p.title(), p.color(), p.badge()))
            .collect::<Vec<_>>()
    } else {
        available_services(app, tab)
            .iter()
            .map(|(k, l, c, b)| (k.to_string(), l.to_string(), *c, b.to_string()))
            .collect::<Vec<_>>()
    };

    if plugins.is_empty() {
        ui.painter().text(
            pos2(rect.left() + 26.0, rect.top() + 86.0),
            Align2::LEFT_TOP,
            "还没有可用的插件。",
            FontId::proportional(12.5),
            DIM,
        );
    }
    let mut picked: Option<String> = None;
    for (i, (key, label, color, badge)) in plugins.iter().enumerate() {
        if i > 5 {
            break;
        }
        let r = Rect::from_min_size(pos2(rect.left() + 26.0, rect.top() + 62.0 + 41.0 * i as f32), vec2(rect.width() - 52.0, 33.0));
        let resp = ui.interact(r, Id::new(("neo_add_item", i)), Sense::click());
        ui.painter().rect_filled(r, CornerRadius::same(8), if resp.hovered() { Color32::from_rgb(0x40, 0x40, 0x40) } else { Color32::from_rgb(0x3a, 0x3a, 0x3a) });
        let ir = Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(18.0));
        paint_badge(
            ui.painter(),
            ir,
            Color32::from_rgb(((color >> 16) & 0xff) as u8, ((color >> 8) & 0xff) as u8, (color & 0xff) as u8),
            badge,
        );
        ui.painter().text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(12.5), TEXT);
        if resp.clicked() {
            picked = Some(key.clone());
        }
    }
    let cancel = Rect::from_min_size(pos2(rect.right() - 80.0, rect.bottom() - 44.0), vec2(44.0, 24.0));
    let cr = ui.interact(cancel, Id::new("neo_add_cancel"), Sense::click());
    ui.painter().text(cancel.center(), Align2::CENTER_CENTER, "取消", FontId::proportional(12.0), DANGER);
    if cr.clicked() {
        app.neo.modal = Modal::None;
    }
    if let Some(key) = picked {
        if app.neo.add_plugins {
            add_service(app, &key);
        } else {
            add_service(app, &key);
        }
    }
}

fn edit_dialog(app: &mut PotApp, ui: &mut Ui, rect: Rect) {
    let key = app.neo.edit_key.clone().unwrap_or_default();
    let plugin = plugin_of(&key);
    let (raw_label, color, badge) = match &plugin {
        Some(p) => (p.title(), p.color(), p.badge()),
        None => engine::service_style(&key),
    };
    let label = if app.neo.edit_name.trim().is_empty() { raw_label } else { app.neo.edit_name.clone() };
    let ir = Rect::from_min_size(pos2(rect.left() + 24.0, rect.top() + 20.0), Vec2::splat(22.0));
    paint_badge(
        ui.painter(),
        ir,
        Color32::from_rgb(((color >> 16) & 0xff) as u8, ((color >> 8) & 0xff) as u8, (color & 0xff) as u8),
        &badge,
    );
    ui.painter().text(
        pos2(ir.right() + 10.0, ir.center().y),
        Align2::LEFT_CENTER,
        &label,
        FontId::proportional(15.0),
        TEXT,
    );

    let field_w = 214.0;
    let fx = rect.right() - 26.0 - field_w;
    let mut style = ui.style().as_ref().clone();
    style.visuals.extreme_bg_color = Color32::from_rgb(0x2a, 0x2a, 0x2a);
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x50, 0x50, 0x50));
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT.gamma_multiply(0.7));

    // 配置名称
    ui.painter().text(
        pos2(rect.left() + 26.0, rect.top() + 82.0),
        Align2::LEFT_CENTER,
        "配置名称",
        FontId::proportional(12.5),
        TEXT,
    );
    let name_rect = Rect::from_min_size(pos2(fx, rect.top() + 61.0), vec2(field_w, 42.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(name_rect), |ui| {
        ui.set_style(style.clone());
        ui.add_sized(
            name_rect.size(),
            egui::TextEdit::singleline(&mut app.neo.edit_name)
                .id_salt("neo_edit_name")
                .font(FontId::proportional(13.0))
                .margin(Margin::symmetric(12, 10)),
        );
    });

    let plugin_needs = app.neo.edit_needs.clone();
    if plugin_needs.is_empty() {
        // 自定义 URL (built-in services keep the reference dialog)
        ui.painter().text(
            pos2(rect.left() + 26.0, rect.top() + 140.0),
            Align2::LEFT_CENTER,
            "自定义 URL",
            FontId::proportional(12.5),
            TEXT,
        );
        let url_rect = Rect::from_min_size(pos2(fx, rect.top() + 119.0), vec2(field_w, 42.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(url_rect), |ui| {
            ui.set_style(style);
            ui.add_sized(
                url_rect.size(),
                egui::TextEdit::singleline(&mut app.neo.edit_url)
                    .id_salt("neo_edit_url")
                    .font(FontId::proportional(13.0))
                    .margin(Margin::symmetric(12, 10)),
            );
        });
    } else {
        // One row per entry in the plugin's info.json `needs`: API keys, app
        // ids and dropdowns. These are the same values the plugin receives as
        // options.config, so a freshly imported Baidu or DeepSeek key shows up
        // here and can be corrected.
        for (i, need) in plugin_needs.iter().enumerate() {
            let row_top = rect.top() + 128.0 + 54.0 * i as f32;
            let title = if need.display.trim().is_empty() {
                need.key.clone()
            } else {
                need.display.clone()
            };
            ui.painter().text(
                pos2(rect.left() + 26.0, row_top + 21.0),
                Align2::LEFT_CENTER,
                &title,
                FontId::proportional(12.5),
                TEXT,
            );
            let field = Rect::from_min_size(pos2(fx, row_top), vec2(field_w, 42.0));
            let mut value = app.neo.edit_values.get(&need.key).cloned().unwrap_or_default();
            let old = value.clone();
            let id = ("neo_need", need.key.clone());
            if need.kind.as_deref() == Some("select") && !need.options.is_empty() {
                let shown = need
                    .options
                    .get(&value)
                    .cloned()
                    .or_else(|| {
                        if value.is_empty() {
                            need.options.values().next().cloned()
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| value.clone());
                ui.painter().rect(
                    field,
                    CornerRadius::same(8),
                    Color32::from_rgb(0x2a, 0x2a, 0x2a),
                    Stroke::new(1.0, LINE),
                    StrokeKind::Inside,
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(field.shrink2(vec2(8.0, 8.0))), |ui| {
                    ui.set_style(style.clone());
                    ui.add_space(1.0);
                    egui::ComboBox::from_id_salt(id.clone())
                        .width(field.width() - 16.0)
                        .selected_text(RichText::new(shown).size(13.0))
                        .show_ui(ui, |ui| {
                            for (option_key, option_label) in &need.options {
                                ui.selectable_value(&mut value, option_key.clone(), option_label);
                            }
                        });
                });
            } else {
                ui.scope_builder(egui::UiBuilder::new().max_rect(field), |ui| {
                    ui.set_style(style.clone());
                    ui.add_sized(
                        field.size(),
                        egui::TextEdit::singleline(&mut value)
                            .id_salt(id.clone())
                            .font(FontId::proportional(13.0))
                            .margin(Margin::symmetric(12, 10)),
                    );
                });
            }
            if value != old {
                app.neo.edit_values.insert(need.key.clone(), value);
            }
        }
    }

    let gap = 12.0;
    let bw = (rect.width() - 52.0 - gap) / 2.0;
    let by = if plugin_needs.is_empty() {
        rect.top() + 180.0
    } else {
        rect.top() + 128.0 + 54.0 * plugin_needs.len() as f32 + 12.0
    };
    let test_rect = Rect::from_min_size(pos2(rect.left() + 26.0, by), vec2(bw, 38.0));
    let save_rect = Rect::from_min_size(pos2(rect.left() + 26.0 + bw + gap, by), vec2(bw, 38.0));
    if paint_dialog_button(ui, test_rect, "测试", BTN, TEXT) {
        let missing = plugin_needs
            .iter()
            .find(|n| {
                n.kind.as_deref() != Some("select")
                    && app
                        .neo
                        .edit_values
                        .get(&n.key)
                        .map(|v| v.trim().is_empty())
                        .unwrap_or(true)
            })
            .map(|n| {
                if n.display.trim().is_empty() { n.key.clone() } else { n.display.clone() }
            });
        match missing {
            Some(name) => app.show_toast(&format!("请先填写 {name}")),
            None => app.show_toast("配置已填写，保存后即可使用"),
        }
    }
    if paint_dialog_button(ui, save_rect, "保存", ACCENT, Color32::WHITE) {
        app.neo.names.insert(key.clone(), app.neo.edit_name.clone());
        app.neo.urls.insert(key.clone(), app.neo.edit_url.clone());
        match key.as_str() {
            "google" => app.cfg.google_url = app.neo.edit_url.clone(),
            "mymemory" => app.cfg.mymemory_url = app.neo.edit_url.clone(),
            "lingva" | "lingva_tts" => app.cfg.lingva_url = app.neo.edit_url.clone(),
            _ => {}
        }
        if let Some(folder) = app.neo.edit_plugin.clone() {
            for need in &plugin_needs {
                if let Some(value) = app.neo.edit_values.get(&need.key) {
                    // An untouched dropdown stays absent so the plugin's own
                    // default applies; a chosen value is stored as-is.
                    if need.kind.as_deref() == Some("select") && value.is_empty() {
                        continue;
                    }
                    app.cfg.set_plugin_field(&folder, &need.key, value.clone());
                }
            }
        }
        app.cfg.save();
        app.neo.modal = Modal::None;
    }
    let cancel = Rect::from_min_size(pos2(rect.right() - 80.0, rect.bottom() - 44.0), vec2(44.0, 24.0));
    let cr = ui.interact(cancel, Id::new("neo_edit_cancel"), Sense::click());
    ui.painter().text(cancel.center(), Align2::CENTER_CENTER, "取消", FontId::proportional(12.0), DANGER);
    if cr.clicked() {
        app.neo.modal = Modal::None;
    }
}

fn paint_dialog_button(ui: &mut Ui, rect: Rect, label: &str, fill: Color32, fg: Color32) -> bool {
    let resp = ui.interact(rect, Id::new(("neo_dlg_btn", label)), Sense::click());
    ui.painter().rect_filled(rect, CornerRadius::same(8), if resp.hovered() { fill.gamma_multiply(1.12) } else { fill });
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(13.0), fg);
    resp.clicked()
}
