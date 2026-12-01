#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;

use eframe::egui;
use nes_core::settings::Settings;

/// The window and taskbar icon, decoded from the PNG that ships with the app.
fn window_icon() -> egui::IconData {
    match image::load_from_memory(include_bytes!("../assets/icon.png")) {
        Ok(image) => {
            let rgba = image.to_rgba8();
            let (width, height) = rgba.dimensions();
            egui::IconData {
                rgba: rgba.into_raw(),
                width,
                height,
            }
        }
        // A transparent pixel is better than refusing to start.
        Err(_) => egui::IconData {
            rgba: vec![0, 0, 0, 0],
            width: 1,
            height: 1,
        },
    }
}

fn main() -> eframe::Result<()> {
    let settings = Settings::load();
    let mut wgpu_options = eframe::WgpuConfiguration::default();
    wgpu_options.surface.present_mode = if settings.vsync {
        eframe::wgpu::PresentMode::AutoVsync
    } else {
        eframe::wgpu::PresentMode::AutoNoVsync
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1320.0, 860.0])
            .with_min_inner_size([1000.0, 660.0])
            .with_title("NES Core")
            .with_icon(window_icon())
            .with_fullscreen(false),
        wgpu_options,
        ..Default::default()
    };

    eframe::run_native(
        "NES Core",
        options,
        Box::new(move |cc| Ok(Box::new(app::NesApp::new(cc, settings)))),
    )
}
