//! The game window: a separate native window with the framebuffer, fullscreen
//! and the minimal `Alt+R` overlay that carries save states and cheats.

use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Align, Align2, Color32, CornerRadius, Layout, Margin, RichText, Sense, Stroke, Vec2};

use nes_core::save_state;
use nes_core::settings::state_dir;

use super::theme::*;
use super::{truncate, NesApp, StatusMessage};

pub(super) fn viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("nes-core-game")
}

struct SlotInfo {
    frame: u64,
    usable: bool,
}

enum Action {
    TogglePause,
    Reset,
    Save(u8),
    Load(u8),
    Fullscreen(bool),
    Close,
    AddCheat(String),
    ToggleCheat(usize, bool),
    Muted(bool),
    Volume(f32),
    Fast(bool),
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
            .with_inner_size([900.0, 780.0])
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
        let fast = session.fast_forward;
        let fps = session.fps;
        let rom_id = session.emulator.rom_id;

        let slots: Vec<Option<SlotInfo>> = (0..10u8).map(|slot| slot_info(rom_id, slot)).collect();
        let key = rom_id.to_string();
        let cheats = self.settings.cheats.get(&key).cloned().unwrap_or_default();
        let muted = self.settings.muted;
        let volume = self.settings.volume;
        let fullscreen = self.settings.fullscreen;

        let max_width = (ui.max_rect().width() - 28.0).clamp(320.0, 1020.0);
        let ctx = ui.ctx().clone();
        let mut quick = std::mem::take(&mut self.quick_cheat);
        let mut mute_local = muted;
        let mut volume_local = volume;
        let mut fast_local = fast;
        let mut actions: Vec<Action> = Vec::new();

        egui::Area::new(egui::Id::unique("game-overlay"))
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 14.0))
            .order(egui::Order::Foreground)
            .show(&ctx, |ui| {
                ui.set_width(max_width);
                egui::Frame::default()
                    .fill(Color32::from_rgba_unmultiplied(12, 12, 16, 247))
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(RADIUS_LG)
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        // Header: title, state, and the transport controls.
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(truncate(&title, 44))
                                        .font(semibold(16.0))
                                        .color(TEXT),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {:.0} FPS · {}",
                                        mapper,
                                        fps,
                                        if paused { "PAUSED" } else { "RUNNING" }
                                    ))
                                    .font(mono(9.0))
                                    .color(if paused { ACCENT } else { MUTED }),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.add(quiet_button("Close")).clicked() {
                                    actions.push(Action::Close);
                                }
                                if ui
                                    .add(quiet_button(if fullscreen {
                                        "Windowed"
                                    } else {
                                        "Fullscreen"
                                    }))
                                    .clicked()
                                {
                                    actions.push(Action::Fullscreen(!fullscreen));
                                }
                                if ui.add(quiet_button("Reset")).clicked() {
                                    actions.push(Action::Reset);
                                }
                                if ui
                                    .add(accent_button(if paused { "Resume" } else { "Pause" }))
                                    .clicked()
                                {
                                    actions.push(Action::TogglePause);
                                }
                            });
                        });

                        ui.add_space(12.0);
                        hairline(ui);
                        ui.add_space(10.0);

                        // Save states: a row to write, a row to restore.
                        ui.horizontal(|ui| {
                            row_label(ui, "SAVE STATE", 86.0);
                            for slot in 0..10u8 {
                                if slot_chip(ui, slot, slots[usize::from(slot)].is_some(), true)
                                    .on_hover_text(format!("Save to slot {}", slot + 1))
                                    .clicked()
                                {
                                    actions.push(Action::Save(slot));
                                }
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            row_label(ui, "LOAD", 86.0);
                            let mut any = false;
                            for slot in 0..10u8 {
                                let info = slots[usize::from(slot)].as_ref();
                                let usable = info.map(|info| info.usable).unwrap_or(false);
                                any |= usable;
                                let response = slot_chip(ui, slot, usable, usable);
                                let response = if let (Some(info), true) = (info, usable) {
                                    response.on_hover_text(format!(
                                        "Load slot {} · frame {}",
                                        slot + 1,
                                        info.frame
                                    ))
                                } else {
                                    response
                                };
                                if response.clicked() && usable {
                                    actions.push(Action::Load(slot));
                                }
                            }
                            if !any {
                                ui.label(
                                    RichText::new("no saved states yet")
                                        .font(mono(9.0))
                                        .color(FAINT),
                                );
                            }
                        });

                        ui.add_space(12.0);
                        hairline(ui);
                        ui.add_space(10.0);

                        // Cheats for this ROM.
                        ui.horizontal(|ui| {
                            row_label(ui, "CHEATS", 86.0);
                            if cheats.is_empty() {
                                ui.label(
                                    RichText::new("none")
                                        .font(mono(9.5))
                                        .color(FAINT),
                                );
                            }
                            for (index, cheat) in cheats.iter().take(3).enumerate() {
                                let mut enabled = cheat.enabled;
                                if ui
                                    .checkbox(
                                        &mut enabled,
                                        RichText::new(truncate(&cheat.name, 22)).size(12.5),
                                    )
                                    .changed()
                                {
                                    actions.push(Action::ToggleCheat(index, enabled));
                                }
                            }
                            if cheats.len() > 3 {
                                ui.label(
                                    RichText::new(format!("+{} more", cheats.len() - 3))
                                        .font(mono(9.0))
                                        .color(FAINT),
                                );
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.add(quiet_button("Add")).clicked() && !quick.trim().is_empty() {
                                    actions.push(Action::AddCheat(quick.clone()));
                                }
                                ui.add(
                                    egui::TextEdit::singleline(&mut quick)
                                        .hint_text("SXIOPO or 0075:09")
                                        .desired_width(150.0),
                                );
                            });
                        });

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            row_label(ui, "AUDIO", 86.0);
                            if ui
                                .add(
                                    egui::Slider::new(&mut volume_local, 0.0..=1.0)
                                        .show_value(false)
                                        .text("volume"),
                                )
                                .changed()
                            {
                                actions.push(Action::Volume(volume_local));
                            }
                            if ui.checkbox(&mut mute_local, "Mute").changed() {
                                actions.push(Action::Muted(mute_local));
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.checkbox(&mut fast_local, "Fast forward").changed() {
                                    actions.push(Action::Fast(fast_local));
                                }
                            });
                        });

                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(
                                "Alt+R close   ·   F5 save   ·   F8 load   ·   F11 fullscreen   ·   Space pause",
                            )
                            .font(mono(8.5))
                            .color(FAINT),
                        );
                    });
            });

        self.quick_cheat = quick;

        for action in actions {
            match action {
                Action::TogglePause => {
                    if let Some(session) = self.session.as_mut() {
                        session.paused = !session.paused;
                        session.accumulator = 0.0;
                    }
                }
                Action::Reset => self.reset_console(),
                Action::Save(slot) => self.save_slot(slot),
                Action::Load(slot) => self.load_slot(slot),
                Action::Fullscreen(value) => self.set_game_fullscreen(&ctx, value),
                Action::Close => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    self.close_game_window();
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
                Action::Muted(value) => {
                    self.settings.muted = value;
                    self.settings_dirty = true;
                    self.audio.clear();
                }
                Action::Volume(value) => {
                    self.settings.volume = value;
                    self.settings_dirty = true;
                    if let Some(session) = self.session.as_mut() {
                        session.emulator.set_volume(value);
                    }
                }
                Action::Fast(value) => {
                    if let Some(session) = self.session.as_mut() {
                        session.fast_forward = value;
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

fn row_label(ui: &mut egui::Ui, text: &str, width: f32) {
    ui.allocate_ui_with_layout(
        Vec2::new(width, 24.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(RichText::new(text).font(mono(9.0)).color(FAINT));
        },
    );
}

/// One square slot chip. `enabled` false renders it as unavailable.
fn slot_chip(ui: &mut egui::Ui, slot: u8, filled: bool, enabled: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(30.0, 26.0), Sense::click());
    let usable = enabled;
    let hovered = response.hovered() && usable;
    let painter = ui.painter();
    let fill = if filled {
        ACCENT.gamma_multiply(if hovered { 0.34 } else { 0.22 })
    } else if hovered {
        Color32::from_white_alpha(18)
    } else {
        Color32::from_white_alpha(7)
    };
    painter.rect_filled(
        rect,
        CornerRadius::same(7),
        if usable {
            fill
        } else {
            Color32::from_white_alpha(4)
        },
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(
            1.0,
            if filled {
                ACCENT.gamma_multiply(0.75)
            } else {
                BORDER
            },
        ),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        format!("{}", slot + 1),
        mono(10.0),
        if usable { TEXT } else { FAINT },
    );
    response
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
        frame: meta.frame_count,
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
