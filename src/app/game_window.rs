//! The game window: a separate native window with the framebuffer, fullscreen
//! and the minimal `Alt+R` overlay that carries save states and cheats.

use std::time::{Duration, Instant};

use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Margin, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};

use nes_core::save_state;
use nes_core::settings::state_dir;

use super::theme::*;
use super::{truncate, NesApp, StatusMessage};

pub(super) fn viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("nes-core-game")
}

struct SlotInfo {
    usable: bool,
}

enum Action {
    TogglePause,
    Reset,
    Save(u8),
    Load(u8),
    Fullscreen(bool),
    AddCheat(String),
    ToggleCheat(usize, bool),
    Volume(f32),
}

impl NesApp {
    /// Keeps the game window alive for the current session.
    pub(super) fn show_game_window(&mut self, ctx: &egui::Context) {
        if !self.game_window {
            return;
        }
        let Some(session) = self.session.as_ref() else {
            self.game_window = false;
            return;
        };
        let title = format!("{} — NES Core", session.title);
        let id = viewport_id();
        let builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([900.0, 820.0])
            .with_min_inner_size([420.0, 320.0]);
        ctx.show_viewport_immediate(id, builder, |ui, _class| {
            self.draw_game_window(ui);
        });
    }

    fn draw_game_window(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.painter().rect_filled(
            ui.max_rect(),
            CornerRadius::ZERO,
            Color32::from_rgb(3, 3, 5),
        );

        if ui.input(|i| i.viewport().close_requested()) {
            self.close_game_window();
            return;
        }

        let fullscreen = self.settings.fullscreen;
        let pixel_aspect = self.settings.pixel_aspect;
        let integer_scaling = self.settings.integer_scaling;
        let show_fps = self.settings.show_fps;

        {
            let Some(session) = self.session.as_mut() else {
                return;
            };
            let pad = if fullscreen { 0.0 } else { 12.0 };
            let area = ui.max_rect().shrink(pad);

            let ratio = if pixel_aspect {
                256.0 / 240.0 * (8.0 / 7.0)
            } else {
                256.0 / 240.0
            };
            let mut width = area.width();
            let mut height = width / ratio;
            if height > area.height() {
                height = area.height();
                width = height * ratio;
            }
            if integer_scaling {
                let base = if pixel_aspect {
                    256.0 * 8.0 / 7.0
                } else {
                    256.0
                };
                let mut scale = (width / base).floor().max(1.0);
                while 240.0 * scale > area.height() && scale > 1.0 {
                    scale -= 1.0;
                }
                height = 240.0 * scale;
                width = base * scale;
            }

            let stage = egui::Rect::from_center_size(area.center(), Vec2::new(width, height));

            let image = egui::ColorImage::from_rgba_unmultiplied(
                [256, 240],
                session.emulator.framebuffer(),
            );
            match session.texture.as_mut() {
                Some(texture) => texture.set(image, egui::TextureOptions::NEAREST),
                None => {
                    session.texture = Some(ui.ctx().load_texture(
                        "nes-framebuffer",
                        image,
                        egui::TextureOptions::NEAREST,
                    ));
                }
            }

            if let Some(texture) = session.texture.as_ref() {
                ui.painter().image(
                    texture.id(),
                    stage,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }

            if session.paused {
                ui.painter().rect_filled(
                    stage,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(3, 3, 5, 165),
                );
                ui.painter().text(
                    stage.center(),
                    Align2::CENTER_CENTER,
                    "PAUSED",
                    semibold(20.0),
                    Color32::from_white_alpha(210),
                );
                ui.painter().text(
                    stage.center() + Vec2::new(0.0, 28.0),
                    Align2::CENTER_CENTER,
                    "Alt+R  ·  resume",
                    mono(10.0),
                    Color32::from_white_alpha(120),
                );
            }

            if show_fps && !session.paused {
                ui.painter().text(
                    stage.right_top() + Vec2::new(-10.0, 10.0),
                    Align2::RIGHT_TOP,
                    format!("{:.0} FPS", session.fps),
                    mono(9.0),
                    Color32::from_white_alpha(84),
                );
            }
        }

        if self.overlay_open {
            self.draw_overlay(ui);
        } else if !fullscreen && self.game_opened_at.elapsed() < Duration::from_secs(5) {
            draw_hint(ui);
        }

        self.draw_game_toast(ui);

        if let Some(session) = self.session.as_ref().filter(|session| !session.paused) {
            let wait = session.next_wake.clamp(0.0005, 0.017);
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
        }
    }

    fn draw_overlay(&mut self, ui: &mut egui::Ui) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let title = session.title.clone();
        let mapper = session.mapper.to_uppercase();
        let paused = session.paused;
        let fps = session.fps;
        let rom_id = session.emulator.rom_id;

        let slots: Vec<Option<SlotInfo>> = (0..10u8).map(|slot| slot_info(rom_id, slot)).collect();
        let key = rom_id.to_string();
        let cheats = self.settings.cheats.get(&key).cloned().unwrap_or_default();
        let volume = if self.settings.muted {
            0.0
        } else {
            self.settings.volume
        };
        let selected = self.selected_slot;

        let ctx = ui.ctx().clone();
        let mut quick = std::mem::take(&mut self.quick_cheat);
        let mut typing = false;
        let mut actions: Vec<Action> = Vec::new();

        egui::Area::new(egui::Id::NULL.with("game-overlay"))
            .anchor(Align2::LEFT_TOP, Vec2::new(14.0, 14.0))
            .order(egui::Order::Foreground)
            .show(&ctx, |ui| {
                let view = OverlayView {
                    title: &title,
                    mapper: &mapper,
                    fps,
                    paused,
                    fullscreen: self.settings.fullscreen,
                    slots: &slots,
                    selected,
                    cheats: &cheats,
                    volume,
                };
                draw_panel(ui, &view, &mut quick, &mut typing, &mut actions);
            });

        self.quick_cheat = quick;
        self.overlay_typing = typing;

        for action in actions {
            match action {
                Action::TogglePause => {
                    if let Some(session) = self.session.as_mut() {
                        session.paused = !session.paused;
                        session.accumulator = 0.0;
                    }
                }
                Action::Reset => self.reset_console(),
                Action::Save(slot) => {
                    self.selected_slot = slot;
                    self.save_slot(slot);
                }
                Action::Load(slot) => {
                    self.selected_slot = slot;
                    self.load_slot(slot);
                }
                Action::Fullscreen(value) => {
                    let ctx = ctx.clone();
                    self.set_game_fullscreen(&ctx, value);
                }
                Action::AddCheat(code) => match self.add_cheat(String::new(), code) {
                    Ok(()) => self.quick_cheat.clear(),
                    Err(message) => {
                        self.status = Some(StatusMessage {
                            text: message,
                            error: true,
                            shown_at: Instant::now(),
                        });
                    }
                },
                Action::ToggleCheat(index, enabled) => {
                    if let Some(list) = self.settings.cheats.get_mut(&key) {
                        if let Some(cheat) = list.get_mut(index) {
                            cheat.enabled = enabled;
                        }
                    }
                    self.settings_dirty = true;
                    self.apply_cheats();
                }
                Action::Volume(value) => {
                    self.settings.volume = value;
                    self.settings.muted = false;
                    self.settings_dirty = true;
                    if let Some(session) = self.session.as_mut() {
                        session.emulator.set_volume(value);
                    }
                }
            }
        }
    }

    fn draw_game_toast(&mut self, ui: &mut egui::Ui) {
        let Some(status) = self.status.as_ref() else {
            return;
        };
        if status.shown_at.elapsed() > Duration::from_secs(6) {
            return;
        }
        let color = if status.error { ERROR } else { OK };
        let text = status.text.clone();
        let ctx = ui.ctx().clone();
        egui::Area::new(egui::Id::unique("game-toast"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -22.0))
            .order(egui::Order::Foreground)
            .show(&ctx, |ui| {
                egui::Frame::default()
                    .fill(Color32::from_rgba_unmultiplied(13, 13, 17, 235))
                    .stroke(Stroke::new(1.0, color))
                    .corner_radius(PILL)
                    .inner_margin(Margin::symmetric(16, 9))
                    .show(ui, |ui| {
                        ui.label(RichText::new(text).size(12.0).color(TEXT));
                    });
            });
        ctx.request_repaint_after(Duration::from_millis(500));
    }
}

// ---------------------------------------------------------------------------
// The overlay panel. Every size, colour and position below was measured from
// the reference design, so the panel is drawn at absolute coordinates inside a
// fixed-width canvas. Only the cheat list grows with its contents.
// ---------------------------------------------------------------------------

const PANEL_W: f32 = 380.0;
/// Left edge of the content, inside the 1px border and 22px padding.
const PAD: f32 = 23.0;
const CONTENT_W: f32 = 334.0;
/// Height of the panel when exactly one cheat is listed.
const BASE_HEIGHT: f32 = 766.0;
const CHEAT_ROW: f32 = 16.0;
const CHEAT_GAP: f32 = 8.0;
const MAX_CHEAT_ROWS: usize = 8;

const fn grey(value: u8) -> Color32 {
    Color32::from_rgb(value, value, value)
}
const OV_BG: Color32 = grey(0x08);
const OV_LINE: Color32 = grey(0x1e);
const OV_FILL: Color32 = grey(0x10);
const OV_FILL_HOVER: Color32 = grey(0x17);
const OV_INPUT: Color32 = grey(0x0c);
const OV_EDGE: Color32 = grey(0x2c);
const OV_EDGE_HOVER: Color32 = grey(0x4a);
const OV_WHITE: Color32 = grey(0xef);
const OV_GREY: Color32 = grey(0x8a);
const OV_DIM: Color32 = grey(0x5a);
const OV_OFF: Color32 = grey(0x44);
const OV_TRACK: Color32 = grey(0x26);
const OV_THUMB: Color32 = grey(0x9a);
const OV_ORANGE: Color32 = Color32::from_rgb(0xff, 0x55, 0x00);
const OV_ORANGE_HOVER: Color32 = Color32::from_rgb(0xff, 0x6a, 0x1f);
const OV_ORANGE_DIM: Color32 = Color32::from_rgb(0x26, 0x11, 0x07);
/// The slider turns red while it is hovered or being dragged.
const OV_RED: Color32 = Color32::from_rgb(0xff, 0x3b, 0x30);

struct OverlayView<'a> {
    title: &'a str,
    mapper: &'a str,
    fps: f32,
    paused: bool,
    fullscreen: bool,
    slots: &'a [Option<SlotInfo>],
    selected: u8,
    cheats: &'a [nes_core::cheats::Cheat],
    volume: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SlotLook {
    Selected,
    Normal,
    Disabled,
}

/// Draws `text` one character at a time with `spacing` extra pixels between
/// characters. `anchor` picks which point of the text sits at `pos`.
fn spaced_text(
    painter: &egui::Painter,
    pos: Pos2,
    anchor: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    spacing: f32,
) {
    let widths: Vec<f32> = text
        .chars()
        .map(|c| {
            painter
                .layout_no_wrap(c.to_string(), font.clone(), color)
                .size()
                .x
        })
        .collect();
    let count = widths.len().max(1) as f32;
    let total = widths.iter().sum::<f32>() + spacing * (count - 1.0);
    let mut x = match anchor.x() {
        Align::Min => pos.x,
        Align::Center => pos.x - total / 2.0,
        Align::Max => pos.x - total,
    };
    for (c, width) in text.chars().zip(widths) {
        painter.text(
            Pos2::new(x, pos.y),
            Align2::LEFT_CENTER,
            c,
            font.clone(),
            color,
        );
        x += width + spacing;
    }
}

/// Spacing that makes `text` exactly `target` pixels wide in `font`.
fn spacing_for(painter: &egui::Painter, text: &str, font: &FontId, target: f32) -> f32 {
    let natural: f32 = text
        .chars()
        .map(|c| {
            painter
                .layout_no_wrap(c.to_string(), font.clone(), Color32::WHITE)
                .size()
                .x
        })
        .sum();
    let gaps = (text.chars().count().max(2) - 1) as f32;
    (target - natural) / gaps
}

/// A small caps section label such as `SAVE STATE`.
fn section_label(painter: &egui::Painter, origin: Pos2, y: f32, text: &str) {
    spaced_text(
        painter,
        origin + Vec2::new(PAD, y),
        Align2::LEFT_CENTER,
        text,
        mono(11.0),
        OV_GREY,
        0.9,
    );
}

fn divider(painter: &egui::Painter, origin: Pos2, y: f32) {
    painter.rect_filled(
        Rect::from_min_size(origin + Vec2::new(1.0, y), Vec2::new(PANEL_W - 2.0, 1.0)),
        CornerRadius::ZERO,
        OV_LINE,
    );
}

fn pointer(ui: &egui::Ui, response: &egui::Response) {
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

/// A plain dark button with a letter-spaced caption.
fn plain_button(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    id: &str,
    label: &str,
    font: FontId,
    spacing: f32,
) -> bool {
    let response = ui.interact(
        rect,
        egui::Id::NULL.with(("overlay-button", id)),
        Sense::click(),
    );
    pointer(ui, &response);
    let hovered = response.hovered();
    let fill = if response.is_pointer_button_down_on() {
        grey(0x1d)
    } else if hovered {
        OV_FILL_HOVER
    } else {
        OV_FILL
    };
    painter.rect_filled(rect, CornerRadius::ZERO, fill);
    painter.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, if hovered { OV_EDGE_HOVER } else { OV_EDGE }),
        egui::StrokeKind::Inside,
    );
    spaced_text(
        painter,
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        if hovered { OV_WHITE } else { OV_GREY },
        spacing,
    );
    response.clicked()
}

/// One numbered save slot.
fn slot_cell(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    id: &str,
    slot: u8,
    look: SlotLook,
) -> bool {
    let enabled = look != SlotLook::Disabled;
    let response = ui.interact(
        rect,
        egui::Id::NULL.with(("overlay-slot", id)),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled {
        pointer(ui, &response);
    }
    let hovered = response.hovered() && enabled;
    let (fill, edge, text) = match look {
        SlotLook::Selected => (
            if hovered {
                grey(0x33).linear_multiply(0.0)
            } else {
                OV_ORANGE_DIM
            },
            OV_ORANGE,
            OV_WHITE,
        ),
        SlotLook::Normal => (
            if hovered { OV_FILL_HOVER } else { OV_FILL },
            if hovered { OV_EDGE_HOVER } else { OV_EDGE },
            if hovered { OV_WHITE } else { OV_GREY },
        ),
        SlotLook::Disabled => (OV_FILL, OV_EDGE, OV_OFF),
    };
    let fill = if look == SlotLook::Selected && hovered {
        Color32::from_rgb(0x34, 0x16, 0x08)
    } else {
        fill
    };
    painter.rect_filled(rect, CornerRadius::ZERO, fill);
    painter.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(
            1.0,
            if look == SlotLook::Disabled {
                OV_LINE
            } else {
                edge
            },
        ),
        egui::StrokeKind::Inside,
    );
    let label = format!("{}", slot + 1);
    // A second pass half a pixel to the right gives the digits their weight.
    for dx in [0.0, 0.5] {
        spaced_text(
            painter,
            rect.center() + Vec2::new(dx, 0.0),
            Align2::CENTER_CENTER,
            &label,
            mono(12.0),
            text,
            0.0,
        );
    }
    response.clicked() && enabled
}

/// The five-by-two grid of slots starting at `top`.
fn slot_grid(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    origin: Pos2,
    top: f32,
    group: &str,
    look: impl Fn(u8) -> SlotLook,
) -> Option<u8> {
    let mut clicked = None;
    for slot in 0..10u8 {
        let (column, row) = (f32::from(slot % 5), f32::from(slot / 5));
        let left = (PAD + column * 68.5).round();
        let right = (PAD + column * 68.5 + 60.4).round();
        let y = top + row * 42.0;
        let rect = Rect::from_min_max(
            origin + Vec2::new(left, y),
            origin + Vec2::new(right, y + 34.0),
        );
        if slot_cell(
            ui,
            painter,
            rect,
            &format!("{group}{slot}"),
            slot,
            look(slot),
        ) {
            clicked = Some(slot);
        }
    }
    clicked
}

/// Height of the cheat list for `count` cheats (at least one row is reserved
/// and the list scrolls beyond [`MAX_CHEAT_ROWS`]).
fn cheat_list_height(count: usize) -> f32 {
    let rows = count.clamp(1, MAX_CHEAT_ROWS) as f32;
    rows * CHEAT_ROW + (rows - 1.0) * CHEAT_GAP
}

/// Volume for a pointer at `x` on a slider track starting at `left`; the
/// thumb is 10px wide, so its centre travels `CONTENT_W - 10` pixels.
fn volume_at(x: f32, left: f32) -> f32 {
    ((x - left - 5.0) / (CONTENT_W - 10.0)).clamp(0.0, 1.0)
}

fn draw_panel(
    ui: &mut egui::Ui,
    view: &OverlayView<'_>,
    quick: &mut String,
    typing: &mut bool,
    actions: &mut Vec<Action>,
) {
    let list_height = cheat_list_height(view.cheats.len());
    // Everything below the cheat list moves down by this much.
    let shift = list_height - CHEAT_ROW;
    let height = BASE_HEIGHT + shift;

    let (panel, _) = ui.allocate_exact_size(Vec2::new(PANEL_W, height), Sense::hover());
    let painter = ui.painter_at(panel);
    painter.rect_filled(panel, CornerRadius::ZERO, OV_BG);
    painter.rect_stroke(
        panel,
        CornerRadius::ZERO,
        Stroke::new(1.0, OV_LINE),
        egui::StrokeKind::Inside,
    );
    let origin = panel.min;
    let at = |x: f32, y: f32| origin + Vec2::new(x, y);
    let content = |y: f32, h: f32| Rect::from_min_size(at(PAD, y), Vec2::new(CONTENT_W, h));

    // Header: game name, then mapper and frame rate.
    painter.text(
        at(PAD, 22.0),
        Align2::LEFT_TOP,
        truncate(view.title, 30),
        semibold(17.0),
        OV_WHITE,
    );
    spaced_text(
        &painter,
        at(PAD, 56.0),
        Align2::LEFT_CENTER,
        &format!("{} · {:.0} FPS", view.mapper, view.fps),
        mono(11.0),
        OV_GREY,
        0.9,
    );

    // Fullscreen.
    let full = content(81.0, 40.0);
    let response = ui.interact(
        full,
        egui::Id::NULL.with("overlay-fullscreen"),
        Sense::click(),
    );
    pointer(ui, &response);
    painter.rect_filled(
        full,
        CornerRadius::ZERO,
        if response.hovered() {
            OV_ORANGE_HOVER
        } else {
            OV_ORANGE
        },
    );
    let big = semibold(13.0);
    let big_spacing = spacing_for(&painter, "FULLSCREEN", &big, 92.0);
    spaced_text(
        &painter,
        full.center(),
        Align2::CENTER_CENTER,
        "FULLSCREEN",
        big,
        OV_BG,
        big_spacing,
    );
    if response.clicked() {
        actions.push(Action::Fullscreen(!view.fullscreen));
    }

    // Pause and reset.
    let small = semibold(12.0);
    let small_spacing = spacing_for(&painter, "PAUSE", &small, 41.0);
    let pause = Rect::from_min_size(at(PAD, 129.0), Vec2::new(163.0, 36.0));
    let reset = Rect::from_min_size(at(PAD + 171.0, 129.0), Vec2::new(163.0, 36.0));
    let pause_label = if view.paused { "RESUME" } else { "PAUSE" };
    if plain_button(
        ui,
        &painter,
        pause,
        "pause",
        pause_label,
        small.clone(),
        small_spacing,
    ) {
        actions.push(Action::TogglePause);
    }
    if plain_button(ui, &painter, reset, "reset", "RESET", small, small_spacing) {
        actions.push(Action::Reset);
    }

    divider(&painter, origin, 187.0);

    // Save states.
    section_label(&painter, origin, 214.0, "SAVE STATE");
    if let Some(slot) = slot_grid(ui, &painter, origin, 231.0, "save", |slot| {
        if slot == view.selected {
            SlotLook::Selected
        } else {
            SlotLook::Normal
        }
    }) {
        actions.push(Action::Save(slot));
    }
    section_label(&painter, origin, 332.0, "LOAD");
    if let Some(slot) = slot_grid(ui, &painter, origin, 348.0, "load", |slot| {
        let usable = view
            .slots
            .get(usize::from(slot))
            .and_then(|info| info.as_ref())
            .map(|info| info.usable)
            .unwrap_or(false);
        match (usable, slot == view.selected) {
            (false, _) => SlotLook::Disabled,
            (true, true) => SlotLook::Selected,
            (true, false) => SlotLook::Normal,
        }
    }) {
        actions.push(Action::Load(slot));
    }

    divider(&painter, origin, 444.0);

    // Cheats.
    section_label(&painter, origin, 472.0, "CHEATS");
    let list = content(488.0, list_height);
    if view.cheats.is_empty() {
        painter.text(
            list.left_center(),
            Align2::LEFT_CENTER,
            "NONE",
            mono(12.5),
            OV_DIM,
        );
    } else {
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("overlay-cheats")
                .max_height(list_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = CHEAT_GAP;
                    for (index, cheat) in view.cheats.iter().enumerate() {
                        let (row, response) = ui.allocate_exact_size(
                            Vec2::new(CONTENT_W - 12.0, CHEAT_ROW),
                            Sense::click(),
                        );
                        pointer(ui, &response);
                        let painter = ui.painter();
                        let boxed = Rect::from_min_size(row.min, Vec2::splat(CHEAT_ROW));
                        painter.rect_filled(
                            boxed,
                            CornerRadius::ZERO,
                            if cheat.enabled {
                                OV_ORANGE_DIM
                            } else {
                                OV_FILL
                            },
                        );
                        painter.rect_stroke(
                            boxed,
                            CornerRadius::ZERO,
                            Stroke::new(
                                1.0,
                                if cheat.enabled {
                                    OV_ORANGE
                                } else if response.hovered() {
                                    OV_EDGE_HOVER
                                } else {
                                    OV_EDGE
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        if cheat.enabled {
                            let o = boxed.min;
                            painter.add(egui::Shape::line(
                                vec![
                                    o + Vec2::new(4.0, 8.5),
                                    o + Vec2::new(7.0, 11.5),
                                    o + Vec2::new(12.0, 4.5),
                                ],
                                Stroke::new(2.0, OV_ORANGE),
                            ));
                        }
                        painter.text(
                            Pos2::new(row.min.x + 33.0, row.center().y),
                            Align2::LEFT_CENTER,
                            truncate(&cheat.name, 36),
                            mono(12.5),
                            if cheat.enabled { OV_WHITE } else { OV_GREY },
                        );
                        if response.clicked() {
                            actions.push(Action::ToggleCheat(index, !cheat.enabled));
                        }
                    }
                });
        });
    }

    // Quick-add field.
    let input_top = 488.0 + list_height + 10.0;
    let input = Rect::from_min_size(at(PAD, input_top), Vec2::new(270.0, 34.0));
    let add = Rect::from_min_size(at(PAD + 278.0, input_top), Vec2::new(56.0, 34.0));
    let input_id = egui::Id::NULL.with("overlay-cheat-input");
    let focused = ui.memory(|memory| memory.has_focus(input_id));
    painter.rect_filled(input, CornerRadius::ZERO, OV_INPUT);
    painter.rect_stroke(
        input,
        CornerRadius::ZERO,
        Stroke::new(1.0, if focused { OV_ORANGE } else { OV_EDGE }),
        egui::StrokeKind::Inside,
    );
    let edit_rect = Rect::from_center_size(input.center(), Vec2::new(input.width() - 26.0, 16.0));
    let edit = egui::TextEdit::singleline(quick)
        .id(input_id)
        .frame(egui::Frame::NONE)
        .margin(Margin::ZERO)
        .font(mono(11.0))
        .text_color(OV_WHITE)
        .hint_text(
            RichText::new("SXIOPO or 007…")
                .font(mono(11.0))
                .color(OV_DIM),
        )
        .desired_width(edit_rect.width());
    let response = ui.put(edit_rect, edit);
    *typing = response.has_focus();
    let entered = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let tiny = semibold(11.0);
    let tiny_spacing = spacing_for(&painter, "ADD", &tiny, 20.0);
    let pressed = plain_button(ui, &painter, add, "add", "ADD", tiny, tiny_spacing);
    if (pressed || entered) && !quick.trim().is_empty() {
        actions.push(Action::AddCheat(quick.clone()));
    }

    // Audio.
    let shift_y = |y: f32| y + shift;
    divider(&painter, origin, shift_y(568.0));
    section_label(&painter, origin, shift_y(596.0), "AUDIO");
    let track = Rect::from_min_size(at(PAD, shift_y(613.0)), Vec2::new(CONTENT_W, 18.0));
    let response = ui.interact(
        track,
        egui::Id::NULL.with("overlay-volume"),
        Sense::click_and_drag(),
    );
    pointer(ui, &response);
    let mut volume = view.volume;
    if response.dragged() || response.clicked() || response.is_pointer_button_down_on() {
        if let Some(pointer_pos) = response.interact_pointer_pos() {
            volume = volume_at(pointer_pos.x, track.left());
        }
    }
    let active = response.hovered() || response.dragged();
    let thumb_x = track.left() + volume * (CONTENT_W - 10.0);
    let line = Rect::from_min_size(
        Pos2::new(track.left(), track.center().y - 1.5),
        Vec2::new(CONTENT_W, 3.0),
    );
    painter.rect_filled(line, CornerRadius::ZERO, OV_TRACK);
    let colour = if active { OV_RED } else { OV_THUMB };
    painter.rect_filled(
        Rect::from_min_max(line.min, Pos2::new(thumb_x + 5.0, line.max.y)),
        CornerRadius::ZERO,
        if active { OV_RED } else { OV_DIM },
    );
    painter.rect_filled(
        Rect::from_min_size(Pos2::new(thumb_x, track.top()), Vec2::new(10.0, 18.0)),
        CornerRadius::ZERO,
        colour,
    );
    if (volume - view.volume).abs() > f32::EPSILON {
        actions.push(Action::Volume(volume));
    }

    divider(&painter, origin, shift_y(651.0));

    // Hotkeys, two columns.
    let hot = mono(11.0);
    let keys = [
        ("Alt+R", "close", 0.0, 678.0),
        ("F5", "save", 175.0, 678.0),
        ("F8", "load", 0.0, 699.0),
        ("Space", "pause", 175.0, 699.0),
    ];
    for (key, action, dx, y) in keys {
        let start = at(PAD + dx, shift_y(y));
        let advance = painter
            .layout_no_wrap("M".into(), hot.clone(), OV_GREY)
            .size()
            .x;
        painter.text(start, Align2::LEFT_CENTER, key, hot.clone(), OV_GREY);
        painter.text(
            start + Vec2::new(advance * (key.chars().count() as f32 + 1.0), 0.0),
            Align2::LEFT_CENTER,
            action,
            hot.clone(),
            OV_DIM,
        );
    }

    painter.rect_filled(
        Rect::from_min_size(at(PAD, shift_y(720.0)), Vec2::new(CONTENT_W, 1.0)),
        CornerRadius::ZERO,
        OV_LINE,
    );
    spaced_text(
        &painter,
        at(PAD, shift_y(741.0)),
        Align2::LEFT_CENTER,
        &format!("NES CORE v{}", super::VERSION),
        mono(11.0),
        OV_DIM,
        0.6,
    );
}

fn slot_info(rom_id: u64, slot: u8) -> Option<SlotInfo> {
    let dir = state_dir()?;
    let path = dir
        .join(format!("{rom_id:016x}"))
        .join(format!("slot-{slot}.json"));
    if !path.is_file() {
        return None;
    }
    let meta = save_state::read_meta(&path).ok()?;
    Some(SlotInfo {
        usable: meta.version == save_state::SAVE_STATE_VERSION,
    })
}

fn draw_hint(ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    egui::Area::new(egui::Id::unique("game-hint"))
        .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -22.0))
        .order(egui::Order::Foreground)
        .show(&ctx, |ui| {
            egui::Frame::default()
                .fill(Color32::from_rgba_unmultiplied(12, 12, 16, 210))
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(PILL)
                .inner_margin(Margin::symmetric(16, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(RichText::new("ALT + R").font(mono(9.5)).color(ACCENT));
                        ui.label(
                            RichText::new("save states, cheats and controls")
                                .font(mono(9.5))
                                .color(MUTED),
                        );
                    });
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_keeps_the_reference_height_with_one_cheat() {
        let height = BASE_HEIGHT + cheat_list_height(1) - CHEAT_ROW;
        assert_eq!(height, 766.0);
    }

    #[test]
    fn each_extra_cheat_adds_one_row() {
        assert_eq!(cheat_list_height(2) - cheat_list_height(1), 24.0);
        assert_eq!(cheat_list_height(0), cheat_list_height(1));
    }

    #[test]
    fn long_cheat_lists_scroll_instead_of_growing() {
        assert_eq!(cheat_list_height(8), cheat_list_height(40));
    }

    #[test]
    fn slider_covers_the_whole_range() {
        assert_eq!(volume_at(0.0, 23.0), 0.0);
        assert_eq!(volume_at(500.0, 23.0), 1.0);
        let middle = volume_at(23.0 + 5.0 + 162.0, 23.0);
        assert!((middle - 0.5).abs() < 0.001);
    }

    #[test]
    fn slot_grid_columns_span_the_content_width() {
        let first = PAD.round();
        let last_right = (PAD + 4.0 * 68.5 + 60.4).round();
        assert_eq!(first, 23.0);
        assert_eq!(last_right, PAD + CONTENT_W);
    }
}
