//! NES Core desktop front end: navigation rail, library, tools and settings.
//!
//! Games boot into their own window (see [`game_window`]) so the main window
//! stays a launcher, the way a store client behaves. The game window carries a
//! minimal top overlay on `Alt+R` with pause, reset, save states and cheats.

mod achievements;
mod artwork;
mod game_window;
mod gamepad;
mod theme;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Align, Align2, Color32, Layout, RichText, Sense, Stroke, Vec2};

use nes_core::cartridge::Cartridge;
use nes_core::cheats::{parse_code, Cheat, CheatKind, MemorySearch, SearchFilter};
use nes_core::controller::Button;
use nes_core::emulator::Emulator;
use nes_core::save_state;
use nes_core::settings::{config_dir, state_dir, LibraryEntry, Settings};

use crate::audio::{AudioOutput, SAMPLE_RATE};
use achievements::ACHIEVEMENTS;
use artwork::ArtworkCache;
use gamepad::{Nav, Pads};
use theme::*;

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Library,
    LoadRom,
    SaveStates,
    Cheats,
    Achievements,
    Settings,
    About,
}

impl View {
    fn label(self) -> &'static str {
        match self {
            View::Library => "Library",
            View::LoadRom => "Import",
            View::SaveStates => "Save States",
            View::Cheats => "Cheats",
            View::Achievements => "Achievements",
            View::Settings => "Settings",
            View::About => "About",
        }
    }

    fn all() -> [View; 7] {
        [
            View::Library,
            View::LoadRom,
            View::SaveStates,
            View::Cheats,
            View::Achievements,
            View::Settings,
            View::About,
        ]
    }
}

struct StatusMessage {
    text: String,
    error: bool,
    shown_at: Instant,
}

struct Session {
    emulator: Emulator,
    path: PathBuf,
    title: String,
    mapper: String,
    paused: bool,
    texture: Option<egui::TextureHandle>,
    last_tick: Instant,
    accumulator: f64,
    play_seconds: f64,
    fps: f32,
    fps_frames: u32,
    fps_since: Instant,
    /// Seconds until the next emulated frame is due, used to schedule repaints.
    next_wake: f64,
    audio: Vec<f32>,
    fast_forward: bool,
}

pub struct NesApp {
    view: View,
    settings: Settings,
    session: Option<Session>,
    audio: AudioOutput,
    art: ArtworkCache,
    status: Option<StatusMessage>,
    pending_bind: Option<Button>,
    settings_dirty: bool,
    last_settings_save: Instant,
    /// Index of the game highlighted in the library.
    library_focus: usize,
    /// Set when a controller moved the focus, so the shelf scrolls to it.
    focus_scroll: bool,
    pads: Pads,
    cheat_name: String,
    cheat_code: String,
    cheat_error: Option<String>,
    search: MemorySearch,
    search_value: String,
    freeze_value: String,
    /// True while the separate game window should exist.
    game_window: bool,
    /// The `Alt+R` overlay at the top of the game window.
    overlay_open: bool,
    overlay_since: Instant,
    game_opened_at: Instant,
    /// Code typed into the overlay's quick-add field.
    quick_cheat: String,
    /// Slot used by F5 and F8, and highlighted in the overlay.
    selected_slot: u8,
    /// True while the overlay's cheat field has keyboard focus.
    overlay_typing: bool,
}

impl NesApp {
    pub fn new(cc: &eframe::CreationContext<'_>, mut settings: Settings) -> Self {
        settings.fullscreen = false;
        theme::apply(&cc.egui_ctx);
        let audio = AudioOutput::new(SAMPLE_RATE);
        let status = audio.error.as_ref().map(|message| StatusMessage {
            text: format!("{message} — the emulator will run silently."),
            error: true,
            shown_at: Instant::now(),
        });
        Self {
            view: View::Library,
            settings,
            session: None,
            audio,
            art: ArtworkCache::new(),
            status,
            pending_bind: None,
            settings_dirty: false,
            last_settings_save: Instant::now(),
            library_focus: 0,
            focus_scroll: false,
            pads: Pads::new(),
            cheat_name: String::new(),
            cheat_code: String::new(),
            cheat_error: None,
            search: MemorySearch::default(),
            search_value: String::new(),
            freeze_value: String::new(),
            game_window: false,
            overlay_open: false,
            overlay_since: Instant::now(),
            game_opened_at: Instant::now(),
            quick_cheat: String::new(),
            selected_slot: 0,
            overlay_typing: false,
        }
    }

    fn unlock(&mut self, id: &str) {
        if self.settings.unlock(id) {
            if let Some(definition) = ACHIEVEMENTS.iter().find(|a| a.id == id) {
                self.status = Some(StatusMessage {
                    text: format!("Achievement unlocked: {}", definition.name),
                    error: false,
                    shown_at: Instant::now(),
                });
            }
            self.settings_dirty = true;
        }
    }

    fn save_settings(&mut self) {
        match self.settings.save() {
            Ok(()) => {
                self.settings_dirty = false;
                self.last_settings_save = Instant::now();
            }
            Err(error) => {
                self.status = Some(StatusMessage {
                    text: format!("Could not save settings: {error}"),
                    error: true,
                    shown_at: Instant::now(),
                });
            }
        }
    }

    fn open_rom_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("NES ROM", &["nes"])
            .set_title("Open a NES ROM")
            .pick_file()
        {
            self.open_rom(path);
        }
    }

    fn open_rom(&mut self, path: PathBuf) {
        match Cartridge::load(&path) {
            Ok(cart) => {
                let rom_id = cart.fingerprint();
                let mapper = cart.header.mapper;
                let mapper_name = cart.mapper.name().to_string();
                let title = cart.title();
                self.settings
                    .add_to_library(&path, mapper, &mapper_name, rom_id);
                self.settings.last_rom = Some(path.clone());
                if self.settings.library.len() >= 3 {
                    self.unlock("library_three");
                }

                let mut emulator = Emulator::with_sample_rate(cart, SAMPLE_RATE);
                emulator.set_volume(1.0);
                emulator.set_muted(false);
                self.audio.clear();
                self.search.reset();
                self.session = Some(Session {
                    emulator,
                    path,
                    title,
                    mapper: mapper_name,
                    paused: false,
                    texture: None,
                    last_tick: Instant::now(),
                    accumulator: 0.0,
                    play_seconds: 0.0,
                    fps: 0.0,
                    fps_frames: 0,
                    fps_since: Instant::now(),
                    next_wake: 0.016,
                    audio: Vec::new(),
                    fast_forward: false,
                });
                self.apply_cheats();
                self.open_game_window();
                self.unlock("first_boot");
                self.settings_dirty = true;
                self.save_settings();
            }
            Err(error) => {
                self.status = Some(StatusMessage {
                    text: format!("Could not open {}: {error}", path.display()),
                    error: true,
                    shown_at: Instant::now(),
                });
                self.view = View::LoadRom;
            }
        }
    }

    fn slot_path(&self, slot: u8) -> Option<PathBuf> {
        let session = self.session.as_ref()?;
        state_dir().map(|dir| {
            dir.join(format!("{:016x}", session.emulator.rom_id))
                .join(format!("slot-{slot}.json"))
        })
    }

    fn save_slot(&mut self, slot: u8) {
        let Some(path) = self.slot_path(slot) else {
            return;
        };
        let Some(session) = self.session.as_ref() else {
            return;
        };
        match save_state::save_to_path(&session.emulator, &path) {
            Ok(()) => {
                self.unlock("first_save");
                self.status = Some(StatusMessage {
                    text: format!("Saved state slot {}.", slot + 1),
                    error: false,
                    shown_at: Instant::now(),
                });
            }
            Err(error) => {
                self.status = Some(StatusMessage {
                    text: format!("Could not save state: {error}"),
                    error: true,
                    shown_at: Instant::now(),
                });
            }
        }
    }

    fn load_slot(&mut self, slot: u8) {
        let Some(path) = self.slot_path(slot) else {
            return;
        };
        let Some(mut session) = self.session.take() else {
            return;
        };
        let result = save_state::load_into(&mut session.emulator, &path);
        session.accumulator = 0.0;
        session.last_tick = Instant::now();
        self.audio.clear();
        match result {
            Ok(()) => {
                self.status = Some(StatusMessage {
                    text: format!("Loaded state slot {}.", slot + 1),
                    error: false,
                    shown_at: Instant::now(),
                });
                self.session = Some(session);
                self.unlock("first_load");
            }
            Err(error) => {
                self.status = Some(StatusMessage {
                    text: format!("Could not load state: {error}"),
                    error: true,
                    shown_at: Instant::now(),
                });
                self.session = Some(session);
            }
        }
    }

    fn reset_console(&mut self) {
        if let Some(session) = self.session.as_mut() {
            session.emulator.reset();
            session.accumulator = 0.0;
            session.last_tick = Instant::now();
            self.audio.clear();
            self.status = Some(StatusMessage {
                text: "Console reset.".into(),
                error: false,
                shown_at: Instant::now(),
            });
        }
    }

    fn set_game_fullscreen(&mut self, ctx: &egui::Context, fullscreen: bool) {
        self.settings.fullscreen = fullscreen;
        if self.game_window {
            ctx.send_viewport_cmd_to(
                game_window::viewport_id(),
                egui::ViewportCommand::Fullscreen(fullscreen),
            );
        }
        self.settings_dirty = true;
    }

    fn open_game_window(&mut self) {
        if let Some(session) = self.session.as_mut() {
            session.paused = false;
            session.last_tick = Instant::now();
            session.accumulator = 0.0;
        }
        self.game_window = true;
        self.overlay_open = false;
        self.overlay_typing = false;
        self.game_opened_at = Instant::now();
    }

    fn close_game_window(&mut self) {
        if let Some(session) = self.session.as_mut() {
            session.paused = true;
            session.accumulator = 0.0;
        }
        self.audio.clear();
        self.game_window = false;
        self.overlay_open = false;
        self.overlay_typing = false;
        self.settings_dirty = true;
    }

    fn toggle_overlay(&mut self) {
        self.overlay_open = !self.overlay_open;
        self.overlay_typing = false;
        self.overlay_since = Instant::now();
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if let Some(button) = self.pending_bind {
            let key = ctx.input(|i| {
                i.events.iter().find_map(|event| match event {
                    egui::Event::Key {
                        key, pressed: true, ..
                    } => Some(*key),
                    _ => None,
                })
            });
            if let Some(key) = key {
                if key != egui::Key::Escape {
                    self.settings.set_key(button, key.name());
                    self.settings_dirty = true;
                }
                self.pending_bind = None;
            }
            return;
        }

        let game_id = game_window::viewport_id();
        let pressed = |key: egui::Key| {
            ctx.input(|i| i.key_pressed(key)) || ctx.input_for(game_id, |i| i.key_pressed(key))
        };
        let alt = ctx.input(|i| i.modifiers.alt) || ctx.input_for(game_id, |i| i.modifiers.alt);

        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::O)) {
            self.open_rom_dialog();
        }

        if !self.game_window {
            return;
        }

        if alt && pressed(egui::Key::R) {
            self.toggle_overlay();
            return;
        }

        if pressed(egui::Key::F11) {
            let value = !self.settings.fullscreen;
            self.set_game_fullscreen(ctx, value);
        }
        if pressed(egui::Key::Escape) {
            if self.overlay_open {
                self.overlay_open = false;
                self.overlay_typing = false;
            } else if self.settings.fullscreen {
                self.set_game_fullscreen(ctx, false);
            }
        }

        // While the overlay or a text field owns the keyboard, the game keeps
        // its hands off the keys so typing a cheat never moves the player.
        if self.overlay_typing || ctx.egui_wants_keyboard_input() {
            return;
        }
        if pressed(egui::Key::Space) {
            if let Some(session) = self.session.as_mut() {
                session.paused = !session.paused;
                session.accumulator = 0.0;
            }
        }
        if pressed(egui::Key::F2) {
            self.reset_console();
        }
        if pressed(egui::Key::F5) || pressed(egui::Key::Num1) {
            self.save_slot(self.selected_slot);
        }
        if pressed(egui::Key::F8) || pressed(egui::Key::Num2) {
            self.load_slot(self.selected_slot);
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(file) = dropped.into_iter().next() {
            let path = file.path().to_path_buf();
            if path.is_file() {
                self.open_rom(path);
            }
        }
    }

    fn pump(&mut self, ctx: &egui::Context) {
        let Some(mut session) = self.session.take() else {
            return;
        };
        let now = Instant::now();
        let dt = now
            .duration_since(session.last_tick)
            .as_secs_f64()
            .min(0.25);
        session.last_tick = now;

        if !session.paused {
            let game_id = game_window::viewport_id();
            let typing = self.overlay_typing;
            for button in Button::ALL {
                let down = !typing
                    && self
                        .settings
                        .key_name(button)
                        .and_then(|name| egui::Key::from_name(name))
                        .map(|key| {
                            ctx.input(|i| i.key_down(key))
                                || ctx.input_for(game_id, |i| i.key_down(key))
                        })
                        .unwrap_or(false);
                let pad = self.pads.mask(0) & button.bit() != 0;
                session.emulator.set_button(0, button, down || pad);
                let pad_two = self.pads.mask(1) & button.bit() != 0;
                session.emulator.set_button(1, button, pad_two);
            }

            session.accumulator += dt;
            // Nudge emulation speed by up to 1% so the audio queue stays near
            // 60 ms: no underruns (crackle) and no overruns (lag or dropped audio).
            let ratio = if self.audio.is_active() && !self.settings.muted && !session.fast_forward {
                let target = 0.06_f64;
                let queued = f64::from(self.audio.buffered_seconds());
                1.0 + ((target - queued) / target).clamp(-1.0, 1.0) * 0.01
            } else {
                1.0
            };
            let step = 1.0 / (session.emulator.frame_rate() * ratio);
            let max_frames = if session.fast_forward { 6 } else { 2 };
            let mut frames = 0u32;
            session.audio.clear();
            while session.accumulator >= step && frames < max_frames {
                session.accumulator -= step;
                let frame_ok = session.emulator.run_frame();
                session.emulator.drain_audio(&mut session.audio);
                session.play_seconds += step;
                frames += 1;
                if !frame_ok {
                    session.paused = true;
                    self.status = Some(StatusMessage {
                        text: "The CPU stopped making progress; the ROM likely disabled NMI and rendering."
                            .into(),
                        error: true,
                        shown_at: Instant::now(),
                    });
                    break;
                }
            }
            if session.accumulator > step * 4.0 {
                session.accumulator = 0.0;
            }
            session.next_wake = (step - session.accumulator).max(0.0);

            if !session.audio.is_empty() && !self.settings.muted {
                self.audio.push_mono(&session.audio, self.settings.volume);
            }
            session.fps_frames += frames;

            if session.emulator.frame_count >= 1_000 {
                self.unlock("frames_1000");
            }
            self.settings.total_play_seconds += dt;
            if self.settings.total_play_seconds >= 600.0 {
                self.unlock("play_ten_minutes");
            }
            if let Some(entry) = self
                .settings
                .library
                .iter_mut()
                .find(|entry| entry.path == session.path)
            {
                entry.last_played = Some(save_state::now_unix());
                entry.play_seconds += dt;
            }
        } else {
            session.accumulator = 0.0;
            self.audio.clear();
        }

        let fps_window = now.duration_since(session.fps_since).as_secs_f32();
        if fps_window >= 0.5 {
            session.fps = session.fps_frames as f32 / fps_window;
            session.fps_frames = 0;
            session.fps_since = now;
        }

        self.session = Some(session);
    }

    fn handle_pad_nav(&mut self, navs: Vec<Nav>) {
        for nav in navs {
            let count = self.settings.library.len();
            match (self.view, nav) {
                (_, Nav::Menu) => {
                    if self.game_window {
                        self.close_game_window();
                    }
                }
                (_, Nav::PrevTab) | (_, Nav::NextTab) => {
                    let tabs = View::all();
                    if let Some(index) = tabs.iter().position(|tab| *tab == self.view) {
                        let next = if nav == Nav::NextTab {
                            (index + 1) % tabs.len()
                        } else {
                            (index + tabs.len() - 1) % tabs.len()
                        };
                        self.view = tabs[next];
                    }
                }
                (View::Library, Nav::Left) if self.library_focus > 0 => {
                    self.library_focus -= 1;
                    self.focus_scroll = true;
                }
                (View::Library, Nav::Right) if self.library_focus + 1 < count => {
                    self.library_focus += 1;
                    self.focus_scroll = true;
                }
                (View::Library, Nav::Confirm) => {
                    if let Some(entry) = self.settings.library.get(self.library_focus) {
                        let path = entry.path.clone();
                        self.play_entry(path);
                    }
                }
                _ => {}
            }
        }
    }

    /// Pushes the enabled cheats for the running game into the emulator.
    fn apply_cheats(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let key = session.emulator.rom_id.to_string();
        let kinds: Vec<CheatKind> = self
            .settings
            .cheats
            .get(&key)
            .map(|cheats| {
                cheats
                    .iter()
                    .filter(|cheat| cheat.enabled)
                    .filter_map(|cheat| cheat.kind().ok())
                    .collect()
            })
            .unwrap_or_default();
        session.emulator.set_cheats(&kinds);
    }

    fn add_cheat(&mut self, name: String, code: String) -> Result<(), String> {
        let kind = parse_code(&code).map_err(|error| error.to_string())?;
        // Store a tidy canonical spelling of the code.
        let code = match kind {
            CheatKind::Ram { addr, value } => format!("{addr:04X}:{value:02X}"),
            CheatKind::GameGenie { .. } => code
                .chars()
                .filter(|c| c.is_ascii_alphabetic())
                .collect::<String>()
                .to_uppercase(),
        };
        let Some(key) = self
            .session
            .as_ref()
            .map(|session| session.emulator.rom_id.to_string())
        else {
            return Err("Start a game first.".into());
        };
        let name = if name.trim().is_empty() {
            code.clone()
        } else {
            name.trim().to_string()
        };
        self.settings.cheats.entry(key).or_default().push(Cheat {
            name,
            code,
            enabled: true,
        });
        self.settings_dirty = true;
        self.apply_cheats();
        Ok(())
    }

    fn status_line(&self) -> String {
        let audio = if !self.audio.is_active() {
            "No audio device".to_string()
        } else if self.settings.muted {
            "Audio muted".to_string()
        } else {
            format!("Audio {:.0}%", self.settings.volume * 100.0)
        };
        let pads = match self.pads.connected() {
            0 => "Keyboard".to_string(),
            1 => "1 controller".to_string(),
            n => format!("{n} controllers"),
        };
        format!("{audio}   ·   {pads}   ·   v{VERSION}")
    }

    // ---------------------------------------------------------------------
    // Shell
    // ---------------------------------------------------------------------

    fn draw_sidebar(&mut self, ui: &mut egui::Ui) {
        let mut next_view = None;
        egui::Panel::left("nav-rail")
            .exact_size(264.0)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(SIDEBAR)
                    .inner_margin(egui::Margin::symmetric(20, 24)),
            )
            .show(ui, |ui| {
                let rect = ui.max_rect();
                ui.painter().line_segment(
                    [rect.right_top(), rect.right_bottom()],
                    Stroke::new(1.0, Color32::from_white_alpha(12)),
                );

                // Brand.
                ui.horizontal(|ui| {
                    let (mark, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                    paint_mark(ui.painter(), mark);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("NES CORE").font(semibold(13.5)).color(TEXT));
                        ui.label(RichText::new("EMULATOR").font(mono(9.0)).color(FAINT));
                    });
                });

                ui.add_space(22.0);
                if ui
                    .add_sized([ui.available_width(), 40.0], accent_button("Import a game"))
                    .clicked()
                {
                    self.open_rom_dialog();
                }

                ui.add_space(26.0);
                for (group, views) in [
                    ("PLAY", &[View::Library, View::LoadRom][..]),
                    ("TOOLS", &[View::SaveStates, View::Cheats][..]),
                    (
                        "MORE",
                        &[View::Achievements, View::Settings, View::About][..],
                    ),
                ] {
                    ui.label(RichText::new(group).font(mono(9.0)).color(FAINT));
                    ui.add_space(2.0);
                    for view in views {
                        let index = format!(
                            "{:02}",
                            View::all().iter().position(|v| v == view).unwrap_or(0) + 1
                        );
                        if nav_item(ui, &index, view.label(), self.view == *view).clicked() {
                            next_view = Some(*view);
                        }
                    }
                    ui.add_space(16.0);
                }

                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.label(
                        RichText::new("ROMs stay on this computer")
                            .font(mono(9.0))
                            .color(FAINT),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(self.status_line())
                            .font(mono(9.5))
                            .color(MUTED),
                    );
                    ui.add_space(8.0);
                    hairline(ui);
                    ui.add_space(6.0);
                });
            });

        if let Some(view) = next_view {
            self.view = view;
        }
    }

    fn header(&mut self, ui: &mut egui::Ui, title: &str, subtitle: &str) {
        let status = self.status_line();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                eyebrow(ui, format!("nes core / {title}"));
                ui.add_space(6.0);
                ui.label(RichText::new(title).font(semibold(38.0)).color(TEXT));
                ui.label(RichText::new(subtitle).size(13.5).color(MUTED));
            });
            ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                ui.label(RichText::new(status).font(mono(9.5)).color(FAINT));
            });
        });
        ui.add_space(18.0);
        hairline(ui);
        ui.add_space(20.0);
    }

    fn page(
        &mut self,
        ui: &mut egui::Ui,
        title: &str,
        subtitle: &str,
        add: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                paint_backdrop(ui.painter(), ui.max_rect());
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(48, 30))
                    .show(ui, |ui| {
                        self.header(ui, title, subtitle);
                        egui::ScrollArea::vertical()
                            .id_salt(title)
                            .auto_shrink([false, false])
                            .show(ui, |ui| add(self, ui));
                    });
            });
    }

    fn draw_view(&mut self, ui: &mut egui::Ui) {
        match self.view {
            View::Library => self.draw_library(ui),
            View::LoadRom => self.draw_load_rom(ui),
            View::Cheats => self.draw_cheats(ui),
            View::SaveStates => self.draw_save_states(ui),
            View::Achievements => self.draw_achievements(ui),
            View::Settings => self.draw_settings(ui),
            View::About => self.draw_about(ui),
        }
    }

    // ---------------------------------------------------------------------
    // Library
    // ---------------------------------------------------------------------

    fn draw_library(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let target = self
                    .settings
                    .library
                    .get(self.library_focus)
                    .map(|entry| artwork::accent_for(entry.rom_id))
                    .unwrap_or(ACCENT);
                let tint = animated_tint(ui.ctx(), target);
                paint_backdrop_tinted(ui.painter(), ui.max_rect(), tint);
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(48, 30))
                    .show(ui, |ui| {
                        self.library_header(ui);
                        egui::ScrollArea::vertical()
                            .id_salt("library-page")
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.library_body(ui));
                    });
            });
    }

    fn library_header(&mut self, ui: &mut egui::Ui) {
        let count = self.settings.library.len();
        let status = self.status_line();
        let mut import = false;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                eyebrow(ui, "nes core / library");
                ui.add_space(6.0);
                ui.label(RichText::new("Library").font(semibold(38.0)).color(TEXT));
                ui.label(
                    RichText::new(if count == 0 {
                        "Your cabinet is empty. Import a cartridge image to begin.".to_string()
                    } else {
                        format!(
                            "{} {} · {:.0} minutes played",
                            count,
                            if count == 1 { "game" } else { "games" },
                            self.settings.total_play_seconds / 60.0
                        )
                    })
                    .size(13.5)
                    .color(MUTED),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::BOTTOM), |ui| {
                if ui.add(ghost_button("Import")).clicked() {
                    import = true;
                }
                ui.add_space(2.0);
                ui.label(RichText::new(status).font(mono(9.5)).color(FAINT));
            });
        });
        ui.add_space(18.0);
        hairline(ui);
        ui.add_space(22.0);
        if import {
            self.open_rom_dialog();
        }
    }

    fn play_entry(&mut self, path: PathBuf) {
        let same = self
            .session
            .as_ref()
            .map(|session| session.path == path)
            .unwrap_or(false);
        if same {
            self.open_game_window();
        } else {
            self.open_rom(path);
        }
    }

    fn remove_entry(&mut self, path: PathBuf) {
        self.settings.library.retain(|entry| entry.path != path);
        let same = self
            .session
            .as_ref()
            .map(|session| session.path == path)
            .unwrap_or(false);
        if same {
            self.close_game_window();
            self.session = None;
            self.audio.clear();
        }
        self.settings_dirty = true;
        self.save_settings();
    }

    fn library_body(&mut self, ui: &mut egui::Ui) {
        let entries = self.settings.library.clone();
        let count = entries.len();
        self.library_focus = self.library_focus.min(count.saturating_sub(1));

        // Keyboard navigation: arrows or A/D move, Enter plays.
        let mut moved_by_key = std::mem::take(&mut self.focus_scroll);
        let mut confirm = false;
        if count > 0 {
            let (left, right, enter) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::A),
                    i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::D),
                    i.key_pressed(egui::Key::Enter),
                )
            });
            if left && self.library_focus > 0 {
                self.library_focus -= 1;
                moved_by_key = true;
            }
            if right && self.library_focus + 1 < count {
                self.library_focus += 1;
                moved_by_key = true;
            }
            confirm = enter;
        }

        let mut play: Option<PathBuf> = None;
        let mut remove: Option<PathBuf> = None;
        let mut stop_running = false;
        let mut import = false;

        if let Some(entry) = entries.get(self.library_focus) {
            let running = self
                .session
                .as_ref()
                .map(|session| session.path == entry.path)
                .unwrap_or(false);
            let texture = self.art.texture(ui.ctx(), &entry.path);
            let mut action_play = false;
            let mut action_remove = false;
            egui::Frame::default()
                .fill(CARD)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(RADIUS_LG)
                .inner_margin(egui::Margin::same(24))
                .show(ui, |ui| {
                    let total = ui.available_width();
                    let art_w = 300.0_f32.min((total * 0.36).max(180.0));
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new((total - art_w - 24.0).max(200.0), 208.0),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                eyebrow(
                                    ui,
                                    if running {
                                        "running in its own window"
                                    } else {
                                        "selected"
                                    },
                                );
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new(truncate(&entry.title, 34))
                                        .font(semibold(40.0))
                                        .color(TEXT),
                                );
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(format!(
                                        "MAPPER {} · {}   ·   {:.0} MIN",
                                        entry.mapper,
                                        entry.mapper_name.to_uppercase(),
                                        entry.play_seconds / 60.0
                                    ))
                                    .font(mono(10.0))
                                    .color(MUTED),
                                );
                                ui.add_space(18.0);
                                ui.horizontal(|ui| {
                                    let label = if running { "Stop" } else { "Play" };
                                    if ui.add_sized([132.0, 38.0], accent_button(label)).clicked() {
                                        if running {
                                            stop_running = true;
                                        } else {
                                            action_play = true;
                                        }
                                    }
                                    if ui.add(ghost_button("Remove")).clicked() {
                                        action_remove = true;
                                    }
                                });
                                ui.add_space(12.0);
                                ui.label(
                                    RichText::new(
                                        "Boots into a separate game window · Alt+R for controls",
                                    )
                                    .font(mono(9.5))
                                    .color(FAINT),
                                );
                            },
                        );
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(art_w, 208.0), Sense::hover());
                        paint_cover(
                            ui.painter(),
                            rect,
                            texture.as_ref(),
                            artwork::accent_for(entry.rom_id),
                            &entry.title,
                        );
                    });
                });
            if action_play {
                play = Some(entry.path.clone());
            }
            if action_remove {
                remove = Some(entry.path.clone());
            }
        } else {
            egui::Frame::default()
                .fill(CARD)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(RADIUS_LG)
                .inner_margin(egui::Margin::same(28))
                .show(ui, |ui| {
                    ui.label(RichText::new("Nothing in the cabinet").font(semibold(34.0)));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "Add a legally obtained .nes file, or drop one onto this window. \
                             NES Core ships with no ROMs or artwork.",
                        )
                        .size(13.5)
                        .color(MUTED),
                    );
                    ui.add_space(16.0);
                    if ui
                        .add_sized([150.0, 38.0], accent_button("Import a game"))
                        .clicked()
                    {
                        import = true;
                    }
                });
        }

        ui.add_space(28.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("ALL GAMES").font(mono(9.5)).color(FAINT));
            ui.label(
                RichText::new(format!("{count:02}"))
                    .font(mono(9.5))
                    .color(MUTED),
            );
        });
        ui.add_space(6.0);

        let slot = Vec2::new(212.0, 330.0);
        egui::ScrollArea::horizontal()
            .id_salt("game-shelf")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for (index, entry) in entries.iter().enumerate() {
                        let texture = self.art.texture(ui.ctx(), &entry.path);
                        let (slot_rect, response) = ui.allocate_exact_size(slot, Sense::click());
                        if response.hovered() && ui.input(|i| i.pointer.delta().length() > 0.0) {
                            self.library_focus = index;
                        }
                        let focused = index == self.library_focus;
                        if focused && moved_by_key {
                            ui.scroll_to_rect(slot_rect, Some(Align::Center));
                        }
                        let focus = ui.ctx().animate_bool_with_time(
                            ui.scope_id().with(("tile-focus", index)),
                            focused,
                            0.14,
                        );
                        paint_game_tile(ui, slot_rect, entry, texture, focus);
                        if response.clicked() {
                            self.library_focus = index;
                            play = Some(entry.path.clone());
                        }
                    }

                    let (slot_rect, response) = ui.allocate_exact_size(slot, Sense::click());
                    paint_add_tile(ui, slot_rect, response.hovered());
                    if response.clicked() {
                        import = true;
                    }
                });
            });

        ui.add_space(18.0);
        ui.horizontal(|ui| {
            hint_chip(ui, "A  D", "Browse");
            hint_chip(ui, "Enter", "Play");
            hint_chip(ui, "Alt+R", "Game overlay");
            hint_chip(ui, "F11", "Fullscreen");
        });
        ui.add_space(10.0);
        ui.label(
            RichText::new(
                "NES Core ships with no ROMs or artwork. Only add games you are allowed to use.",
            )
            .font(mono(9.5))
            .color(FAINT),
        );

        if confirm && play.is_none() {
            play = entries
                .get(self.library_focus)
                .map(|entry| entry.path.clone());
        }
        if import {
            self.open_rom_dialog();
        }
        if stop_running {
            self.close_game_window();
            self.session = None;
            self.audio.clear();
            self.settings_dirty = true;
            self.save_settings();
        } else if let Some(path) = remove {
            self.remove_entry(path);
        } else if let Some(path) = play {
            self.play_entry(path);
        }
    }

    // ---------------------------------------------------------------------
    // Import
    // ---------------------------------------------------------------------

    fn draw_load_rom(&mut self, ui: &mut egui::Ui) {
        self.page(
            ui,
            "Import",
            "Open a cartridge image and it joins your library.",
            |this, ui| {
                card().show(ui, |ui| {
                    ui.label(RichText::new("Open a cartridge image").font(semibold(19.0)));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "NES Core reads iNES and NES 2.0 .nes files. Headers and file sizes \
                             are validated before boot, and unsupported mappers are reported \
                             instead of being guessed.",
                        )
                        .size(13.0)
                        .color(MUTED),
                    );
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if ui.add(accent_button("Choose .nes file")).clicked() {
                            this.open_rom_dialog();
                        }
                        if let Some(last) = this.settings.last_rom.clone() {
                            if last.is_file() && ui.add(ghost_button("Reopen last ROM")).clicked() {
                                this.open_rom(last);
                            }
                        }
                    });
                });

                ui.add_space(14.0);
                card().show(ui, |ui| {
                    ui.label(RichText::new("Drag and drop").font(semibold(15.0)));
                    ui.label(
                        RichText::new("You can also drop a .nes file anywhere in the window.")
                            .size(12.5)
                            .color(MUTED),
                    );
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(
                            "ROM files stay on your computer. NES Core does not download, \
                             bundle or distribute game images or copyrighted artwork.",
                        )
                        .size(12.0)
                        .color(FAINT),
                    );
                });

                ui.add_space(22.0);
                ui.label(
                    RichText::new("SUPPORTED MAPPERS")
                        .font(mono(9.5))
                        .color(FAINT),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "0 NROM · 1 MMC1 · 2 UxROM · 3 CNROM · 4 MMC3 · 5 MMC5 · 7 AxROM · \
                         9 MMC2 · 10 MMC4 · 11 Color Dreams · 13 CPROM · 16/159 Bandai FCG · \
                         18 Jaleco · 21/22/23/25 VRC2/VRC4 · 24/26 VRC6 · 32 Irem G-101 · \
                         33/48 Taito · 34 BNROM/NINA-001 · 38 · 65 Irem H3001 · 66 GxROM · \
                         67 Sunsoft-3 · 69 FME-7 · 70/152 Bandai · 71 Camerica · 72/92 Jaleco · \
                         73 VRC3 · 75/151 VRC1 · 76/88/95/154/206 Namco 108 family · 78 Irem · \
                         79/113/146 NINA-03/06 · 85 VRC7 · 86 · 87 · 89/93 Sunsoft-2 · \
                         94 UN1ROM · 107 · 112 Asder · 118 TxSROM · 133/148/149 Sachen · \
                         140 · 180 UNROM · 184 Sunsoft-1 · 200/201/202/203/225/229/232/240/241/242 \
                         multicarts · 210 Namco 175/340 · 246",
                    )
                    .size(11.5)
                    .color(MUTED),
                );
            },
        );
    }

    // ---------------------------------------------------------------------
    // Cheats
    // ---------------------------------------------------------------------

    fn draw_cheats(&mut self, ui: &mut egui::Ui) {
        self.page(
            ui,
            "Cheats",
            "Game Genie patches and frozen RAM values for the running game.",
            |this, ui| this.cheats_body(ui),
        );
    }

    fn cheats_body(&mut self, ui: &mut egui::Ui) {
        let Some(key) = self
            .session
            .as_ref()
            .map(|session| session.emulator.rom_id.to_string())
        else {
            card().show(ui, |ui| {
                ui.label(RichText::new("No game running").font(semibold(17.0)));
                ui.label(
                    RichText::new("Start a game to use cheats. The Alt+R overlay also carries a quick add field.")
                        .size(13.0)
                        .color(MUTED),
                );
            });
            return;
        };
        ui.label(
            RichText::new(
                "Game Genie codes such as SXIOPO patch the game. RAM codes such as 0075:09 \
                 hold a value in memory every frame (infinite lives, invincibility and so on). \
                 Not sure which code? Use the memory search below to find it in any game.",
            )
            .size(13.0)
            .color(MUTED),
        );
        ui.add_space(14.0);

        card().show(ui, |ui| {
            ui.label(RichText::new("Add a cheat").font(semibold(15.5)));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.cheat_name)
                        .hint_text("Name (optional)")
                        .desired_width(190.0),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.cheat_code)
                        .hint_text("SXIOPO or 0075:09")
                        .desired_width(190.0),
                );
                if ui.add(accent_button("Add")).clicked() {
                    let name = std::mem::take(&mut self.cheat_name);
                    let code = self.cheat_code.clone();
                    match self.add_cheat(name, code) {
                        Ok(()) => {
                            self.cheat_code.clear();
                            self.cheat_error = None;
                        }
                        Err(message) => self.cheat_error = Some(message),
                    }
                }
            });
            if let Some(error) = &self.cheat_error {
                ui.label(
                    RichText::new(error)
                        .size(12.0)
                        .color(Color32::from_rgb(255, 120, 120)),
                );
            }
        });
        ui.add_space(12.0);

        let cheats = self.settings.cheats.get(&key).cloned().unwrap_or_default();
        let mut toggle: Option<(usize, bool)> = None;
        let mut remove: Option<usize> = None;
        card().show(ui, |ui| {
            ui.label(RichText::new("Your cheats").font(semibold(15.5)));
            ui.add_space(6.0);
            if cheats.is_empty() {
                ui.label(
                    RichText::new("No cheats for this game yet.")
                        .size(13.0)
                        .color(MUTED),
                );
            }
            for (index, cheat) in cheats.iter().enumerate() {
                ui.horizontal(|ui| {
                    let mut enabled = cheat.enabled;
                    if ui.checkbox(&mut enabled, "").changed() {
                        toggle = Some((index, enabled));
                    }
                    ui.label(RichText::new(&cheat.name).size(13.5).color(TEXT));
                    ui.label(
                        RichText::new(&cheat.code)
                            .monospace()
                            .size(11.5)
                            .color(ACCENT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(quiet_button("Remove")).clicked() {
                            remove = Some(index);
                        }
                    });
                });
            }
        });
        if toggle.is_some() || remove.is_some() {
            if let Some(list) = self.settings.cheats.get_mut(&key) {
                if let Some((index, enabled)) = toggle {
                    if let Some(cheat) = list.get_mut(index) {
                        cheat.enabled = enabled;
                    }
                }
                if let Some(index) = remove.filter(|index| *index < list.len()) {
                    list.remove(index);
                }
            }
            self.settings_dirty = true;
            self.apply_cheats();
        }
        ui.add_space(12.0);

        self.memory_search_card(ui);
    }

    fn memory_search_card(&mut self, ui: &mut egui::Ui) {
        let ram: Vec<u8> = self
            .session
            .as_ref()
            .map(|session| session.emulator.ram().to_vec())
            .unwrap_or_default();
        let mut freeze: Option<(u16, u8)> = None;
        card().show(ui, |ui| {
            ui.label(RichText::new("Memory search").font(semibold(15.5)));
            ui.label(
                RichText::new(
                    "Find a value, like your number of lives. Press Start, play until the \
                     value changes, type the new number and press Equals. Repeat until only \
                     a few addresses are left, then freeze one.",
                )
                .size(12.0)
                .color(MUTED),
            );
            ui.add_space(8.0);
            let typed = self.search_value.trim().parse::<u8>().ok();
            ui.horizontal_wrapped(|ui| {
                if ui.add(ghost_button("Start new search")).clicked() {
                    self.search.start(&ram);
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.search_value)
                        .hint_text("value 0-255")
                        .desired_width(110.0),
                );
                let active = self.search.is_active();
                let filters = [
                    ("Equals", typed.map(SearchFilter::Equal)),
                    ("Not equal", typed.map(SearchFilter::NotEqual)),
                    ("Increased", Some(SearchFilter::Increased)),
                    ("Decreased", Some(SearchFilter::Decreased)),
                    ("Changed", Some(SearchFilter::Changed)),
                    ("Unchanged", Some(SearchFilter::Unchanged)),
                ];
                for (label, filter) in filters {
                    let enabled = active && filter.is_some();
                    if ui.add_enabled(enabled, ghost_button(label)).clicked() {
                        if let Some(filter) = filter {
                            self.search.narrow(&ram, filter);
                        }
                    }
                }
            });
            if self.search.is_active() {
                let candidates = self.search.candidates().to_vec();
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("{} addresses match", candidates.len()))
                        .size(13.0)
                        .color(TEXT),
                );
                if candidates.len() <= 20 && !candidates.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Freeze at").size(12.0).color(MUTED));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.freeze_value)
                                .hint_text("current")
                                .desired_width(70.0),
                        );
                    });
                    let forced = self.freeze_value.trim().parse::<u8>().ok();
                    for addr in candidates {
                        let current = ram.get(usize::from(addr)).copied().unwrap_or(0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("${addr:04X} = {current}"))
                                    .monospace()
                                    .size(12.5)
                                    .color(TEXT),
                            );
                            if ui.add(quiet_button("Freeze")).clicked() {
                                freeze = Some((addr, forced.unwrap_or(current)));
                            }
                        });
                    }
                }
            }
        });
        if let Some((addr, value)) = freeze {
            let code = format!("{addr:04X}:{value:02X}");
            let _ = self.add_cheat(format!("RAM ${addr:04X}"), code);
        }
    }

    // ---------------------------------------------------------------------
    // Settings
    // ---------------------------------------------------------------------

    fn draw_settings(&mut self, ui: &mut egui::Ui) {
        self.page(
            ui,
            "Settings",
            "Audio, video, controls and where your data lives.",
            |this, ui| {
                ui.columns(2, |columns| {
                    columns[0].label(RichText::new("AUDIO").font(mono(9.5)).color(FAINT));
                    columns[0].add_space(6.0);
                    card().show(&mut columns[0], |ui| {
                        if ui
                            .checkbox(&mut this.settings.muted, "Mute audio")
                            .changed()
                        {
                            this.settings_dirty = true;
                            this.audio.clear();
                        }
                        let mut volume = this.settings.volume;
                        if ui
                            .add(egui::Slider::new(&mut volume, 0.0..=1.0).text("Master volume"))
                            .changed()
                        {
                            this.settings.volume = volume;
                            this.settings_dirty = true;
                        }
                        let device = if this.audio.is_active() {
                            "Audio device active"
                        } else {
                            "No audio device (silent)"
                        };
                        ui.label(RichText::new(device).font(mono(9.5)).color(FAINT));
                    });

                    columns[0].add_space(16.0);
                    columns[0].label(RichText::new("VIDEO").font(mono(9.5)).color(FAINT));
                    columns[0].add_space(6.0);
                    card().show(&mut columns[0], |ui| {
                        changed(
                            ui.checkbox(
                                &mut this.settings.pixel_aspect,
                                "NES pixel aspect (8:7, 4:3 display)",
                            ),
                            &mut this.settings_dirty,
                        );
                        changed(
                            ui.checkbox(&mut this.settings.integer_scaling, "Integer scaling"),
                            &mut this.settings_dirty,
                        );
                        changed(
                            ui.checkbox(&mut this.settings.show_fps, "Show FPS and frame count"),
                            &mut this.settings_dirty,
                        );
                        changed(
                            ui.checkbox(&mut this.settings.vsync, "VSync (applied on restart)"),
                            &mut this.settings_dirty,
                        );
                        let mut fullscreen = this.settings.fullscreen;
                        if ui
                            .checkbox(&mut fullscreen, "Fullscreen game window")
                            .changed()
                        {
                            let ctx = ui.ctx().clone();
                            this.set_game_fullscreen(&ctx, fullscreen);
                            this.settings_dirty = true;
                        }
                    });

                    columns[1].label(RichText::new("CONTROLS").font(mono(9.5)).color(FAINT));
                    columns[1].add_space(6.0);
                    card().show(&mut columns[1], |ui| {
                        egui::Grid::new("keybindings")
                            .num_columns(3)
                            .spacing([12.0, 8.0])
                            .show(ui, |ui| {
                                for button in Button::ALL {
                                    ui.label(RichText::new(button.label()).size(13.0));
                                    let bound = this
                                        .settings
                                        .key_name(button)
                                        .cloned()
                                        .unwrap_or_else(|| "—".into());
                                    let text = if this.pending_bind == Some(button) {
                                        "press a key…".to_string()
                                    } else {
                                        bound
                                    };
                                    ui.label(RichText::new(text).size(13.0).color(ACCENT));
                                    if ui
                                        .add(quiet_button(if this.pending_bind == Some(button) {
                                            "Cancel"
                                        } else {
                                            "Rebind"
                                        }))
                                        .clicked()
                                    {
                                        this.pending_bind = if this.pending_bind == Some(button) {
                                            None
                                        } else {
                                            Some(button)
                                        };
                                    }
                                    ui.end_row();
                                }
                            });
                        ui.add_space(8.0);
                        hairline(ui);
                        let names = this.pads.names();
                        if names.is_empty() {
                            ui.label(
                                RichText::new(
                                    "No controller detected. Plug in or pair a gamepad and \
                                     it works right away.",
                                )
                                .size(12.0)
                                .color(MUTED),
                            );
                        } else {
                            for (index, name) in names.iter().take(2).enumerate() {
                                ui.label(
                                    RichText::new(format!("Player {}: {}", index + 1, name))
                                        .font(mono(10.5))
                                        .color(ACCENT),
                                );
                            }
                        }
                        ui.label(
                            RichText::new(
                                "Gamepad: D-pad or left stick to move, right face button = A, \
                                 bottom face button = B, Start and Select as labelled. Bumpers \
                                 switch pages and the Home button closes the game window.",
                            )
                            .size(11.0)
                            .color(FAINT),
                        );
                        if ui.add(gentle_button("Restore default keys")).clicked() {
                            this.settings.keymap = Settings::default().keymap;
                            this.settings_dirty = true;
                        }
                    });

                    columns[1].add_space(16.0);
                    columns[1].label(RichText::new("LIBRARY & DATA").font(mono(9.5)).color(FAINT));
                    columns[1].add_space(6.0);
                    card().show(&mut columns[1], |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} ROMs · {} save-state slots in use",
                                this.settings.library.len(),
                                count_slots(this.session.as_ref().map(|s| s.emulator.rom_id))
                            ))
                            .size(12.5),
                        );
                        let config = config_dir()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| "unavailable".into());
                        ui.label(
                            RichText::new(format!("Settings: {config}"))
                                .font(mono(9.5))
                                .color(FAINT),
                        );
                        ui.label(
                            RichText::new("Settings and the library are saved automatically.")
                                .size(11.0)
                                .color(FAINT),
                        );
                    });
                });
            },
        );
    }

    // ---------------------------------------------------------------------
    // Save states
    // ---------------------------------------------------------------------

    fn draw_save_states(&mut self, ui: &mut egui::Ui) {
        self.page(
            ui,
            "Save States",
            "Ten versioned slots per game, stored with the ROM fingerprint.",
            |this, ui| {
                let Some(session) = this.session.as_ref() else {
                    card().show(ui, |ui| {
                        ui.label(RichText::new("No game running").font(semibold(17.0)));
                        ui.label(
                            RichText::new(
                                "Open a game first. States are kept per ROM and can be loaded \
                                 from the Alt+R overlay while you play.",
                            )
                            .size(13.0)
                            .color(MUTED),
                        );
                        if ui.add(accent_button("Import a game")).clicked() {
                            this.open_rom_dialog();
                        }
                    });
                    return;
                };
                let rom_id = session.emulator.rom_id;
                ui.label(
                    RichText::new(format!(
                        "{} — states are versioned and tied to this ROM.",
                        session.title
                    ))
                    .size(13.0)
                    .color(MUTED),
                );
                ui.add_space(10.0);

                for slot in 0..10u8 {
                    let path = state_dir().map(|dir| {
                        dir.join(format!("{rom_id:016x}"))
                            .join(format!("slot-{slot}.json"))
                    });
                    let meta = path.as_ref().and_then(|path| {
                        if path.is_file() {
                            save_state::read_meta(path).ok()
                        } else {
                            None
                        }
                    });

                    let mut save = false;
                    let mut load = false;
                    let mut delete = false;
                    egui::Frame::default()
                        .fill(CARD)
                        .stroke(Stroke::new(1.0, BORDER))
                        .corner_radius(RADIUS)
                        .inner_margin(egui::Margin::symmetric(18, 12))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("{:02}", slot + 1))
                                        .font(mono(13.0))
                                        .color(if meta.is_some() { ACCENT } else { FAINT }),
                                );
                                ui.add_space(8.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(if meta.is_some() {
                                            "Saved state"
                                        } else {
                                            "Empty slot"
                                        })
                                        .size(13.5)
                                        .color(if meta.is_some() { TEXT } else { MUTED }),
                                    );
                                    let note = if let Some(meta) = &meta {
                                        if meta.version == save_state::SAVE_STATE_VERSION {
                                            format!(
                                                "frame {} · saved {}",
                                                meta.frame_count,
                                                relative_time(meta.created_at)
                                            )
                                        } else {
                                            format!(
                                                "unsupported version {} (this build: {})",
                                                meta.version,
                                                save_state::SAVE_STATE_VERSION
                                            )
                                        }
                                    } else {
                                        "Press Save to capture the machine here.".to_string()
                                    };
                                    ui.label(RichText::new(note).font(mono(9.5)).color(FAINT));
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.add(quiet_button("Delete")).clicked() {
                                        delete = true;
                                    }
                                    let can_load = meta
                                        .as_ref()
                                        .map(|m| m.version == save_state::SAVE_STATE_VERSION)
                                        .unwrap_or(false);
                                    ui.add_enabled_ui(can_load, |ui| {
                                        if ui.add(quiet_button("Load")).clicked() {
                                            load = true;
                                        }
                                    });
                                    if ui.add(quiet_button("Save")).clicked() {
                                        save = true;
                                    }
                                });
                            });
                        });
                    ui.add_space(6.0);

                    if save {
                        this.save_slot(slot);
                    }
                    if load {
                        this.load_slot(slot);
                    }
                    if delete {
                        if let Some(path) = &path {
                            let _ = std::fs::remove_file(path);
                        }
                        this.status = Some(StatusMessage {
                            text: format!("Deleted slot {}.", slot + 1),
                            error: false,
                            shown_at: Instant::now(),
                        });
                    }
                }
                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        "States are JSON documents with a version field and a ROM fingerprint. \
                         A state from another ROM or a newer format is rejected with an error.",
                    )
                    .font(mono(9.5))
                    .color(FAINT),
                );
            },
        );
    }

    // ---------------------------------------------------------------------
    // Achievements
    // ---------------------------------------------------------------------

    fn draw_achievements(&mut self, ui: &mut egui::Ui) {
        self.page(
            ui,
            "Achievements",
            "Only generic events that NES Core can verify. No game-specific unlocks.",
            |this, ui| {
                let unlocked = ACHIEVEMENTS
                    .iter()
                    .filter(|definition| this.settings.is_unlocked(definition.id))
                    .count();
                let fraction = unlocked as f32 / ACHIEVEMENTS.len() as f32;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{unlocked} of {}", ACHIEVEMENTS.len()))
                            .font(semibold(26.0))
                            .color(TEXT),
                    );
                    ui.label(RichText::new("unlocked").size(12.0).color(MUTED));
                });
                ui.add_space(10.0);
                let (track, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::hover());
                ui.painter()
                    .rect_filled(track, PILL, Color32::from_white_alpha(12));
                let mut filled = track;
                filled.set_width(track.width() * fraction);
                ui.painter().rect_filled(filled, PILL, ACCENT);
                ui.add_space(20.0);

                for definition in ACHIEVEMENTS {
                    let record = this
                        .settings
                        .achievements
                        .iter()
                        .find(|record| record.id == definition.id);
                    let unlocked = record.is_some();
                    egui::Frame::default()
                        .fill(if unlocked { CARD } else { PANEL })
                        .stroke(Stroke::new(1.0, if unlocked { ACCENT_DIM } else { BORDER }))
                        .corner_radius(RADIUS)
                        .inner_margin(egui::Margin::symmetric(18, 14))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (dot, _) =
                                    ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                ui.painter().rect_filled(
                                    dot,
                                    PILL,
                                    if unlocked { ACCENT } else { BORDER },
                                );
                                ui.add_space(4.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(definition.name)
                                            .font(semibold(15.0))
                                            .color(if unlocked { TEXT } else { MUTED }),
                                    );
                                    ui.label(
                                        RichText::new(definition.description)
                                            .size(12.0)
                                            .color(MUTED),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let note = if let Some(record) = record {
                                        format!("Unlocked {}", relative_time(record.unlocked_at))
                                    } else {
                                        "Locked".to_string()
                                    };
                                    ui.label(
                                        RichText::new(note).font(mono(9.5)).color(if unlocked {
                                            OK
                                        } else {
                                            FAINT
                                        }),
                                    );
                                });
                            });
                        });
                    ui.add_space(8.0);
                }
            },
        );
    }

    // ---------------------------------------------------------------------
    // About
    // ---------------------------------------------------------------------

    fn draw_about(&mut self, ui: &mut egui::Ui) {
        self.page(
            ui,
            "About",
            "An independent NES/Famicom emulator, written in Rust.",
            |_this, ui| {
                ui.label(
                    RichText::new(format!("Version {VERSION} · MIT licensed"))
                        .font(mono(10.0))
                        .color(MUTED),
                );
                ui.add_space(14.0);
                ui.label(
                    RichText::new(
                        "NES Core implements the 2A03 CPU, PPU, APU, controllers, cartridge \
                         mappers and a desktop interface in Rust. It is not affiliated with, \
                         endorsed by, or licensed by Nintendo.",
                    )
                    .size(13.5)
                    .color(TEXT),
                );
                ui.add_space(20.0);
                for (heading, body) in [
                    (
                        "Hardware emulation",
                        "Ricoh 2A03 CPU with the documented instruction set, cycle accounting, \
                         NMI/IRQ and DMA; PPU with background, sprites, scrolling, palettes and \
                         NMI; APU with two pulses, triangle, noise and DMC; two controller ports.",
                    ),
                    (
                        "Cartridges",
                        "iNES and NES 2.0 headers, PRG/CHR mapping, PRG RAM and battery-backed \
                         RAM in memory, and 73 mappers (see the Import page for the list).",
                    ),
                    (
                        "Desktop features",
                        "Sidebar launcher, ROM import and drag-and-drop, a separate game window, \
                         an Alt+R overlay with save states and cheats, rebindable keyboard \
                         controls, gamepad support, audio volume, scaling options, fullscreen, \
                         pause, reset and performance readouts.",
                    ),
                    (
                        "Known limitations",
                        "No rewinding, no netplay and no per-dot mid-scanline raster effects. \
                         MMC5 and VRC6 expansion audio, MMC5 fill mode and PAL timing are \
                         emulated; per-dot raster tricks are not. Some games are not compatible.",
                    ),
                ] {
                    ui.label(RichText::new(heading).font(mono(9.5)).color(ACCENT));
                    ui.add_space(2.0);
                    ui.label(RichText::new(body).size(12.5).color(MUTED));
                    ui.add_space(14.0);
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "No ROMs, BIOS files or commercial artwork are distributed with NES Core.",
                    )
                    .font(mono(9.5))
                    .color(FAINT),
                );
                ui.label(
                    RichText::new("github.com/arpitgoswami/nes-core")
                        .font(mono(9.5))
                        .color(FAINT),
                );
            },
        );
    }

    fn draw_toast(&mut self, ctx: &egui::Context) {
        let Some(status) = self.status.as_ref() else {
            return;
        };
        if status.shown_at.elapsed() > Duration::from_secs(7) {
            self.status = None;
            return;
        }
        let color = if status.error { ERROR } else { OK };
        let text = status.text.clone();
        egui::Area::new(egui::Id::unique("toast"))
            .anchor(Align2::RIGHT_BOTTOM, [-22.0, -20.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::default()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0, color))
                    .corner_radius(RADIUS)
                    .inner_margin(egui::Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(text).size(12.0).color(TEXT));
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("×").color(MUTED)).frame(false),
                                )
                                .clicked()
                            {
                                self.status = None;
                            }
                        });
                    });
            });
        ctx.request_repaint_after(Duration::from_millis(500));
    }
}

impl eframe::App for NesApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_shortcuts(&ctx);
        self.handle_dropped_files(&ctx);
        self.pads.poll();
        let navs = self.pads.take_nav();
        self.handle_pad_nav(navs);
        self.pump(&ctx);

        self.draw_sidebar(ui);
        self.draw_view(ui);
        self.draw_toast(&ctx);
        self.show_game_window(&ctx);

        if self.settings_dirty && self.last_settings_save.elapsed() > Duration::from_secs(2) {
            self.save_settings();
        }

        if let Some(session) = self.session.as_ref().filter(|session| !session.paused) {
            if session.fast_forward {
                ctx.request_repaint();
            } else {
                // Wake just in time for the next emulated frame instead of
                // repainting as fast as possible: this caps the app at the
                // console's frame rate (about 60 FPS) and saves CPU.
                let wait = session.next_wake.clamp(0.0005, 0.017);
                ctx.request_repaint_after(Duration::from_secs_f64(wait));
            }
        } else {
            let idle = if self.pads.available() { 33 } else { 250 };
            ctx.request_repaint_after(Duration::from_millis(idle));
        }
    }
}

fn changed(response: egui::Response, dirty: &mut bool) {
    if response.changed() {
        *dirty = true;
    }
}

fn count_slots(rom_id: Option<u64>) -> usize {
    let Some(rom_id) = rom_id else {
        return 0;
    };
    let Some(dir) = state_dir() else {
        return 0;
    };
    let dir = dir.join(format!("{rom_id:016x}"));
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .path()
                .extension()
                .map(|e| e.to_string_lossy() == "json")
                .unwrap_or(false)
        })
        .count()
}

fn relative_time(timestamp: u64) -> String {
    let now = save_state::now_unix();
    let seconds = now.saturating_sub(timestamp);
    if seconds < 60 {
        "just now".into()
    } else if seconds < 3600 {
        format!("{}m ago", seconds / 60)
    } else if seconds < 86_400 {
        format!("{}h ago", seconds / 3600)
    } else {
        format!("{}d ago", seconds / 86_400)
    }
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut result: String = text.chars().take(max.saturating_sub(1)).collect();
    result.push('…');
    result
}

fn gentle_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).font(mono(10.0)).color(MUTED))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(PILL)
        .min_size(Vec2::new(0.0, 28.0))
}

/// Draws one game tile. The focused tile lifts, glows and turns its title cream.
fn paint_game_tile(
    ui: &mut egui::Ui,
    slot: egui::Rect,
    entry: &LibraryEntry,
    texture: Option<egui::TextureHandle>,
    focus: f32,
) {
    let painter = ui.painter_at(slot.expand(20.0));
    let size = Vec2::new(192.0 + 12.0 * focus, 244.0 + 16.0 * focus);
    let tile = egui::Rect::from_center_size(
        egui::pos2(slot.center().x, slot.top() + 28.0 + size.y / 2.0),
        size,
    );
    let radius = egui::CornerRadius::same(14);

    if focus > 0.02 {
        for layer in 1..=5u8 {
            let grow = f32::from(layer) * 3.0;
            painter.rect_stroke(
                tile.expand(grow),
                egui::CornerRadius::same(14 + layer * 2),
                Stroke::new(
                    2.0,
                    Color32::from_rgba_unmultiplied(
                        255,
                        107,
                        61,
                        ((30 - layer * 5) as f32 * focus) as u8,
                    ),
                ),
                egui::StrokeKind::Outside,
            );
        }
    }

    let accent = artwork::accent_for(entry.rom_id);
    painter.rect_filled(tile, radius, accent.gamma_multiply(0.24));
    if let Some(texture) = texture {
        // Fill the portrait tile from the middle of the landscape cover.
        let aspect = tile.width() / tile.height();
        let source = texture.size_vec2();
        let visible = (aspect / (source.x / source.y)).clamp(0.1, 1.0);
        let u0 = (1.0 - visible) / 2.0;
        painter.image(
            texture.id(),
            tile.shrink(1.0),
            egui::Rect::from_min_max(egui::pos2(u0, 0.0), egui::pos2(u0 + visible, 1.0)),
            Color32::WHITE,
        );
    } else {
        paint_generated_cover(&painter, tile, accent, &entry.title);
    }
    painter.rect_filled(
        tile,
        radius,
        Color32::from_black_alpha((60.0 * (1.0 - focus)) as u8),
    );
    painter.rect_stroke(
        tile,
        radius,
        Stroke::new(
            1.0 + focus,
            Color32::from_white_alpha((22.0 + 90.0 * focus) as u8),
        ),
        egui::StrokeKind::Inside,
    );

    painter.text(
        egui::pos2(tile.center().x, tile.bottom() + 18.0),
        Align2::CENTER_TOP,
        truncate(&entry.title, 24),
        if focus > 0.5 {
            semibold(14.0)
        } else {
            egui::FontId::proportional(12.5)
        },
        if focus > 0.5 { TEXT } else { MUTED },
    );
    if focus > 0.5 {
        painter.text(
            egui::pos2(tile.center().x, tile.bottom() + 38.0),
            Align2::CENTER_TOP,
            "ENTER TO PLAY",
            mono(8.5),
            FAINT,
        );
    }
}

fn paint_cover(
    painter: &egui::Painter,
    rect: egui::Rect,
    texture: Option<&egui::TextureHandle>,
    accent: Color32,
    title: &str,
) {
    let radius = egui::CornerRadius::same(16);
    painter.rect_filled(rect, radius, accent.gamma_multiply(0.30));
    if let Some(texture) = texture {
        painter.image(
            texture.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        paint_generated_cover(painter, rect, accent, title);
    }
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, Color32::from_white_alpha(20)),
        egui::StrokeKind::Inside,
    );
}

fn paint_generated_cover(painter: &egui::Painter, rect: egui::Rect, accent: Color32, title: &str) {
    let radius = egui::CornerRadius::same(16);
    painter.rect_filled(rect, radius, accent.gamma_multiply(0.22));
    for step in 0..10 {
        let radius = rect.width() * (0.30 + step as f32 * 0.045);
        painter.circle_filled(
            egui::pos2(rect.center().x, rect.center().y - rect.height() * 0.04),
            radius,
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 5),
        );
    }
    let initial = title
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    painter.text(
        egui::pos2(rect.center().x, rect.center().y - rect.height() * 0.05),
        Align2::CENTER_CENTER,
        initial,
        semibold((rect.height() * 0.38).clamp(28.0, 96.0)),
        Color32::WHITE,
    );
    painter.text(
        egui::pos2(rect.left() + 16.0, rect.bottom() - 14.0),
        Align2::LEFT_BOTTOM,
        "NES",
        mono(9.0),
        Color32::from_white_alpha(170),
    );
}

fn animated_tint(ctx: &egui::Context, target: Color32) -> Color32 {
    let channel = |name: &str, value: u8| {
        ctx.animate_value_with_time(
            egui::Id::NULL.with(("backdrop-tint", name)),
            f32::from(value),
            0.35,
        )
        .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(
        channel("r", target.r()),
        channel("g", target.g()),
        channel("b", target.b()),
    )
}

fn hint_chip(ui: &mut egui::Ui, key: &str, action: &str) {
    egui::Frame::NONE
        .fill(Color32::from_white_alpha(7))
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(PILL)
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(key).font(mono(9.5)).color(ACCENT));
                ui.label(RichText::new(action).font(mono(9.5)).color(MUTED));
            });
        });
}

fn paint_add_tile(ui: &mut egui::Ui, slot: egui::Rect, hovered: bool) {
    let painter = ui.painter_at(slot.expand(16.0));
    let tile = egui::Rect::from_center_size(
        egui::pos2(slot.center().x, slot.top() + 28.0 + 122.0),
        Vec2::new(192.0, 244.0),
    );
    let radius = egui::CornerRadius::same(14);
    painter.rect_filled(
        tile,
        radius,
        Color32::from_white_alpha(if hovered { 14 } else { 6 }),
    );
    painter.rect_stroke(
        tile,
        radius,
        Stroke::new(
            if hovered { 1.5 } else { 1.0 },
            Color32::from_white_alpha(if hovered { 90 } else { 26 }),
        ),
        egui::StrokeKind::Inside,
    );
    painter.text(
        tile.center() + Vec2::new(0.0, -12.0),
        Align2::CENTER_CENTER,
        "+",
        semibold(44.0),
        if hovered { TEXT } else { MUTED },
    );
    painter.text(
        tile.center() + Vec2::new(0.0, 30.0),
        Align2::CENTER_CENTER,
        "Import a game",
        mono(9.5),
        if hovered { TEXT } else { MUTED },
    );
}
