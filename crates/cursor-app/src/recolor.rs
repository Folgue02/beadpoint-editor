//! The window that recolours a whole variant, with a live preview.

use crate::art::Art;
use crate::style::colors;
use crate::widgets::{self, icon};
use cursor_core::{Cursor, CursorSet, recolor::Recolor};
use eframe::egui::*;
use std::collections::BTreeMap;

pub struct Recoloring {
    pub recolor: Recolor,
    /// Leave the variant as it is, and add the result as a new one.
    pub as_new: bool,
    can_add: bool,
    pub name: String,
    /// The cursors at one small size, before and after.
    before: CursorSet,
    after: CursorSet,
    /// What `after` was made with.
    shown: Recolor,
    compare: bool,
}

pub enum Outcome {
    Cancel,
    Apply,
}

impl Recoloring {
    pub fn new(set: &CursorSet, can_add: bool) -> Self {
        let small = |c: &Cursor| {
            let size = c.best_size(48);
            let one = BTreeMap::from([(size, c.variants()[&size].clone())]);
            Cursor::new(c.durations_ms().to_vec(), one).expect("it was valid before")
        };
        let before: CursorSet = set.iter().map(|(r, c)| (*r, small(c))).collect();
        let recolor = Recolor::of(set);
        Self {
            shown: recolor.clone(),
            recolor,
            as_new: can_add,
            can_add,
            name: String::new(),
            after: before.clone(),
            before,
            compare: false,
        }
    }

    pub fn ui(&mut self, ctx: &Context, current: &str, art: &mut Art) -> Option<Outcome> {
        let modal = Modal::new(Id::new("recolour")).show(ctx, |ui| {
            ui.set_width(720.0);
            ui.heading(format!("Recolour \"{current}\""));
            ui.add_space(6.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(250.0);
                    self.controls(ui);
                });
                ui.add_space(12.0);
                ui.vertical(|ui| self.preview(ui, art));
            });
            ui.add_space(10.0);
            self.buttons(ui)
        });
        // A click outside is ignored: it would throw away the colours picked so far.
        let outside = modal.backdrop_response.clicked();
        if modal.should_close() && !outside {
            return Some(Outcome::Cancel);
        }
        if self.shown != self.recolor {
            self.after = self.recolor.apply(&self.before);
            self.shown = self.recolor.clone();
            ctx.request_repaint();
        }
        modal.inner
    }

    fn controls(&mut self, ui: &mut Ui) {
        let muted = colors(ui.ctx()).muted;
        ui.colored_label(muted, "Main colours (click one to change it)");
        for i in 0..self.recolor.swaps.len() {
            let result = self.recolor.result(&self.recolor.swaps[i]);
            let swap = &mut self.recolor.swaps[i];
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    let (chip, _) = ui.allocate_exact_size(vec2(44.0, 24.0), Sense::hover());
                    let [r, g, b] = swap.from;
                    let line = Stroke::new(1.0, colors(ui.ctx()).outline);
                    let fill = Color32::from_rgb(r, g, b);
                    ui.painter().rect(chip, 3.0, fill, line, StrokeKind::Inside);
                    ui.label(icon::ARROW_RIGHT);
                    ui.spacing_mut().interact_size = vec2(130.0, 24.0);
                    let mut color = result;
                    let r = ui.color_edit_button_srgb(&mut color);
                    r.widget_info(|| {
                        let name = format!("New colour {}", i + 1);
                        WidgetInfo::labeled(WidgetType::ColorButton, true, name)
                    });
                    if color != result {
                        swap.to = Some(color);
                    }
                    if swap.to.is_some() {
                        let undo = icon::ARROW_COUNTER_CLOCKWISE;
                        let name = format!("Reset colour {}", i + 1);
                        if widgets::icon_button(ui, undo, &name).clicked() {
                            swap.to = None;
                        }
                    }
                });
            });
        }
        ui.add_space(8.0);
        ui.colored_label(muted, "All other colours together");
        let r = &mut self.recolor;
        // Each track shows where the slider leads.
        let hue = |t: f32| ecolor::Hsva::new((t + 0.5).rem_euclid(1.0), 0.75, 0.9, 1.0).into();
        let vivid = |t: f32| ecolor::Hsva::new(0.02, t * 0.85, 0.85, 1.0).into();
        let light = |t: f32| Color32::from_gray((t * 255.0) as u8);
        widgets::slider(ui, "Hue", &mut r.hue, 180.0, "°", hue);
        widgets::slider(ui, "Saturation", &mut r.saturation, 100.0, "%", vivid);
        widgets::slider(ui, "Brightness", &mut r.brightness, 100.0, "%", light);
    }

    fn preview(&mut self, ui: &mut Ui, art: &mut Art) {
        let c = colors(ui.ctx());
        ui.horizontal(|ui| {
            ui.colored_label(c.muted, if self.compare { "Before" } else { "Preview" });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                widgets::toggle(ui, &mut self.compare, icon::EYE, "Show the old colours");
            });
        });
        let set = if self.compare {
            &self.before
        } else {
            &self.after
        };
        crate::packages::tiles(ui, set, art);
    }

    fn buttons(&mut self, ui: &mut Ui) -> Option<Outcome> {
        if self.can_add {
            ui.horizontal(|ui| {
                let choices = [
                    (true, "Add as a new variant"),
                    (false, "Change this variant"),
                ];
                let choices = choices.map(|(value, text)| widgets::Choice {
                    value,
                    icon: "",
                    text,
                });
                if let Some(new) = widgets::joined(ui, 0.0, self.as_new, &choices) {
                    self.as_new = new;
                }
                if self.as_new {
                    ui.add_space(6.0);
                    let label = ui.label("Variant name");
                    widgets::text_field(ui, &mut self.name, 200.0).labelled_by(label.id);
                }
            });
            ui.add_space(8.0);
        }
        ui.horizontal(|ui| {
            let ready = if self.as_new {
                !self.name.trim().is_empty()
            } else {
                !self.recolor.changes_nothing()
            };
            let accept = if self.as_new {
                "Add variant"
            } else {
                "Recolour"
            };
            let apply = ui
                .add_enabled_ui(ready, |ui| {
                    widgets::primary_button(ui, icon::CHECK, accept).clicked()
                })
                .inner;
            if widgets::button(ui, icon::X, "Cancel").clicked() {
                return Some(Outcome::Cancel);
            }
            apply.then_some(Outcome::Apply)
        })
        .inner
    }
}
