//! The settings window.

use crate::style::colors;
use crate::updates::Updates;
use crate::widgets::{self, Choice, icon};
use cursor_platform::{AtLogin, Desktop};
use eframe::egui::*;
use std::time::{Duration, Instant};

pub struct Window {
    at_login: AtLogin,
    checked: Instant,
    /// How the last click went, and whether it failed.
    said: Option<(String, bool)>,
}

pub enum Outcome {
    Close,
    Theme(Theme),
}

impl Window {
    pub fn new(desktop: &Desktop) -> Self {
        Self {
            at_login: desktop.at_login(),
            checked: Instant::now(),
            said: None,
        }
    }

    pub fn ui(
        &mut self,
        ctx: &Context,
        desktop: &Desktop,
        updates: &mut Updates,
    ) -> Option<Outcome> {
        if self.checked.elapsed() >= Duration::from_secs(1) {
            self.at_login = desktop.at_login();
            self.checked = Instant::now();
        }
        let modal = Modal::new(Id::new("settings")).show(ctx, |ui| {
            ui.set_width(430.0);
            ui.heading("Settings");
            ui.add_space(6.0);
            ui.strong("Theme");
            let choice = |value, icon, text| Choice { value, icon, text };
            let themes = [
                choice(Theme::Dark, icon::MOON, "Dark theme"),
                choice(Theme::Light, icon::SUN, "Light theme"),
            ];
            let theme = widgets::joined(ui, 0.0, ui.ctx().theme(), &themes);
            if self.at_login != AtLogin::NotNeeded {
                ui.add_space(12.0);
                self.login(ui, desktop);
            }
            ui.add_space(12.0);
            self.new_versions(ui, updates);
            ui.add_space(12.0);
            let close = widgets::button(ui, icon::X, "Close").clicked();
            if close {
                Some(Outcome::Close)
            } else {
                theme.map(Outcome::Theme)
            }
        });
        if modal.should_close() {
            return Some(Outcome::Close);
        }
        modal.inner
    }

    fn new_versions(&mut self, ui: &mut Ui, updates: &mut Updates) {
        ui.strong("New versions");
        let about = "Asks GitHub once a day, and tells you if there is one. It installs nothing.";
        let muted = colors(ui.ctx()).muted;
        ui.add(Label::new(RichText::new(about).color(muted)).wrap());
        ui.add_space(4.0);
        let mut on = updates.is_on();
        let symbol = if on { icon::CHECK_SQUARE } else { icon::SQUARE };
        if widgets::text_toggle(ui, &mut on, symbol, "Look for new versions").clicked()
            && let Err(e) = updates.set_on(on)
        {
            self.said = Some((e.to_string(), true));
        }
    }

    fn login(&mut self, ui: &mut Ui, desktop: &Desktop) {
        let c = colors(ui.ctx());
        ui.strong("After you log in");
        let about = "Some desktops, such as Hyprland, go back to their own cursors when you log \
                     in. This sets yours again, and stops half a minute later.";
        ui.add(Label::new(RichText::new(about).color(c.muted)).wrap());
        ui.add_space(4.0);
        let mut result = None;
        ui.horizontal(|ui| {
            let mut on = self.at_login != AtLogin::Off;
            let symbol = if on { icon::CHECK_SQUARE } else { icon::SQUARE };
            if widgets::text_toggle(ui, &mut on, symbol, "Keep my cursors after login").clicked() {
                result = Some((desktop.set_at_login(on), ""));
            }
            let set = widgets::button_if(
                ui,
                desktop.is_applied(),
                icon::ARROWS_CLOCKWISE,
                "Set them now",
            );
            let why = "If another program has changed your cursors";
            if set.on_hover_text(why).clicked() {
                result = Some((desktop.set_now(), "Your cursors are set"));
            }
        });
        if let Some((result, done)) = result {
            self.said = match result {
                Ok(()) => Some((done.to_owned(), false)).filter(|(text, _)| !text.is_empty()),
                Err(e) => Some((e.to_string(), true)),
            };
            self.at_login = desktop.at_login();
        }
        let (state, bad) = match &self.at_login {
            AtLogin::NotNeeded | AtLogin::Off => ("", false),
            AtLogin::Waiting => ("It starts the next time you log in.", false),
            AtLogin::Kept => ("It worked when you last logged in.", false),
            AtLogin::Failed(why) => (why.as_str(), true),
            AtLogin::NeverRan => (
                "It didn't start when you last logged in. This desktop may not support it.",
                true,
            ),
        };
        let said = self.said.as_ref().map(|(text, bad)| (text.as_str(), *bad));
        for (text, bad) in [(state, bad)].into_iter().chain(said) {
            if !text.is_empty() {
                let color = if bad { c.danger } else { c.muted };
                ui.add(Label::new(RichText::new(text).color(color)).wrap());
            }
        }
    }
}
