#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use cursor_app::{App, claude, clipboard};
use eframe::egui;

#[cfg(target_os = "linux")]
use cursor_platform::login as helper;
#[cfg(target_os = "macos")]
use cursor_platform::macos as helper;

fn main() -> eframe::Result {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if std::env::args().any(|a| a == helper::KEEP) {
        let kept = helper::keep_cursors(cursor_platform::data_dir());
        if let Err(e) = kept {
            eprintln!("{e}");
        }
        // Even then: trying over and over wouldn't help.
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    if let Err(e) = cursor_platform::Desktop::new(cursor_platform::data_dir()).refresh_at_login() {
        eprintln!("Couldn't update what starts at login: {e}");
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
            if let Err(e) = cursor_platform::versions::note_app(&cursor_platform::data_dir()) {
                eprintln!("Couldn't note the version for Claude: {e}");
            }
            app.check_helper();
            app.strays.old_dir = cursor_platform::old_data_dir();
            app.updates.live = true;
            app.editor.clipboard = Some(clipboard::image);
            app.add_bundled();
            Ok(Box::new(app))
        }),
    )
}
