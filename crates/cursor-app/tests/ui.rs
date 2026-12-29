//! Drives the real UI offscreen: no window opens, and nothing is applied to the desktop.

use cursor_app::App;
use cursor_app::app::{Action, Screen};
use cursor_app::editor::Tool;
use cursor_app::packages::Selected;
use cursor_app::swatches::Swatch;
use cursor_core::activity::{self, Kind};
use cursor_core::bitmap::Patch;
use cursor_core::{
    Cursor, Library, Package, Role, import, library, package, windows_pack, xcursor,
};
use cursor_platform::Desktop;
use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Theme, accesskit, vec2};
use egui_kittest::{Harness, HarnessBuilder, kittest::Queryable};
use tempfile::TempDir;

struct Ui {
    h: Harness<'static, App>,
    tmp: TempDir,
}

/// On the packages screen, as the app opens.
fn start(prepare: impl FnOnce(&Library)) -> Ui {
    start_with(Harness::builder(), prepare)
}
/// Editing a new package.
fn start_editing() -> Ui {
    let mut ui = start(|_| {});
    ui.click("New package");
    assert_eq!(ui.h.state().screen, Screen::Editor);
    ui
}

/// Render as the real app does; kittest's own renderer smooths every texture.
fn start_rendered(prepare: impl FnOnce(&Library)) -> Ui {
    let state = egui_kittest::wgpu::create_render_state(egui_kittest::wgpu::default_wgpu_setup());
    let options = egui_wgpu::RendererOptions::default();
    *state.renderer.write() = egui_wgpu::Renderer::new(&state.device, state.target_format, options);
    let renderer = egui_kittest::wgpu::WgpuTestRenderer::from_render_state(state);
    start_with(Harness::builder().renderer(renderer), prepare)
}

fn start_with(builder: HarnessBuilder<App>, prepare: impl FnOnce(&Library)) -> Ui {
    start_in(tempfile::tempdir().unwrap(), builder, prepare)
}

fn start_in(tmp: TempDir, builder: HarnessBuilder<App>, prepare: impl FnOnce(&Library)) -> Ui {
    prepare(&Library::open(tmp.path().join("library")).unwrap());
    let app = App::new(tmp.path().into()).unwrap();
    start_app(tmp, app, builder)
}

fn start_app(tmp: TempDir, app: App, builder: HarnessBuilder<App>) -> Ui {
    let mut h = builder.with_size(vec2(1360.0, 820.0)).build_state(
        |ctx, app: &mut App| {
            if ctx.cumulative_pass_nr() == 0 {
                cursor_app::style::apply(ctx);
            }
            app.ui(ctx);
        },
        app,
    );
    h.run_steps(3);
    Ui { h, tmp }
}

impl Ui {
    fn click_first(&mut self, label: &str, role: accesskit::Role) {
        self.h
            .get_all_by_role_and_label(role, label)
            .next()
            .unwrap()
            .click();
        self.h.run_steps(3);
    }
    fn right_click(&mut self, label: &str) {
        self.h.get_by_label(label).click_secondary();
        self.h.run_steps(3);
    }
    fn click(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.h.run_steps(3);
    }
    /// Screen position of a pixel's centre, for a fitted canvas.
    fn pixel(&self, x: i32, y: i32) -> Pos2 {
        let area: Rect = self.h.get_by_label("Canvas").rect();
        let size = self.h.state().doc.size as f32;
        let zoom = ((area.size() - vec2(32.0, 32.0)).min_elem() / size).floor();
        let min = area.center().round() - vec2(size, size) * zoom / 2.0;
        min + vec2(x as f32 + 0.5, y as f32 + 0.5) * zoom
    }
    fn drag(&mut self, from: (i32, i32), to: (i32, i32), button: PointerButton) {
        let (a, b) = (self.pixel(from.0, from.1), self.pixel(to.0, to.1));
        self.press_and_release(a, b, button);
    }
    fn drag_with(&mut self, from: (i32, i32), to: (i32, i32), modifiers: Modifiers) {
        for (at, pressed) in [(from, true), (to, false)] {
            self.button(at, PointerButton::Secondary, pressed, modifiers);
        }
    }
    /// Go to a pixel, then press or let go.
    fn button(&mut self, at: (i32, i32), button: PointerButton, pressed: bool, m: Modifiers) {
        let pos = self.pixel(at.0, at.1);
        self.h.input_mut().modifiers = m;
        self.h.hover_at(pos);
        self.h.run_steps(1);
        self.h.input_mut().modifiers = m;
        self.h.event(Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: m,
        });
        self.h.run_steps(1);
        self.h.input_mut().modifiers = Modifiers::NONE;
    }
    fn press_and_release(&mut self, a: Pos2, b: Pos2, button: PointerButton) {
        self.h.hover_at(a);
        self.h.run_steps(1);
        for (pos, pressed) in [(a, true), (b, false)] {
            self.h.hover_at(pos);
            self.h.run_steps(1);
            let modifiers = Modifiers::NONE;
            self.h.event(Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            });
            self.h.run_steps(1);
        }
    }
    fn at(&self, x: i32, y: i32) -> [u8; 4] {
        self.h.state().doc.bitmap().unwrap().get(x, y).unwrap()
    }
    fn shot(&mut self, name: &str) {
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("shots");
        std::fs::create_dir_all(&dir).unwrap();
        self.h
            .render()
            .unwrap()
            .save(dir.join(format!("{name}.png")))
            .unwrap();
    }
}

#[cfg(windows)]
fn windows_package() -> Package {
    let mut p = import::package_from_path(std::path::Path::new(r"C:\Windows\Cursors")).unwrap();
    p.name = "Windows sample".into();
    p.author = "Microsoft".into();
    p
}

const BLACK: [u8; 4] = [0, 0, 0, 255];
const CLEAR: [u8; 4] = [0; 4];

#[test]
fn draw_erase_and_undo() {
    let mut ui = start_editing();
    ui.drag((2, 2), (9, 2), PointerButton::Primary);
    assert_eq!([ui.at(2, 2), ui.at(6, 2), ui.at(9, 2)], [BLACK; 3]);
    ui.drag_with((5, 2), (6, 2), Modifiers::SHIFT);
    assert_eq!(
        [ui.at(4, 2), ui.at(5, 2), ui.at(6, 2)],
        [BLACK, CLEAR, CLEAR]
    );
    // Each stroke is one undo step.
    ui.h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    ui.h.run_steps(2);
    assert_eq!(ui.at(5, 2), BLACK);
    ui.click("Undo");
    assert_eq!(ui.at(2, 2), CLEAR);
    ui.h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    ui.h.run_steps(2);
    assert_eq!(ui.at(2, 2), BLACK);
}

#[test]
fn a_right_drag_measures_and_changes_nothing() {
    let mut ui = start_editing();
    ui.drag((2, 2), (9, 2), PointerButton::Primary);
    let before = ui.h.state().doc.bitmap().cloned();
    let right = PointerButton::Secondary;
    ui.button((3, 2), right, true, Modifiers::NONE);
    let to = ui.pixel(8, 6);
    ui.h.hover_at(to);
    ui.h.run_steps(1);
    assert_eq!(ui.h.state().editor.ruler(), Some([(3, 2), (8, 6)]));
    ui.button((8, 6), right, false, Modifiers::NONE);
    assert_eq!(ui.h.state().editor.ruler(), None);
    assert_eq!(ui.h.state().doc.bitmap().cloned(), before);
    // It isn't a step to undo either.
    ui.click("Undo");
    assert_eq!(ui.at(2, 2), CLEAR);
}

#[test]
fn shape_tools_and_hotspot() {
    let mut ui = start_editing();
    ui.click("Rectangle");
    ui.drag((4, 4), (10, 12), PointerButton::Primary);
    assert_eq!(
        [ui.at(4, 4), ui.at(10, 12), ui.at(7, 7)],
        [BLACK, BLACK, CLEAR]
    );
    ui.h.state_mut().editor.color = [255, 0, 0, 255];
    ui.click("Fill");
    ui.drag((7, 7), (7, 7), PointerButton::Primary);
    assert_eq!([ui.at(9, 11), ui.at(0, 0)], [[255, 0, 0, 255], CLEAR]);
    ui.h.key_press(Key::V);
    ui.h.run_steps(2);
    ui.drag((0, 0), (3, 1), PointerButton::Primary);
    assert_eq!([ui.at(7, 5), ui.at(4, 4)], [BLACK, CLEAR]);
    ui.h.key_press(Key::H);
    ui.h.run_steps(2);
    assert_eq!(ui.h.state().editor.tool, Tool::Hotspot);
    ui.drag((7, 5), (7, 5), PointerButton::Primary);
    let doc = &ui.h.state().doc;
    let hotspot = doc.cursor().unwrap().variant(32).unwrap().hotspot;
    assert_eq!((hotspot.x, hotspot.y), (7, 5));
}

#[test]
fn states_frames_and_saving() {
    let mut ui = start_editing();
    ui.click("Busy");
    assert!(ui.h.state().doc.cursor().is_none());
    ui.click("Draw a new one");
    ui.click("Add frame");
    ui.drag((1, 1), (1, 1), PointerButton::Primary);
    let c = ui.h.state().doc.cursor().unwrap().clone();
    assert_eq!((c.frame_count(), ui.h.state().doc.frame), (2, 1));
    // Drawing on the copy must leave the first frame alone.
    assert_eq!(c.frame(32, 0).unwrap().get(1, 1), Some(CLEAR));
    assert_eq!(c.frame(32, 1).unwrap().get(1, 1), Some(BLACK));

    ui.click("Save");
    ui.click("Save package");
    ui.click("Save");
    assert!(!ui.h.state().doc.dirty);
    let (saved, _) = Library::open(ui.tmp.path().join("library"))
        .unwrap()
        .load()
        .unwrap();
    assert_eq!(saved.len(), 1, "saving twice must update, not duplicate");
    assert_eq!(saved[0].package, ui.h.state().doc.package);
}

#[test]
fn leaving_the_editor_asks_about_unsaved_work() {
    let mut other = Package::named("Other");
    other.cursors.insert(Role::Link, Cursor::blank(32));
    let mut ui = start(|l| _ = l.add(&other).unwrap());
    assert_eq!(ui.h.state().screen, Screen::Packages);
    ui.click("Edit");
    // Nothing changed: no question.
    ui.click("Packages");
    assert_eq!(ui.h.state().screen, Screen::Packages);

    ui.click("Edit");
    ui.drag((1, 1), (1, 1), PointerButton::Primary);
    ui.click("Packages");
    ui.click("Cancel");
    assert_eq!((ui.h.state().screen, ui.at(1, 1)), (Screen::Editor, BLACK));
    ui.click("Packages");
    ui.click("Discard");
    assert_eq!(ui.h.state().screen, Screen::Packages);
    assert_eq!(ui.h.state().entries[0].package, other);

    ui.click("Edit");
    ui.drag((1, 1), (1, 1), PointerButton::Primary);
    ui.click("Packages");
    ui.click("Save changes");
    assert_eq!(ui.h.state().screen, Screen::Packages);
    assert_ne!(ui.h.state().entries[0].package, other);

    let path = ui.h.state().entries[0].path.clone();
    ui.click("More");
    ui.click("Delete...");
    assert!(path.exists());
    ui.click("Delete");
    assert!(!path.exists());
}

#[test]
fn details_dialog_and_saving_when_leaving() {
    let mut ui = start_editing();
    let type_author = |ui: &mut Ui| {
        ui.click("Package menu");
        ui.click("Name, author and image...");
        ui.h.get_by_label("Author").focus();
        ui.h.run_steps(1);
        // Typing must not trigger the editor's one-letter tool shortcuts.
        ui.h.get_by_label("Author").type_text("Bee");
        ui.h.run_steps(2);
    };
    type_author(&mut ui);
    ui.click("Cancel");
    assert_eq!(ui.h.state().doc.package.author, "");
    assert!(!ui.h.state().doc.dirty);
    type_author(&mut ui);
    ui.click("Done");
    assert_eq!(ui.h.state().doc.package.author, "Bee");
    assert!(ui.h.state().doc.dirty);

    // A package that was never saved is named first, then we leave.
    ui.click("Packages");
    ui.click("Save changes");
    assert_eq!(ui.h.state().screen, Screen::Editor);
    ui.click("Save package");
    assert_eq!(ui.h.state().screen, Screen::Packages);
    let path = ui.h.state().entries[0].path.clone();
    assert_eq!(ui.h.state().selected, Some(Selected::Entry(path)));
}

#[test]
fn arrows_switch_frames_and_states_or_move_a_selection() {
    let mut ui = start_editing();
    let press = |ui: &mut Ui, key| {
        ui.h.key_press(key);
        ui.h.run_steps(2);
    };
    ui.drag((5, 5), (5, 5), PointerButton::Primary);
    ui.click("Add frame");
    press(&mut ui, Key::ArrowLeft);
    press(&mut ui, Key::ArrowLeft);
    assert_eq!(ui.h.state().doc.frame, 0);
    press(&mut ui, Key::ArrowRight);
    press(&mut ui, Key::ArrowRight);
    assert_eq!(ui.h.state().doc.frame, 1);
    press(&mut ui, Key::ArrowDown);
    assert_eq!(ui.h.state().doc.role, Role::Link);
    press(&mut ui, Key::ArrowUp);
    press(&mut ui, Key::ArrowUp);
    assert_eq!(ui.h.state().doc.role, Role::Arrow);

    ui.click("Select");
    ui.drag((4, 4), (6, 6), PointerButton::Primary);
    press(&mut ui, Key::ArrowDown);
    assert_eq!((ui.h.state().doc.role, ui.at(5, 6)), (Role::Arrow, BLACK));
    press(&mut ui, Key::Escape);
    press(&mut ui, Key::ArrowDown);
    assert_eq!(ui.h.state().doc.role, Role::Link);
}

#[test]
fn theme_choice_is_remembered() {
    let mut ui = start_editing();
    ui.h.ctx.set_theme(Theme::Dark);
    ui.h.run_steps(2);
    for (label, theme) in [
        ("Light theme", Theme::Light),
        ("Dark theme", Theme::Dark),
        ("Light theme", Theme::Light),
    ] {
        ui.click("Settings");
        ui.click(label);
        assert_eq!(ui.h.ctx.theme(), theme);
        ui.click("Close");
    }
    let again = start_in(ui.tmp, Harness::builder(), |_| {});
    assert_eq!(again.h.ctx.theme(), Theme::Light);
}

#[test]
fn stepper_toggle_and_size_menus_work() {
    let mut ui = start_editing();
    ui.click("Hotspot");
    ui.click("Increase hotspot x");
    ui.click("Increase hotspot x");
    ui.click("Decrease hotspot x");
    let x = |ui: &Ui| {
        ui.h.state()
            .doc
            .cursor()
            .unwrap()
            .variant(32)
            .unwrap()
            .hotspot
            .x
    };
    assert_eq!(x(&ui), 1);
    ui.click("Undo");
    assert_eq!(x(&ui), 2, "each click is one undo step");
    ui.click("Pixel grid");
    assert!(!ui.h.state().editor.grid);
    ui.click("Add a size");
    ui.click("48 x 48");
    assert_eq!(ui.h.state().doc.size, 48);
    ui.click("32");
    assert_eq!(ui.h.state().doc.size, 32);
    ui.right_click("48");
    ui.click("Remove 48 x 48");
    let sizes: Vec<u32> = ui.h.state().doc.cursor().unwrap().sizes().collect();
    assert_eq!(sizes, [32]);
}

#[test]
fn a_new_size_can_start_empty_or_as_a_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let desktop = || Desktop::pretend(tmp.path().into(), "new-size");
    let app = App::with_desktop(tmp.path().into(), desktop()).unwrap();
    let mut ui = start_app(tempfile::tempdir().unwrap(), app, Harness::builder());
    ui.click("New package");
    ui.drag((2, 2), (9, 2), PointerButton::Primary);
    let clear = |ui: &Ui, size| {
        let c = ui.h.state().doc.cursor().unwrap();
        c.frame(size, 0).unwrap().is_clear()
    };
    let old = ui.h.state().doc.bitmap().cloned();

    ui.click("Add a size");
    ui.click("An empty drawing");
    ui.click("64 x 64");
    assert!(ui.h.query_by_label("64 x 64").is_none(), "the menu closes");
    assert!(ui.h.state().doc.size == 64 && clear(&ui, 64));
    // The size that was open shows through, and drawing over it leaves it alone.
    let app = ui.h.state();
    let c = app.doc.cursor().unwrap();
    assert!(app.editor.backdrop);
    assert_eq!(app.editor.backdrop_of(c, 64), Some(32));

    // Until something is drawn, the desktop doesn't get it.
    ui.click("Apply at 64 px");
    let applied = desktop().current().unwrap();
    assert!(
        !applied.cursors[&Role::Arrow]
            .frame(64, 0)
            .is_some_and(|f| f.is_clear())
    );

    ui.drag((20, 20), (30, 20), PointerButton::Primary);
    assert!(!clear(&ui, 64));
    let c = ui.h.state().doc.cursor().unwrap();
    assert_eq!(c.frame(32, 0).cloned(), old);

    ui.click("Add a size");
    ui.click("A copy of 32");
    ui.click("128 x 128");
    assert_eq!(ui.at(8, 8), BLACK);
    assert_eq!(ui.at(80, 80), CLEAR);
    let app = ui.h.state();
    let c = app.doc.cursor().unwrap();
    assert_eq!(app.editor.backdrop_of(c, 128), Some(32));
    ui.click("Behind: 32");
    ui.click("Show 64 behind");
    ui.click("Behind: 64");
}

#[test]
fn pasted_images_can_be_resized() {
    // Red on the left, black on the right.
    fn image() -> Option<Patch> {
        let row = [[255, 0, 0, 255], BLACK].map(|c| [c; 50].concat()).concat();
        Patch::from_rgba(100, 50, row.repeat(50))
    }
    let red = [255, 0, 0, 255];
    let mut ui = start_editing();
    ui.h.state_mut().editor.clipboard = Some(image);
    ui.drag((0, 0), (31, 0), PointerButton::Primary);
    // All that the toolkit tells of Ctrl+V when there is only an image to paste.
    ui.h.event(Event::Key {
        key: Key::V,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    });
    for _ in 0..200 {
        if ui.h.state().editor.tool == Tool::Select {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        ui.h.run_steps(1);
    }
    ui.h.run_steps(2);
    // Shrunk to fit, in the middle.
    let _ = ui.h.get_by_label("32 x 16");
    assert_eq!([ui.at(0, 8), ui.at(31, 23)], [red, BLACK]);
    assert_eq!([ui.at(0, 7), ui.at(0, 24)], [CLEAR; 2]);

    // From the square outside the bottom right corner, to half the size.
    let corner = ui.pixel(31, 23) + vec2(15.0, 15.0);
    let to = corner - (ui.pixel(16, 8) - ui.pixel(0, 0));
    ui.press_and_release(corner, to, PointerButton::Primary);
    ui.h.run_steps(2);
    let _ = ui.h.get_by_label("16 x 8");
    assert_eq!([ui.at(2, 9), ui.at(13, 14)], [red, BLACK]);
    assert_eq!([ui.at(16, 8), ui.at(20, 20)], [CLEAR; 2]);
    // What was under it comes back.
    assert_eq!(ui.at(20, 0), BLACK);

    // Undo goes back to the larger one, which can still be moved or resized.
    ui.click("Undo");
    let _ = ui.h.get_by_label("32 x 16");
    ui.click("Redo");
    let _ = ui.h.get_by_label("16 x 8");
    ui.h.key_press(Key::ArrowDown);
    ui.h.run_steps(2);
    assert_eq!([ui.at(2, 8), ui.at(2, 16)], [CLEAR, red]);
    for _ in 0..3 {
        ui.click("Undo");
    }
    assert_eq!(ui.at(5, 12), CLEAR);
    assert!(ui.h.query_by_label("32 x 16").is_none());

    // Pressing V by itself is only a shortcut.
    ui.h.key_press(Key::V);
    ui.h.run_steps(3);
    assert_eq!(ui.h.state().editor.tool, Tool::Move);
}

#[test]
fn select_copy_cut_paste_and_move() {
    let mut ui = start_editing();
    let red = [255, 0, 0, 255];
    let undo_steps = |ui: &mut Ui, n: usize| {
        for _ in 0..n {
            ui.h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
            ui.h.run_steps(1);
        }
    };
    let clipboard = |ui: &mut Ui, e: Event| {
        ui.h.event(e);
        ui.h.run_steps(2);
    };
    ui.drag((2, 2), (4, 2), PointerButton::Primary);
    ui.h.state_mut().editor.color = red;
    ui.drag((10, 2), (12, 2), PointerButton::Primary);

    ui.h.key_press(Key::Num7);
    ui.h.run_steps(2);
    assert_eq!(ui.h.state().editor.tool, Tool::Select);
    ui.drag((1, 1), (5, 4), PointerButton::Primary);
    clipboard(&mut ui, Event::Copy);
    clipboard(&mut ui, Event::Paste("anything".into()));
    // Drag the pasted copy across the red line and off it again.
    ui.drag((2, 2), (10, 2), PointerButton::Primary);
    assert_eq!([ui.at(2, 2), ui.at(10, 2)], [BLACK, BLACK]);
    ui.drag((10, 2), (10, 8), PointerButton::Primary);
    assert_eq!(
        [ui.at(10, 2), ui.at(12, 8), ui.at(2, 2)],
        [red, BLACK, BLACK]
    );

    // Keyboard: nudge, then delete.
    ui.h.key_press(Key::ArrowDown);
    ui.h.run_steps(2);
    assert_eq!([ui.at(12, 8), ui.at(12, 9)], [CLEAR, BLACK]);
    ui.h.key_press(Key::Delete);
    ui.h.run_steps(2);
    assert_eq!(ui.at(12, 9), CLEAR);
    undo_steps(&mut ui, 2);
    assert_eq!(ui.at(12, 8), BLACK);

    // Ctrl+A, cut, and paste into another state.
    ui.h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    ui.h.run_steps(2);
    clipboard(&mut ui, Event::Cut);
    assert!(
        ui.h.state()
            .doc
            .bitmap()
            .unwrap()
            .data()
            .iter()
            .all(|v| *v == 0)
    );
    ui.h.key_press(Key::PageDown);
    ui.h.run_steps(2);
    assert_eq!(ui.h.state().doc.role, Role::Link);
    ui.click("Draw a new one");
    clipboard(&mut ui, Event::Paste("anything".into()));
    assert_eq!([ui.at(2, 2), ui.at(10, 2)], [BLACK, red]);
}

#[test]
fn a_selection_moved_off_the_edge_comes_back_whole() {
    let mut ui = start_editing();
    ui.drag((2, 2), (4, 2), PointerButton::Primary);
    ui.h.key_press(Key::M);
    ui.h.run_steps(2);
    ui.drag((2, 2), (4, 3), PointerButton::Primary);
    for key in [Key::ArrowLeft, Key::ArrowRight] {
        for _ in 0..4 {
            ui.h.key_press(key);
            ui.h.run_steps(1);
        }
    }
    assert_eq!([ui.at(2, 2), ui.at(3, 2), ui.at(4, 2)], [BLACK; 3]);
    // Clicking elsewhere only deselects.
    ui.drag((20, 20), (20, 20), PointerButton::Primary);
    ui.h.key_press(Key::Delete);
    ui.h.run_steps(2);
    assert_eq!(ui.at(3, 2), BLACK);
}

#[test]
fn keys_change_tools_frames_and_zoom() {
    let mut ui = start_editing();
    let press = |ui: &mut Ui, key| {
        ui.h.key_press(key);
        ui.h.run_steps(2);
    };
    for (key, tool) in [
        (Key::Num3, Tool::Fill),
        (Key::Num9, Tool::Hotspot),
        (Key::B, Tool::Pencil),
    ] {
        press(&mut ui, key);
        assert_eq!(ui.h.state().editor.tool, tool);
    }
    ui.click("Add frame");
    press(&mut ui, Key::Comma);
    assert_eq!(ui.h.state().doc.frame, 0);
    press(&mut ui, Key::Period);
    assert_eq!(ui.h.state().doc.frame, 1);
    press(&mut ui, Key::F1);
    // Shortcuts must not reach the editor behind the window.
    press(&mut ui, Key::Num3);
    assert_eq!(ui.h.state().editor.tool, Tool::Pencil);
    ui.click("Close");
    press(&mut ui, Key::Num3);
    assert_eq!(ui.h.state().editor.tool, Tool::Fill);
}

#[test]
fn selection_flips_in_place() {
    let mut ui = start_editing();
    ui.drag((2, 2), (2, 2), PointerButton::Primary);
    ui.drag((20, 2), (20, 2), PointerButton::Primary);
    ui.click("Select");
    ui.drag((2, 2), (6, 4), PointerButton::Primary);
    ui.click("Flip across");
    assert_eq!(
        [ui.at(2, 2), ui.at(6, 2), ui.at(20, 2)],
        [CLEAR, BLACK, BLACK]
    );
    ui.click("Flip down");
    assert_eq!([ui.at(6, 2), ui.at(6, 4)], [CLEAR, BLACK]);
    ui.click("Delete selection");
    assert_eq!([ui.at(6, 4), ui.at(20, 2)], [CLEAR, BLACK]);
    for _ in 0..3 {
        ui.click("Undo");
    }
    assert_eq!([ui.at(2, 2), ui.at(6, 2)], [BLACK, CLEAR]);
}

#[test]
fn frames_play_reorder_and_delete() {
    let mut ui = start_editing();
    ui.click("Add frame");
    ui.click("Add frame");
    ui.drag((1, 1), (1, 1), PointerButton::Primary);
    let marked = |ui: &Ui| {
        let c = ui.h.state().doc.cursor().unwrap().clone();
        let mark = |i: &usize| c.frame(32, *i).unwrap().get(1, 1) == Some(BLACK);
        (0..c.frame_count()).filter(mark).collect::<Vec<_>>()
    };
    assert_eq!(marked(&ui), [2]);

    // Drag the last frame in front of the first.
    let from = ui.h.get_by_label("Frame 3").rect().center();
    let to = ui.h.get_by_label("Frame 1").rect().left_center();
    ui.press_and_release(from, to, PointerButton::Primary);
    assert_eq!((marked(&ui), ui.h.state().doc.frame), (vec![0], 0));
    ui.click("Undo");
    assert_eq!(marked(&ui), [2], "a move is one undo step");

    ui.click("Play");
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..60 {
        ui.h.run_steps(1);
        seen.insert(ui.h.state().doc.frame);
    }
    assert_eq!(seen.len(), 3);
    ui.click("Stop");
    let frame = ui.h.state().doc.frame;
    ui.h.run_steps(30);
    assert_eq!(ui.h.state().doc.frame, frame);

    ui.right_click("Frame 3");
    ui.click("Delete frame");
    assert_eq!(ui.h.state().doc.cursor().unwrap().frame_count(), 2);
    assert!(marked(&ui).is_empty());
}

#[test]
fn menu_items_touch() {
    let mut ui = start_editing();
    ui.click("Variants");
    let rect = |name| ui.h.get_by_label(name).rect();
    let (above, below) = (rect("Recolour..."), rect("Rename this variant..."));
    assert_eq!(above.bottom(), below.top());
}

#[test]
fn state_menu_copies_between_states() {
    let mut ui = start_editing();
    ui.drag((3, 3), (3, 3), PointerButton::Primary);
    ui.click("State options");
    ui.click("Copy cursor");
    ui.right_click("Text");
    ui.click("Paste cursor");
    assert_eq!((ui.h.state().doc.role, ui.at(3, 3)), (Role::Text, BLACK));
    ui.click("State options");
    ui.click("Clear this state");
    assert!(ui.h.state().doc.cursor().is_none());
}

#[test]
fn packages_can_be_searched_selected_and_duplicated() {
    let mut ui = start(|l| {
        for name in ["Alpha", "Beta"] {
            let mut p = Package::named(name);
            p.cursors.insert(Role::Arrow, Cursor::blank(32));
            l.add(&p).unwrap();
        }
    });
    ui.click("Beta, 1 cursor");
    let beta = ui.h.state().entries[1].path.clone();
    assert_eq!(ui.h.state().selected, Some(Selected::Entry(beta.clone())));
    ui.click("More");
    ui.click("Duplicate");
    assert_eq!(ui.h.state().entries.len(), 3);
    assert_ne!(ui.h.state().selected, Some(Selected::Entry(beta)));

    // A right click works on the package under the pointer, not the one selected.
    ui.right_click("Alpha, 1 cursor");
    let alpha = ui.h.state().entries[0].path.clone();
    assert_eq!(ui.h.state().selected, Some(Selected::Entry(alpha)));
    ui.click("Duplicate");
    let names = ui.h.state().entries.iter().map(|e| e.package.name.as_str());
    assert_eq!(names.filter(|n| *n == "Alpha copy").count(), 1);

    ui.h.get_by_label("Search packages").focus();
    ui.h.run_steps(1);
    ui.h.get_by_label("Search packages").type_text("alp");
    ui.h.run_steps(2);
    assert!(ui.h.query_by_label("Alpha, 1 cursor").is_some());
    assert!(ui.h.query_by_label("Beta, 1 cursor").is_none());
}

#[test]
fn every_state_is_in_view_at_the_smallest_window() {
    let mut ui = start_editing();
    ui.h.set_size(vec2(980.0, 600.0));
    ui.h.run_steps(3);
    let frames = ui.h.get_by_label("Play").rect().top();
    for role in Role::ALL {
        // "Move" is also a tool, and both should be in view.
        for row in ui.h.get_all_by_label(role.label()) {
            let bottom = row.rect().bottom();
            assert!(bottom <= frames, "{} is cut off", role.label());
        }
    }
}

#[test]
fn drawing_changes_every_size_unless_told_not_to() {
    let tmp = tempfile::tempdir().unwrap();
    let desktop = || Desktop::pretend(tmp.path().into(), "all-sizes");
    let (app_side, check) = (desktop(), desktop());
    let mut p = Package::named("Plain");
    let mut c = Cursor::blank(32);
    c.add_size(128);
    // A detail that only the large one has.
    c.frame_mut(128, 0).unwrap().set(101, 101, [5, 5, 5, 255]);
    p.cursors.insert(Role::Arrow, c);
    let l = Library::open(tmp.path().join("library")).unwrap();
    l.add(&p).unwrap();
    check.set_pixel_size(128).unwrap();
    let app = App::with_desktop(tmp.path().into(), app_side).unwrap();
    let mut ui = start_app(tempfile::tempdir().unwrap(), app, Harness::builder());
    ui.click("Edit");
    // It opens at the size the pointer has.
    assert_eq!(ui.h.state().doc.size, 128);
    ui.click("32");
    ui.click("Apply at 32 px");
    assert!(check.is_applied());
    assert_eq!(check.pixel_size(), Some(32));
    ui.click("128");
    ui.click("Apply at 128 px");
    assert_eq!(check.pixel_size(), Some(128));
    ui.h.state_mut().doc.size = 32;
    let red = [255, 0, 0, 255];
    let get = |ui: &Ui, size, x, y| {
        let c = ui.h.state().doc.cursor().unwrap();
        c.frame(size, 0).unwrap().get(x, y).unwrap()
    };
    ui.h.state_mut().doc.change_bitmap(|b| b.set(2, 3, red));
    assert_eq!((get(&ui, 128, 8, 12), get(&ui, 128, 11, 15)), (red, red));
    assert_eq!(get(&ui, 128, 12, 12), [0; 4]);
    assert_eq!(get(&ui, 128, 101, 101), [5, 5, 5, 255]);

    // Something dragged over the detail and on leaves it as it was.
    let doc = &mut ui.h.state_mut().doc;
    doc.checkpoint();
    doc.amend_bitmap(|b| b.set(25, 25, red));
    doc.amend_bitmap(|b| {
        b.set(25, 25, [0; 4]);
        b.set(28, 25, red);
    });
    doc.amend_hotspot(4, 5);
    assert_eq!(get(&ui, 128, 101, 101), [5, 5, 5, 255]);
    assert_eq!(get(&ui, 128, 112, 100), red);
    let spot = |ui: &Ui| {
        ui.h.state()
            .doc
            .cursor()
            .unwrap()
            .variant(128)
            .unwrap()
            .hotspot
    };
    assert_eq!((spot(&ui).x, spot(&ui).y), (16, 20));
    ui.h.state_mut().doc.undo();
    assert_eq!((spot(&ui).x, get(&ui, 128, 112, 100)), (0, [0; 4]));

    ui.h.run_steps(2);
    ui.click("Edit all sizes");
    ui.h.state_mut().doc.change_bitmap(|b| b.set(9, 9, red));
    assert_eq!((get(&ui, 32, 9, 9), get(&ui, 128, 36, 36)), (red, [0; 4]));
}

#[test]
fn ctrl_plus_zooms_the_canvas_not_the_app() {
    let mut ui = start_editing();
    let press = |ui: &mut Ui, key| {
        ui.h.key_press_modifiers(Modifiers::COMMAND, key);
        ui.h.run_steps(3);
    };
    press(&mut ui, Key::Plus);
    let once = ui.h.state().editor.zoom().unwrap();
    press(&mut ui, Key::Equals);
    assert!(ui.h.state().editor.zoom().unwrap() > once);
    press(&mut ui, Key::Minus);
    press(&mut ui, Key::Num0);
    assert_eq!(ui.h.state().editor.zoom(), None);
    assert_eq!(ui.h.ctx.zoom_factor(), 1.0);
}

#[test]
fn own_colours_are_named_used_and_remembered() {
    let mut ui = start_editing();
    let sea = [10, 120, 200, 255];
    ui.h.state_mut().editor.color = sea;
    ui.click("Save this colour");
    // Letters that are also tool shortcuts must go into the name.
    ui.h.get_by_label("Colour name").type_text("Big sea");
    ui.h.run_steps(2);
    ui.h.key_press(Key::Enter);
    ui.h.run_steps(3);
    assert_eq!(ui.h.state().editor.tool, Tool::Pencil);
    ui.h.state_mut().editor.color = BLACK;
    ui.h.run_steps(2);
    ui.click("Big sea");
    assert_eq!(ui.h.state().editor.color, sea);

    let mut again = start_in(ui.tmp, Harness::builder(), |_| {});
    again.click("New package");
    assert_eq!(again.h.state().editor.swatches.list[0].name, "Big sea");
    again.right_click("Big sea");
    again.click("Remove colour");
    assert!(again.h.state().editor.swatches.list.is_empty());
}

#[test]
fn package_images_survive_editing() {
    let mut p = Package::named("Pictured");
    p.cursors.insert(Role::Arrow, Cursor::blank(32));
    let mut ui = start(|l| _ = l.add(&p).unwrap());
    let path = ui.h.state().entries[0].path.clone();
    let icon = std::sync::Arc::new(cursor_core::Bitmap::new(64));
    ui.h.state_mut()
        .set_image(&path, Some(icon.clone()))
        .unwrap();
    ui.h.run_steps(2);
    ui.click("Edit");
    ui.drag((1, 1), (1, 1), PointerButton::Primary);
    ui.click("Save");
    assert_eq!(ui.h.state().entries[0].package.icon, Some(icon));
    ui.click("Packages");
    ui.click("More");
    ui.click("Remove image");
    assert_eq!(ui.h.state().entries[0].package.icon, None);
}

#[test]
fn drop_import_and_export_round_trip() {
    let mut ui = start(|_| {});
    let files = tempfile::tempdir().unwrap();
    let mut p = Package::named("Dropped");
    p.cursors.insert(Role::Text, Cursor::blank(48));
    let pack = files.path().join(format!("x.{}", package::EXTENSION));
    library::export(&p, &pack).unwrap();
    ui.h.state_mut().import_dropped(&pack);
    ui.h.run_steps(2);
    assert_eq!(ui.h.state().entries[0].package, p);

    let folder = windows_pack::export_folder(&p, files.path()).unwrap();
    ui.h.state_mut().import_dropped(&folder);
    assert_eq!(ui.h.state().entries.len(), 2);
    let theme = xcursor::export_folder(&p, files.path()).unwrap();
    ui.h.state_mut().import_dropped(&theme);
    assert_eq!(ui.h.state().entries.len(), 3);
    assert_eq!(ui.h.state().entries[2].package.cursors.len(), 1);
    // Without a package open, a single cursor starts one.
    ui.h.state_mut().import_dropped(&folder.join("text.cur"));
    assert_eq!(ui.h.state().screen, Screen::Editor);
    assert!(ui.h.state().doc.cursor().unwrap().sizes().count() == 5);

    std::fs::write(files.path().join("bad.cur"), b"junk").unwrap();
    ui.h.state_mut()
        .import_dropped(&files.path().join("bad.cur"));
    ui.h.run_steps(2);
    assert!(ui.h.state().status().is_some());
}

// Keep all rendering in this one test: creating several GPU devices at once
// crashes some graphics drivers.
#[cfg(windows)]
#[test]
fn screenshots_with_real_cursors() {
    let mut mini = Package::named("A small pack with quite a long name that must not overflow");
    mini.cursors.insert(Role::Arrow, Cursor::blank(32));
    for (theme, label) in [("dark", "Dark theme"), ("light", "Light theme")] {
        let mut ui = start_rendered(|l| {
            let mut pictured = windows_package();
            let picture = std::path::Path::new(r"C:\Windows\Cursors\aero_busy_xl.ani");
            pictured.icon = import::picture_from_file(picture).ok().map(Into::into);
            l.add(&pictured).unwrap();
            l.add(&mini).unwrap();
        });
        let path = ui.h.state().entries[1].path.clone();
        ui.h.state_mut().request(Action::Edit(path.clone()));
        ui.h.run_steps(3);
        ui.click("Settings");
        ui.click(label);
        ui.click("Close");
        ui.click("Busy");
        ui.h.key_press(Key::Num7);
        ui.h.run_steps(2);
        ui.drag((8, 8), (20, 18), PointerButton::Primary);
        let own = [
            ([41, 151, 242, 255], "Sea"),
            ([255, 111, 97, 255], "Coral"),
            ([20, 20, 40, 120], ""),
        ];
        for (color, name) in own {
            let name = name.into();
            ui.h.state_mut()
                .editor
                .swatches
                .list
                .push(Swatch { color, name });
        }
        ui.h.state_mut().editor.color = own[1].0;
        ui.h.run_steps(3);
        ui.shot(&format!("{theme}_editor"));
        for _ in 0..3 {
            ui.h.key_press_modifiers(Modifiers::COMMAND, Key::Plus);
            ui.h.run_steps(2);
        }
        ui.shot(&format!("{theme}_zoomed"));
        ui.h.key_press(Key::Num0);
        ui.h.run_steps(2);
        ui.h.set_size(vec2(980.0, 600.0));
        ui.h.run_steps(5);
        ui.shot(&format!("{theme}_small"));
        ui.h.set_size(vec2(1360.0, 820.0));
        ui.h.run_steps(5);
        ui.click("State options");
        ui.h.run_steps(20);
        ui.shot(&format!("{theme}_state_menu"));
        ui.h.key_press(Key::Escape);
        ui.h.run_steps(2);
        ui.click("Package menu");
        ui.h.run_steps(20);
        ui.shot(&format!("{theme}_menu"));
        ui.click("Name, author and image...");
        ui.shot(&format!("{theme}_details"));
        ui.click("Cancel");
        ui.click("Package menu");
        ui.click("Preview all cursors");
        ui.shot(&format!("{theme}_preview"));
        ui.h.state_mut().editor.swatches.list.clear();
        ui.drag((1, 1), (1, 1), PointerButton::Primary);
        ui.h.key_press(Key::Num1);
        ui.h.run_steps(2);
        ui.drag((1, 1), (3, 3), PointerButton::Primary);
        ui.click("Packages");
        ui.h.run_steps(5);
        ui.shot(&format!("{theme}_unsaved"));
        ui.click("Discard");
        ui.h.state_mut().selected = Some(Selected::Entry(path.clone()));
        ui.h.run_steps(3);
        ui.shot(&format!("{theme}_packages"));
        ui.click("More");
        ui.h.run_steps(20);
        ui.shot(&format!("{theme}_more"));
        ui.h.state_mut().request(Action::Delete(path.clone()));
        ui.h.run_steps(3);
        ui.shot(&format!("{theme}_confirm"));
        ui.click("Cancel");
        ui.h.state_mut().add_bundled();
        ui.h.run_steps(2);
        ui.click("Paws, 3 variants by Beadpoint");
        ui.shot(&format!("{theme}_included"));
        ui.click("Variant Black cat");
        ui.shot(&format!("{theme}_variant"));
        let l = Library::open(ui.tmp.path().join("library")).unwrap();
        let path = l.path_of("paws");
        let mut p = l.load().unwrap().0.into_iter().find(|e| e.path == path);
        let p = &mut p.as_mut().unwrap().package;
        // Claude makes two iterations, and starts on a third.
        let dir = ui.tmp.path().to_owned();
        let say = |kind, text: &str| activity::add(&dir, kind, "paws", text).unwrap();
        say(Kind::Looked, "Read how to draw cursors");
        let blank = Cursor::blank(32);
        for (role, step, done) in [
            (
                Role::Help,
                "A shorter tail",
                "Rounder paw, and a softer brown outline",
            ),
            (
                Role::Move,
                "Thinner arrows",
                "Shorter tail on the question mark",
            ),
        ] {
            p.style_mut(0).insert(role, blank.clone());
            l.work(p, &path).unwrap();
            say(Kind::Changed, step);
            say(Kind::Looked, "Looked at the result");
            let n = l.finish(&path, done).unwrap();
            say(Kind::Finished, &format!("Iteration {n} is ready: {done}"));
        }
        ui.h.state_mut().check_library();
        ui.h.run_steps(5);
        assert_eq!(ui.h.state().screen, Screen::Claude);
        ui.shot(&format!("{theme}_iterations"));
        p.style_mut(0).remove(&Role::Person);
        l.work(p, &path).unwrap();
        say(Kind::Changed, "Trying it without the person cursor");
        ui.h.state_mut().check_library();
        ui.h.run_steps(5);
        ui.h.set_size(vec2(980.0, 600.0));
        ui.h.run_steps(5);
        ui.shot(&format!("{theme}_iterations_small"));
        ui.click("Show Iteration 1");
        ui.shot(&format!("{theme}_iterations_older"));
        ui.h.set_size(vec2(1360.0, 820.0));
        ui.h.run_steps(5);
        ui.click("Packages");
        ui.click("Neon, 3 variants by Beadpoint");
        ui.click("Edit with Claude");
        ui.h.run_steps(3);
        ui.shot(&format!("{theme}_claude_picked"));
        ui.click("Packages");
        say(Kind::Finished, "Ready");
        ui.h.state_mut().check_library();
        ui.click("Make with Claude");
        ui.h.run_steps(3);
        ui.shot(&format!("{theme}_claude_new"));
        ui.click("Packages");
        ui.h.state_mut().link.helper =
            Some(r"C:\Users\someone\AppData\Local\Programs\Beadpoint\beadpoint-mcp.exe".into());
        ui.h.state_mut().request(Action::Connection);
        ui.h.run_steps(3);
        ui.shot(&format!("{theme}_claude_missing"));
        ui.click("Close");
        ui.h.state_mut().link.settings = Some(ui.tmp.path().join("claude.json"));
        ui.h.state_mut().request(Action::Connection);
        ui.h.run_steps(3);
        ui.shot(&format!("{theme}_claude"));
        ui.click("Connect to Claude");
        ui.click("Other ways to connect");
        ui.h.run_steps(20);
        ui.shot(&format!("{theme}_claude_restart"));
        ui.h.set_size(vec2(980.0, 600.0));
        ui.h.run_steps(5);
        ui.shot(&format!("{theme}_claude_small"));
        ui.h.set_size(vec2(1360.0, 820.0));
        ui.h.run_steps(5);
        ui.click("Close");
        ui.click("Edit");
        ui.click("Variants");
        ui.h.run_steps(20);
        ui.shot(&format!("{theme}_variant_menu"));
        ui.click("Add a variant...");
        ui.h.run_steps(5);
        ui.shot(&format!("{theme}_variant_add"));
        ui.click("Cancel");
        ui.click("Variants");
        ui.click("Recolour...");
        ui.h.run_steps(3);
        let open = ui.h.state_mut().recoloring.as_mut().unwrap();
        open.recolor.swaps[0].to = Some([40, 70, 160]);
        open.recolor.hue = 60.0;
        ui.h.run_steps(5);
        ui.shot(&format!("{theme}_recolour"));
        ui.h.set_size(vec2(980.0, 600.0));
        ui.h.run_steps(5);
        ui.shot(&format!("{theme}_recolour_small"));
        ui.h.set_size(vec2(1360.0, 820.0));
        ui.h.run_steps(3);
        ui.click("New colour 1");
        ui.h.run_steps(20);
        ui.shot(&format!("{theme}_recolour_pick"));
    }
}

#[test]
fn included_packages_are_complete_and_added_once() {
    let mut mine = Package::named("Classic");
    mine.author = "Me".into();
    let mut ui = start(|l| _ = l.add(&mine).unwrap());
    ui.h.state_mut().add_bundled();
    ui.h.run_steps(2);
    let included = cursor_app::bundled::PACKAGES;
    assert_eq!(ui.h.state().entries.len(), included.len());
    for e in &ui.h.state().entries {
        // One that the user already had keeps their version.
        if e.package.name == "Classic" {
            assert_eq!(e.package.author, "Me");
        } else {
            assert!(e.package.style_count() > 1);
            for style in 0..e.package.style_count() {
                assert_eq!(e.package.style(style).len(), Role::ALL.len());
            }
        }
    }

    ui.click("Paws, 3 variants by Beadpoint");
    ui.click("More");
    ui.click("Delete...");
    ui.click("Delete");
    // The next start must not bring it back.
    ui.h.state_mut().add_bundled();
    let left = &ui.h.state().entries;
    assert_eq!(left.len(), included.len() - 1);
    assert!(left.iter().all(|e| e.package.name != "Paws"));
}

#[test]
fn variants_are_added_edited_picked_and_deleted() {
    let mut p = Package::named("Duo");
    p.cursors.insert(Role::Arrow, Cursor::blank(32));
    let mut ui = start(|l| _ = l.add(&p).unwrap());
    let name = |ui: &mut Ui, item: &str, name: &str, accept: &str| {
        ui.click("Variants");
        ui.click(item);
        // Letters that are also tool shortcuts must go into the name.
        ui.h.get_by_label("Variant name").type_text(name);
        ui.h.run_steps(2);
        ui.click(accept);
    };
    ui.click("Edit");
    name(&mut ui, "Add a variant...", "Big pen", "Add variant");
    assert_eq!(ui.h.state().doc.style(), 1);
    assert_eq!(ui.h.state().editor.tool, Tool::Pencil);
    ui.drag((3, 3), (3, 3), PointerButton::Primary);
    assert_eq!(ui.at(3, 3), BLACK);

    // The first variant is untouched, and undo goes back to where the change was.
    ui.click("Variants");
    ui.click("Original");
    assert_eq!((ui.h.state().doc.style(), ui.at(3, 3)), (0, [0; 4]));
    ui.click("Undo");
    assert_eq!((ui.h.state().doc.style(), ui.at(3, 3)), (1, [0; 4]));
    ui.click("Redo");
    assert_eq!(ui.at(3, 3), BLACK);
    ui.click("Save");
    ui.click("Packages");

    // Back on the list, that variant is still picked; editing opens the picked one.
    ui.click("Variant Original");
    ui.click("Edit");
    assert_eq!(ui.h.state().doc.style(), 0);
    ui.click("Packages");
    ui.click("Variant Big pen");
    ui.click("Edit");
    assert_eq!((ui.h.state().doc.style(), ui.at(3, 3)), (1, BLACK));

    ui.click("Variants");
    ui.click("Delete this variant...");
    ui.click("Cancel");
    assert_eq!(ui.h.state().doc.package.style_count(), 2);
    ui.click("Variants");
    ui.click("Delete this variant...");
    ui.click("Delete");
    assert_eq!(ui.h.state().doc.package.style_count(), 1);
    assert_eq!(ui.at(3, 3), [0; 4]);
    // Only now is it gone from the saved package.
    assert_eq!(ui.h.state().entries[0].package.style_count(), 2);
    ui.click("Save");
    assert_eq!(ui.h.state().entries[0].package, p);
}

#[test]
fn recolouring_adds_a_variant_or_changes_this_one() {
    let red = [200, 0, 0, 255];
    let mut p = Package::named("Plain");
    for role in [Role::Arrow, Role::Link] {
        let mut c = Cursor::blank(32);
        let b = c.frame_mut(32, 0).unwrap();
        (0..8).for_each(|y| b.line((0, y), (7, y), 1, red));
        c.add_size(64);
        p.cursors.insert(role, c);
    }
    let mut ui = start(|l| _ = l.add(&p).unwrap());
    let open = |ui: &mut Ui| {
        ui.click("Variants");
        ui.click("Recolour...");
    };
    ui.click("Edit");
    open(&mut ui);
    // The slider can be moved with the arrow keys, without leaving the frame or state.
    ui.h.get_by_label("Hue").focus();
    ui.h.run_steps(2);
    for _ in 0..3 {
        ui.h.key_press(Key::ArrowRight);
        ui.h.run_steps(1);
    }
    fn recoloring(ui: &mut Ui) -> &mut cursor_app::recolor::Recoloring {
        ui.h.state_mut().recoloring.as_mut().unwrap()
    }
    assert_eq!(recoloring(&mut ui).recolor.hue, 3.0);
    recoloring(&mut ui).recolor.hue = 120.0;
    ui.h.get_by_label("Variant name").focus();
    ui.h.run_steps(1);
    ui.h.get_by_label("Variant name").type_text("Green");
    ui.h.run_steps(2);
    ui.click("Add variant");
    let green = [0, 200, 0, 255];
    let (doc, link) = (&ui.h.state().doc, Role::Link);
    assert_eq!((doc.style(), doc.package.style_label(1)), (1, "Green"));
    assert_eq!(doc.package.cursors, p.cursors);
    for size in [32, 64] {
        assert_eq!(
            doc.cursors()[&link].frame(size, 0).unwrap().get(2, 2),
            Some(green)
        );
    }

    // In place, it is a single step to undo.
    open(&mut ui);
    ui.click("Change this variant");
    recoloring(&mut ui).recolor.swaps[0].to = Some([1, 2, 3]);
    ui.h.run_steps(2);
    ui.click("Recolour");
    let colors = |ui: &Ui| {
        let set = ui.h.state().doc.cursors().values();
        set.map(|c| c.frame(32, 0).unwrap().get(2, 2).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(colors(&ui), [[1, 2, 3, 255]; 2]);
    ui.click("Undo");
    assert_eq!(colors(&ui), [green; 2]);
    ui.click("Redo");
    assert_eq!(colors(&ui), [[1, 2, 3, 255]; 2]);

    open(&mut ui);
    ui.click("Cancel");
    assert_eq!(colors(&ui), [[1, 2, 3, 255]; 2]);
}

#[test]
fn pointer_size_is_set_beside_the_packages() {
    let tmp = tempfile::tempdir().unwrap();
    // A stand-in, so the real pointer keeps its size.
    let desktop = || Desktop::pretend(tmp.path().into(), "pointer-size");
    let (app_side, check) = (desktop(), desktop());
    Library::open(tmp.path().join("library"))
        .unwrap()
        .add(&Package::named("Plain"))
        .unwrap();
    let app = App::with_desktop(tmp.path().into(), app_side).unwrap();
    let mut ui = start_app(tempfile::tempdir().unwrap(), app, Harness::builder());
    ui.click("Increase pointer size");
    ui.click("Increase pointer size");
    assert_eq!(check.pointer_size(), Some(3));
    assert_eq!(ui.h.state().status(), Some("Pointer size is now 3"));
    ui.h.get_by_label("64 px");
    ui.click("Normal");
    assert_eq!(check.pointer_size(), Some(1));

    // It is there for the original cursors too.
    ui.click("My original cursors, On your desktop now");
    ui.click("Increase pointer size");
    assert_eq!(check.pointer_size(), Some(2));
    ui.click("Decrease pointer size");

    // A drag sets it only once let go.
    let at = ui.h.get_by_label("32 px").rect().left_center() - vec2(45.0, 0.0);
    ui.h.drag_at(at);
    ui.h.run_steps(2);
    ui.h.hover_at(at + vec2(60.0, 0.0));
    ui.h.run_steps(3);
    assert_eq!(check.pointer_size(), Some(1));
    ui.h.drop_at(at + vec2(60.0, 0.0));
    ui.h.run_steps(3);
    assert!(check.pointer_size() > Some(1));
}

#[cfg(target_os = "linux")]
#[test]
fn cursors_can_be_kept_after_login() {
    use cursor_platform::AtLogin;
    let tmp = tempfile::tempdir().unwrap();
    let desktop = || Desktop::pretend(tmp.path().into(), "login");
    let check = desktop();
    let mut package = Package::named("Plain");
    package.cursors.insert(Role::Arrow, Cursor::blank(32));
    check.apply(&package).unwrap();
    let state = egui_kittest::wgpu::create_render_state(egui_kittest::wgpu::default_wgpu_setup());
    let renderer = egui_kittest::wgpu::WgpuTestRenderer::from_render_state(state);
    let app = App::with_desktop(tmp.path().into(), desktop()).unwrap();
    let mut ui = start_app(
        tempfile::tempdir().unwrap(),
        app,
        Harness::builder().renderer(renderer),
    );
    ui.h.set_size(vec2(980.0, 600.0));
    ui.h.run_steps(2);
    ui.click("Settings");
    ui.click("Keep my cursors after login");
    assert_eq!(check.at_login(), AtLogin::Waiting);
    ui.h.get_by_label("It starts the next time you log in.");
    ui.click("Set them now");
    ui.h.get_by_label("Your cursors are set");
    ui.shot("settings");
    ui.click("Keep my cursors after login");
    assert_eq!(check.at_login(), AtLogin::Off);
    ui.click("Close");
    assert!(ui.h.query_by_label("Theme").is_none());
}

/// The library as Claude's helper sees it, and a small package in it.
fn shared(ui: &Ui) -> (Library, Package, std::path::PathBuf) {
    let l = Library::open(ui.tmp.path().join("library")).unwrap();
    let entry = l.load().unwrap().0.remove(0);
    (l, entry.package, entry.path)
}

fn say(ui: &Ui, kind: Kind, package: &str, text: &str) {
    activity::add(ui.tmp.path(), kind, package, text).unwrap();
}
fn look(ui: &mut Ui) {
    ui.h.state_mut().check_library();
    ui.h.run_steps(3);
}

#[test]
fn an_open_package_follows_claude() {
    let mut p = Package::named("Plain");
    p.cursors.insert(Role::Arrow, Cursor::blank(32));
    let mut ui = start(|l| _ = l.add(&p).unwrap());
    ui.click("Edit");
    ui.click("Link");
    let (l, mut p, path) = shared(&ui);
    let mut work = |ui: &mut Ui, role| {
        p.cursors.insert(role, Cursor::blank(32));
        l.work(&p, &path).unwrap();
        say(ui, Kind::Changed, "plain", "Something");
        look(ui);
    };
    work(&mut ui, Role::Text);
    let doc = &ui.h.state().doc;
    assert_eq!((doc.package.cursors.len(), doc.role), (2, Role::Link));
    assert!(!doc.dirty);
    // The editor stays open.
    assert_eq!(ui.h.state().screen, Screen::Editor);
    assert_eq!(ui.h.state().status(), Some("Claude: Something"));

    // Unsaved work stays, and Claude's is kept as an iteration.
    ui.click("Draw a new one");
    ui.h.state_mut().doc.change_bitmap(|b| b.set(1, 1, [9; 4]));
    work(&mut ui, Role::Wait);
    assert!(ui.h.state().doc.dirty);
    ui.h.state_mut().request(Action::Save);
    let (l, now, path) = shared(&ui);
    assert!(now.cursors.contains_key(&Role::Link) && !now.cursors.contains_key(&Role::Wait));
    let all = l.iterations(&path);
    let notes: Vec<_> = all.iter().map(|v| v.note.text.as_str()).collect();
    assert_eq!(notes, ["Before Claude", "Not finished"]);
    assert!(
        l.iteration(&path, 1)
            .unwrap()
            .cursors
            .contains_key(&Role::Wait)
    );
}

#[test]
fn iterations_are_tried_on_the_desktop() {
    let tmp = tempfile::tempdir().unwrap();
    // A stand-in, so the real cursors stay.
    let desktop = || Desktop::pretend(tmp.path().into(), "iterations");
    let (app_side, check) = (desktop(), desktop());
    let l = Library::open(tmp.path().join("library")).unwrap();
    let mut p = Package::named("Plain");
    let path = l.add_working(&p).unwrap();
    for role in [Role::Arrow, Role::Link] {
        p.cursors.insert(role, Cursor::blank(32));
        l.work(&p, &path).unwrap();
        l.finish(&path, "Better").unwrap();
    }
    let app = App::with_desktop(tmp.path().into(), app_side).unwrap();
    let mut ui = start_app(tempfile::tempdir().unwrap(), app, Harness::builder());
    ui.click("Plain, 2 cursors");
    // Claude was here before.
    activity::add(tmp.path(), Kind::Finished, "plain", "Ready").unwrap();
    ui.h.state_mut().check_library();
    ui.h.run_steps(3);
    assert!(!check.is_applied());
    ui.click("Apply to desktop");
    assert!(check.is_applied());
    assert_eq!(check.current().unwrap().cursors.len(), 2);

    // An earlier one can be tried without going back to it.
    ui.click("Show Iteration 1");
    ui.click("Apply to desktop");
    let said = "Applied \"Plain\", iteration 1, to your desktop";
    assert_eq!(ui.h.state().status(), Some(said));
    assert_eq!(check.current().unwrap().cursors.len(), 1);
    assert_eq!(l.current(&path), Some(2));
}

#[test]
fn claudes_screen_opens_and_compares_iterations() {
    let mut p = Package::named("Plain");
    p.cursors.insert(Role::Arrow, Cursor::blank(32));
    let mut ui = start(|l| _ = l.add(&p).unwrap());
    let (l, _, path) = shared(&ui);

    say(&ui, Kind::Looked, "", "Read how to draw cursors");
    look(&mut ui);
    assert_eq!(ui.h.state().screen, Screen::Claude);
    ui.h.get_by_label("Claude is working");
    ui.h.get_by_label("Make a new package");
    let mut round = |ui: &mut Ui, role, n: u32| {
        p.cursors.insert(role, Cursor::blank(32));
        l.work(&p, &path).unwrap();
        say(ui, Kind::Changed, "plain", "Drew it");
        look(ui);
        ui.h.get_by_label("Show In progress");
        assert_eq!(l.finish(&path, "Better").unwrap(), n);
        say(ui, Kind::Finished, "plain", "It is ready");
        look(ui);
        ui.h.get_by_label("Your turn");
        assert!(ui.h.query_by_label("Show In progress").is_none());
        ui.h.get_by_label("1 cursor is different");
    };
    round(&mut ui, Role::Link, 1);
    round(&mut ui, Role::Text, 2);

    // Any two can be compared.
    ui.click_first("Compare with", accesskit::Role::Button);
    ui.click("Before Claude");
    ui.h.get_by_label("2 cursors are different");
    ui.click("Show Iteration 1");
    ui.h.get_by_label("1 cursor is different");

    // Go on from the first: nothing is lost, and Claude sees it as the package.
    let button = ui.h.get_all_by_label("Go on from this one").last().unwrap();
    button.click();
    ui.h.run_steps(3);
    assert_eq!(l.current(&path), Some(1));
    assert_eq!(ui.h.state().entries[0].package.cursors.len(), 2);
    assert_eq!(l.iterations(&path).len(), 3);
    round(&mut ui, Role::Wait, 3);

    ui.h.get_all_by_label("Copy").last().unwrap().click();
    ui.h.run_steps(3);
    assert_eq!(ui.h.state().entries.len(), 2);

    // Once left, it stays closed while Claude goes on, but is a click away.
    ui.click("Packages");
    say(&ui, Kind::Looked, "plain", "Looked again");
    look(&mut ui);
    assert_eq!(ui.h.state().screen, Screen::Packages);
    assert_eq!(ui.h.state().status(), Some("Claude: Looked again"));
    ui.click("Edit with Claude");
    assert_eq!(ui.h.state().screen, Screen::Claude);
}

#[test]
fn claudes_screen_is_about_the_package_you_picked() {
    let mut ui = start(|l| {
        for name in ["Fire", "Ice"] {
            l.add(&Package::named(name)).unwrap();
        }
        let path = l.add_working(&Package::named("Older")).unwrap();
        l.finish(&path, "Done").unwrap();
    });
    // Claude finished something else a while ago.
    let step = r#"[{"when":5,"kind":"finished","package":"older","text":"It is ready"}]"#;
    std::fs::write(activity::file(ui.tmp.path()), step).unwrap();
    ui.h.state_mut().request(Action::LeaveClaude);
    look(&mut ui);
    let stem = |ui: &Ui| {
        let path = ui.h.state().studio.path.clone()?;
        Some(path.file_stem()?.to_str()?.to_owned())
    };
    let open = |ui: &Ui| activity::last_open(ui.tmp.path());
    if ui.h.state().screen == Screen::Claude {
        ui.click("Packages");
    }

    ui.click("Ice, 0 cursors");
    ui.click("Edit with Claude");
    assert_eq!(stem(&ui).as_deref(), Some("ice"));
    assert_eq!(open(&ui).as_deref(), Some("ice"));
    ui.h.get_by_label("Ready for Claude");
    assert!(ui.h.query_by_label("It is ready").is_none());
    ui.click("Copy a message to start");
    ui.h.get_by_label("Copied, now paste it");

    // Another can be picked right there.
    ui.click("Choose a package");
    ui.click("Fire");
    assert_eq!(stem(&ui).as_deref(), Some("fire"));
    assert_eq!(open(&ui).as_deref(), Some("fire"));

    // Work on another package is offered, not forced.
    say(&ui, Kind::Changed, "ice", "Colder");
    look(&mut ui);
    assert_eq!(stem(&ui).as_deref(), Some("fire"));
    ui.click("Show it");
    assert_eq!(stem(&ui).as_deref(), Some("ice"));
    ui.h.get_by_label("Claude is working");

    // A new one starts empty, and follows Claude once it begins.
    say(&ui, Kind::Finished, "ice", "Ice is ready");
    look(&mut ui);
    ui.click("Packages");
    ui.click("Make with Claude");
    assert_eq!(stem(&ui), None);
    ui.h.get_by_label("Make a new package");
    say(&ui, Kind::Looked, "", "Read how to draw cursors");
    look(&mut ui);
    assert_eq!(stem(&ui), None);
    say(&ui, Kind::Changed, "fire", "Hotter");
    look(&mut ui);
    assert_eq!(stem(&ui).as_deref(), Some("fire"));
}

#[test]
fn the_claude_window_explains_itself_and_packs_the_helper() {
    let mut ui = start(|_| {});
    ui.click("Make with Claude");
    // In a test there is no helper beside the program.
    assert!(ui.h.query_by_label("Copy command").is_none());
    let helper = ui.tmp.path().join("helper.exe");
    std::fs::write(&helper, b"program").unwrap();
    ui.h.state_mut().link.helper = Some(helper.clone());
    ui.h.run_steps(3);
    ui.h.get_by_label("Claude for desktop isn't installed");
    ui.click("Close");
    // A stand-in for Claude's own settings.
    let settings = ui.tmp.path().join("claude.json");
    ui.h.state_mut().link.settings = Some(settings.clone());
    ui.click("Make with Claude");
    ui.click("Connect to Claude");
    ui.h.get_by_label("Restart Claude to finish");
    // As when only the app was built again. The button leads to the explanation.
    ui.h.state_mut().link.outdated = true;
    ui.click("Close");
    ui.click("Make with Claude");
    ui.h.get_by_label("Claude's helper is of another version");
    assert!(
        std::fs::read_to_string(&settings)
            .unwrap()
            .contains("helper.exe")
    );
    ui.click("Disconnect");
    ui.h.get_by_label("Not connected");
    assert!(
        !std::fs::read_to_string(&settings)
            .unwrap()
            .contains("helper.exe")
    );

    ui.click("Other ways to connect");
    ui.h.run_steps(20);
    ui.click("Copy command");
    ui.h.get_by_label("Copied");

    let file = cursor_app::claude::extension(&helper).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap();
    let manifest: serde_json::Value =
        serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap();
    let entry = manifest["server"]["entry_point"].as_str().unwrap();
    let command = &manifest["server"]["mcp_config"]["command"];
    assert_eq!(command, &format!("${{__dirname}}/{entry}"));
    assert_eq!(zip.by_name(entry).unwrap().size(), 7);
    zip.by_name("icon.png").unwrap();
}

#[test]
fn what_is_new_can_be_taken_or_put_aside() {
    let mut ui = start_rendered(|_| {});
    ui.h.set_size(vec2(980.0, 600.0));
    let old = tempfile::tempdir().unwrap();
    let there = Library::open(old.path().join("library")).unwrap();
    let named = |name: &str| Package {
        name: name.into(),
        ..Default::default()
    };
    there.add(&named("Glass Classic")).unwrap();
    there.add(&named("Teal Gloss")).unwrap();
    let app = ui.h.state_mut();
    app.strays.old_dir = Some(old.path().into());
    app.updates.heard("v99.0.0");
    app.check_library();
    ui.h.run_steps(3);
    ui.h.get_by_label_contains("Beadpoint 99.0.0 is available");
    ui.shot("news");
    ui.click("Bring them over");
    assert_eq!(
        ui.h.state().status(),
        Some("Brought over Glass Classic, Teal Gloss")
    );
    assert_eq!(ui.h.state().entries.len(), 2);
    assert!(ui.h.query_by_label("Bring them over").is_none());

    // The switch hides it too.
    for shown in [false, true] {
        ui.click("Settings");
        ui.click("Look for new versions");
        ui.click("Close");
        assert_eq!(ui.h.query_by_label("Get it").is_some(), shown);
    }
    ui.click("Skip this version");
    assert!(ui.h.query_by_label("Get it").is_none());
}

#[test]
fn a_step_by_an_older_helper_is_noticed() {
    let mut ui = start(|_| {});
    let write = |version: &str, when: u64| {
        let step = activity::Step {
            when,
            kind: Kind::Changed,
            package: String::new(),
            text: "Drew".into(),
            version: version.into(),
        };
        let bytes = serde_json::to_vec(&[step]).unwrap();
        std::fs::write(activity::file(ui.tmp.path()), bytes).unwrap();
    };
    write("", 1);
    ui.h.state_mut().check_library();
    assert!(ui.h.state().link.saw_other);
    assert!(ui.h.state().status().unwrap().contains("another version"));
    write(cursor_platform::VERSION, 2000);
    ui.h.state_mut().check_library();
    assert!(!ui.h.state().link.saw_other);
}
