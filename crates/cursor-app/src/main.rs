#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use cursor_app::{App, claude, clipboard};
use eframe::egui;

fn main() -> eframe::Result {
    #[cfg(target_os = "macos")]
    if std::env::args().any(|a| a == cursor_platform::macos::KEEP) {
        let kept = cursor_platform::macos::keep_cursors(cursor_platform::data_dir());
        if let Err(e) = kept {
            eprintln!("{e}");
        }
        // Even then: trying over and over wouldn't help.
        return Ok(());
    }
    let icon = include_bytes!("../../../assets/icon.png");
    let icon = eframe::icon_data::from_png_bytes(icon).expect("the icon is a valid PNG");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([980.0, 600.0])
            .with_icon(icon)
            .with_app_id("beadpoint")
            .with_drag_and_drop(true),
        // With vsync a frame waits until the compositor wants one, and Wayland compositors
        // want none from a window on a hidden workspace. The app would then hang there, and
        // Hyprland would say that it isn't responding. `App::update` paces the frames.
        vsync: false,
        ..Default::default()
    };
    eframe::run_native(
        "Beadpoint",
        options,
        Box::new(|cc| {
            cursor_app::style::apply(&cc.egui_ctx);
            let mut app = App::new(cursor_platform::data_dir())?;
            app.link.settings = claude::find_settings();
            app.link.helper = claude::helper();
            if let Err(e) = app.link.carry_over() {
                eprintln!("Couldn't update the connection to Claude: {e}");
            }
            app.editor.clipboard = Some(clipboard::image);
            app.add_bundled();
            Ok(Box::new(app))
        }),
    )
}
