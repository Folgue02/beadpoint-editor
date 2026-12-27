//! The user's own colours, each with an optional name. Shared by all packages.

use crate::style::colors;
use crate::widgets::{self, icon};
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

type Rgba8 = [u8; 4];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Swatch {
    #[serde(with = "hex_color")]
    pub color: Rgba8,
    #[serde(default)]
    pub name: String,
}

mod hex_color {
    use super::{Rgba8, from_hex, to_hex};
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(c: &Rgba8, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&to_hex(*c))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Rgba8, D::Error> {
        let text = String::deserialize(d)?;
        from_hex(&text).ok_or_else(|| D::Error::custom(format!("{text} is not a colour")))
    }
}

/// `#rrggbb`, with two more digits if it is see-through.
fn to_hex([r, g, b, a]: Rgba8) -> String {
    match a {
        255 => format!("#{r:02x}{g:02x}{b:02x}"),
        _ => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
    }
}
fn from_hex(text: &str) -> Option<Rgba8> {
    let digits = text.strip_prefix('#')?;
    let value = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some((value << 8 | 0xff).to_be_bytes()),
        8 => Some(value.to_be_bytes()),
        _ => None,
    }
}

#[derive(Default)]
pub struct Swatches {
    pub list: Vec<Swatch>,
    file: Option<PathBuf>,
    /// The one whose name is being typed, and what has been typed.
    naming: Option<(usize, String)>,
    /// Something to tell the user.
    pub error: Option<String>,
}

impl Swatches {
    pub fn load(file: PathBuf) -> Self {
        let mut out = Self::default();
        if let Ok(bytes) = std::fs::read(&file) {
            match serde_json::from_slice(&bytes) {
                Ok(list) => out.list = list,
                Err(e) => {
                    // Keep the damaged file: saving would otherwise replace it.
                    let kept = file.with_extension("damaged.json");
                    _ = std::fs::rename(&file, &kept);
                    let kept = kept.display();
                    out.error = Some(format!(
                        "Couldn't read your saved colours ({e}). The file was kept as {kept}"
                    ));
                }
            }
        }
        out.file = Some(file);
        out
    }

    fn save(&mut self) {
        let Some(file) = &self.file else { return };
        let write = || -> std::io::Result<()> {
            let temp = file.with_extension("tmp");
            std::fs::write(&temp, serde_json::to_vec_pretty(&self.list)?)?;
            std::fs::rename(temp, file)
        };
        if let Err(e) = write() {
            self.error = Some(format!("Couldn't save your colours: {e}"));
        }
    }

    /// Add a colour and start naming it. One already there is only renamed.
    fn add(&mut self, color: Rgba8) {
        let found = self.list.iter().position(|s| s.color == color);
        let i = found.unwrap_or(self.list.len());
        if found.is_none() {
            self.list.push(Swatch {
                color,
                name: String::new(),
            });
            self.save();
        }
        self.start_naming(i);
    }

    fn start_naming(&mut self, i: usize) {
        self.naming = Some((i, self.list[i].name.clone()));
    }

    pub fn ui(&mut self, ui: &mut Ui, current: &mut Rgba8) {
        let muted = colors(ui.ctx()).muted;
        ui.horizontal(|ui| {
            ui.colored_label(muted, "My colours");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, icon::PLUS, "Save this colour").clicked() {
                    self.add(*current);
                }
            });
        });
        if self.list.is_empty() {
            ui.colored_label(
                muted,
                "Press + to keep the colour above and give it a name.",
            );
        }
        enum Change {
            Rename,
            Replace,
            Remove,
        }
        let mut change = None;
        for i in 0..self.list.len() {
            if self.naming.as_ref().is_some_and(|(n, _)| *n == i) {
                self.name_field(ui);
                continue;
            }
            let r = row(ui, &self.list[i], *current);
            if r.clicked() {
                *current = self.list[i].color;
            }
            if r.double_clicked() {
                change = Some((i, Change::Rename));
            }
            widgets::show_menu(Popup::context_menu(&r), |ui| {
                if widgets::menu_item(ui, true, icon::TAG, "Name this colour").clicked() {
                    change = Some((i, Change::Rename));
                }
                let replace = "Replace with current colour";
                if widgets::menu_item(ui, true, icon::PAINT_BUCKET, replace).clicked() {
                    change = Some((i, Change::Replace));
                }
                ui.separator();
                if widgets::danger_item(ui, true, icon::TRASH, "Remove colour").clicked() {
                    change = Some((i, Change::Remove));
                }
            });
        }
        match change {
            Some((i, Change::Rename)) => self.start_naming(i),
            Some((i, Change::Replace)) => {
                self.list[i].color = *current;
                self.save();
            }
            Some((i, Change::Remove)) => {
                self.naming = None;
                self.list.remove(i);
                self.save();
            }
            None => {}
        }
    }

    fn name_field(&mut self, ui: &mut Ui) {
        let Some((i, text)) = &mut self.naming else {
            return;
        };
        let i = *i;
        let field = TextEdit::singleline(text)
            .char_limit(40)
            .hint_text("Name, then Enter")
            .margin(vec2(8.0, 5.0))
            .desired_width(f32::INFINITY);
        let id = Id::new("colour_name");
        let r = ui.add(field.id(id));
        r.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, "Colour name"));
        if r.lost_focus() {
            let cancelled = ui.input(|i| i.key_pressed(Key::Escape));
            let name = text.trim().to_owned();
            self.naming = None;
            if !cancelled && self.list[i].name != name {
                self.list[i].name = name;
                self.save();
            }
        } else if !r.has_focus() {
            r.request_focus();
            r.scroll_to_me(None);
        }
    }
}

fn row(ui: &mut Ui, swatch: &Swatch, current: Rgba8) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    let hex = to_hex(swatch.color);
    let label = if swatch.name.is_empty() {
        &hex
    } else {
        &swatch.name
    };
    let selected = swatch.color == current;
    r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, label));
    let text = widgets::row_surface(ui, rect, &r, selected);
    let p = ui.painter();
    let chip = Rect::from_min_size(rect.min + vec2(5.0, 5.0), vec2(26.0, 16.0));
    let [red, green, blue, alpha] = swatch.color;
    // The right half shows how see-through it is.
    let solid = Color32::from_rgb(red, green, blue);
    p.rect_filled(chip, 2.0, colors(ui.ctx()).tile);
    p.rect_filled(
        chip,
        2.0,
        Color32::from_rgba_unmultiplied(red, green, blue, alpha),
    );
    p.rect_filled(chip.with_max_x(chip.center().x), 2.0, solid);
    let line = Stroke::new(1.0, colors(ui.ctx()).outline);
    p.rect_stroke(chip, 2.0, line, StrokeKind::Inside);
    widgets::text_line(ui, label, 13.0, chip.right() + 8.0, rect, text);
    r.on_hover_text(format!("{hex}. Right-click to name, replace or remove."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_saving_and_damage_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("colors.json");
        let mut s = Swatches::load(file.clone());
        s.add([1, 2, 3, 255]);
        s.add([250, 0, 9, 128]);
        s.add([1, 2, 3, 255]);
        s.list[1].name = "Glass".into();
        s.save();
        assert_eq!(s.list.len(), 2, "the same colour is kept once");
        assert_eq!(Swatches::load(file.clone()).list, s.list);

        std::fs::write(&file, "[{\"color\":\"red\"}]").unwrap();
        let damaged = Swatches::load(file);
        assert!(damaged.list.is_empty() && damaged.error.is_some());
        assert!(dir.path().join("colors.damaged.json").exists());
    }
}
