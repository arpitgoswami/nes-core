//! Visual design tokens and the small shared building blocks of the desktop UI.
//!
//! The interface is built around a warm off-white on near-black palette with a
//! single vermilion accent. Type carries the structure: Inter for reading,
//! monospace for labels, indices and machine data.

use eframe::egui;
use egui::{
    Color32, CornerRadius, FontId, Frame, Margin, Response, RichText, Sense, Stroke, TextStyle, Ui,
    Vec2, Visuals,
};

pub const BG: Color32 = Color32::from_rgb(8, 8, 10);
pub const SIDEBAR: Color32 = Color32::from_rgb(11, 11, 14);
pub const PANEL: Color32 = Color32::from_rgb(16, 16, 20);
pub const CARD: Color32 = Color32::from_rgb(20, 20, 25);
pub const CARD_HOVER: Color32 = Color32::from_rgb(28, 28, 34);
pub const BORDER: Color32 = Color32::from_rgb(40, 40, 48);
pub const ACCENT: Color32 = Color32::from_rgb(255, 107, 61);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(122, 45, 22);
pub const TEXT: Color32 = Color32::from_rgb(242, 237, 228);
pub const MUTED: Color32 = Color32::from_rgb(141, 141, 151);
pub const FAINT: Color32 = Color32::from_rgb(92, 92, 102);
pub const ERROR: Color32 = Color32::from_rgb(255, 106, 106);
pub const OK: Color32 = Color32::from_rgb(123, 216, 143);

/// Corner radius used for cards and panels.
pub const RADIUS: CornerRadius = CornerRadius::same(14);
/// Larger radius for hero surfaces.
pub const RADIUS_LG: CornerRadius = CornerRadius::same(20);
/// Fully rounded ends for buttons and tabs.
pub const PILL: CornerRadius = CornerRadius::same(255);
/// Registers the bundled Inter typeface (SIL OFL, see `assets/fonts`).
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "inter".into(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "inter-semibold".into(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-SemiBold.ttf"
        ))),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "inter".into());
    fonts.families.insert(
        egui::FontFamily::Name("semibold".into()),
        vec!["inter-semibold".into(), "inter".into()],
    );
    ctx.set_fonts(fonts);
}

/// Bold-looking text for titles, using the semibold Inter cut.
pub fn semibold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("semibold".into()))
}

/// Monospace type for labels, indices and machine data.
pub fn mono(size: f32) -> egui::FontId {
    egui::FontId::monospace(size)
}

pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.set_theme(egui::ThemePreference::Dark);
    let mut style = (*ctx.global_style()).clone();
    let mut visuals = Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(9, 9, 12);
    visuals.faint_bg_color = CARD;
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.window_corner_radius = RADIUS;
    visuals.menu_corner_radius = RADIUS;
    visuals.hyperlink_color = ACCENT;
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = ACCENT_DIM;
    visuals.selection.stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.noninteractive.bg_fill = CARD;
    visuals.widgets.noninteractive.weak_bg_fill = CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, MUTED);
    visuals.widgets.inactive.bg_fill = CARD;
    visuals.widgets.inactive.weak_bg_fill = CARD;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.hovered.bg_fill = CARD_HOVER;
    visuals.widgets.hovered.weak_bg_fill = CARD_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT_DIM);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.hovered.expansion = 0.0;
    visuals.widgets.active.bg_fill = ACCENT_DIM;
    visuals.widgets.active.weak_bg_fill = ACCENT_DIM;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.active.expansion = 0.0;
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = CornerRadius::same(10);
    }
    visuals.widgets.open.bg_fill = CARD;
    visuals.widgets.open.weak_bg_fill = CARD;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, TEXT);
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.interact_size.y = 30.0;
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    style.spacing.window_margin = Margin::same(0);
    style.spacing.menu_margin = Margin::same(6);
    style.text_styles.insert(TextStyle::Heading, semibold(24.0));
    style
        .text_styles
        .insert(TextStyle::Body, egui::FontId::proportional(14.5));
    style
        .text_styles
        .insert(TextStyle::Button, egui::FontId::proportional(14.0));
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::monospace(13.0));
    ctx.all_styles_mut(move |target| *target = style.clone());
}

/// Primary action: a vermilion pill with dark ink text.
pub fn accent_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(
        RichText::new(text.into())
            .font(semibold(14.0))
            .color(Color32::from_rgb(18, 9, 5)),
    )
    .fill(ACCENT)
    .stroke(Stroke::NONE)
    .corner_radius(PILL)
    .min_size(Vec2::new(0.0, 38.0))
}

/// Secondary action: a translucent pill with a hairline border.
pub fn ghost_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).font(semibold(13.5)).color(TEXT))
        .fill(Color32::from_white_alpha(8))
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(PILL)
        .min_size(Vec2::new(0.0, 34.0))
}

/// Quiet text action for dense rows.
pub fn quiet_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).font(mono(11.0)).color(MUTED))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(7))
        .min_size(Vec2::new(0.0, 24.0))
}

/// The bordered card surface used across the pages.
pub fn card() -> Frame {
    Frame::default()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(RADIUS)
        .inner_margin(Margin::same(18))
}

/// Small uppercase monospace label preceded by an accent square.
pub fn eyebrow(ui: &mut Ui, text: impl Into<String>) -> Response {
    let text = text.into().to_uppercase();
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(5.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(1), ACCENT);
        ui.label(RichText::new(text).font(mono(10.0)).color(MUTED));
    })
    .response
}

/// A full-width 1px hairline in the current ui.
pub fn hairline(ui: &mut Ui) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, Color32::from_white_alpha(16));
    response
}

/// One entry in the left navigation rail.
pub fn nav_item(ui: &mut Ui, index: &str, label: &str, active: bool) -> Response {
    let height = 40.0;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(
        response.id.with("nav-hover"),
        response.hovered() && !active,
        0.12,
    );
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, CornerRadius::same(10), Color32::from_white_alpha(9));
        let bar = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 1.0, rect.center().y),
            Vec2::new(2.0, 16.0),
        );
        painter.rect_filled(bar, CornerRadius::same(1), ACCENT);
    } else if hover > 0.0 {
        painter.rect_filled(
            rect,
            CornerRadius::same(10),
            Color32::from_white_alpha((10.0 * hover) as u8),
        );
    }
    painter.text(
        egui::pos2(rect.left() + 18.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        index,
        mono(10.0),
        if active { ACCENT } else { FAINT },
    );
    painter.text(
        egui::pos2(rect.left() + 46.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        semibold(14.5),
        if active || response.hovered() {
            TEXT
        } else {
            MUTED
        },
    );
    response
}

/// The four-square NES Core mark, painted at any size.
pub fn paint_mark(painter: &egui::Painter, rect: egui::Rect) {
    let gap = (rect.width() * 0.12).max(1.0);
    let cell = (rect.width() - gap) / 2.0;
    let colors = [
        TEXT,
        ACCENT,
        Color32::from_white_alpha(70),
        Color32::from_white_alpha(200),
    ];
    for (index, color) in colors.into_iter().enumerate() {
        let x = rect.left() + (index as f32 % 2.0) * (cell + gap);
        let y = rect.top() + (index as f32 / 2.0).floor() * (cell + gap);
        painter.rect_filled(
            egui::Rect::from_min_size(egui::pos2(x, y), Vec2::splat(cell)),
            CornerRadius::same((cell * 0.16) as u8),
            color,
        );
    }
}

/// Paints the deep ink backdrop of the content area: a soft vertical gradient,
/// a low accent glow in the top right, and a faint measure grid.
pub fn paint_backdrop(painter: &egui::Painter, rect: egui::Rect) {
    paint_backdrop_tinted(painter, rect, ACCENT);
}

/// Same as [`paint_backdrop`], with the glow taking on `tint`.
pub fn paint_backdrop_tinted(painter: &egui::Painter, rect: egui::Rect, tint: Color32) {
    let top = Color32::from_rgb(14, 14, 18);
    let bottom = Color32::from_rgb(6, 6, 8);
    let mut mesh = egui::Mesh::default();
    let i = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(i, i + 1, i + 2);
    mesh.add_triangle(i, i + 2, i + 3);
    painter.add(egui::Shape::mesh(mesh));

    // Measure grid, fading out towards the bottom.
    let step = 96.0;
    let mut x = rect.left() + step;
    while x < rect.right() {
        painter.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            Stroke::new(1.0, Color32::from_white_alpha(4)),
        );
        x += step;
    }

    let center = egui::pos2(
        rect.right() - rect.width() * 0.12,
        rect.top() + rect.height() * 0.04,
    );
    for step in 0..14 {
        let radius = 90.0 + step as f32 * 34.0;
        painter.circle_filled(
            center,
            radius,
            Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), 3),
        );
    }
}
