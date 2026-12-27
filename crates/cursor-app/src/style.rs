//! The two themes: every colour the app uses.

use eframe::egui::*;

/// Top, just above the middle, just below it, bottom. The jump in the middle is
/// what makes a surface look like polished metal instead of a plain gradient.
pub type Metal = [Color32; 4];

pub struct Colors {
    pub panel: Color32,
    pub card: Color32,
    pub canvas: Color32,
    /// Behind cursors on show: neither black nor white ones vanish on it.
    pub tile: Color32,
    pub field: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub danger: Color32,
    /// Around every control.
    pub outline: Color32,
    /// Bright rim just inside the outline of a raised control.
    pub shine: Color32,
    /// Top edge of anything sunken.
    pub shadow: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub accent_outline: Color32,
    pub checker: [Color32; 2],
    pub metal: Metal,
    pub metal_hover: Metal,
    pub metal_down: Metal,
    pub accent_metal: Metal,
    pub accent_hover: Metal,
    pub accent_down: Metal,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}
const fn metal(a: u32, b: u32, c: u32, d: u32) -> Metal {
    [rgb(a), rgb(b), rgb(c), rgb(d)]
}

static DARK: Colors = Colors {
    panel: rgb(0x1c1d1f),
    card: rgb(0x26282b),
    canvas: rgb(0x111214),
    tile: rgb(0x858c94),
    field: rgb(0x141517),
    line: rgb(0x34373b),
    text: rgb(0xeceef0),
    muted: rgb(0x9da1a7),
    danger: rgb(0xffb0aa),
    outline: rgb(0x0b0c0d),
    shine: Color32::from_rgba_premultiplied(28, 28, 28, 28),
    shadow: Color32::from_black_alpha(115),
    accent: rgb(0x2fb8a0),
    on_accent: rgb(0x04241e),
    accent_outline: rgb(0x06352d),
    checker: [Color32::from_gray(74), Color32::from_gray(92)],
    metal: metal(0x595d63, 0x43474c, 0x2b2e32, 0x383b40),
    metal_hover: metal(0x63686f, 0x52575d, 0x373b40, 0x474b51),
    metal_down: metal(0x26282b, 0x2b2e31, 0x1f2123, 0x292c2f),
    accent_metal: metal(0x8ee8d8, 0x55cdb8, 0x27a891, 0x3cc4ad),
    accent_hover: metal(0xa6f2e4, 0x6bdcc8, 0x33b9a1, 0x4ed4bd),
    accent_down: metal(0x2f9d89, 0x36a994, 0x2a9f8a, 0x2ca893),
};

static LIGHT: Colors = Colors {
    panel: rgb(0xd9dee3),
    card: rgb(0xe8ecef),
    canvas: rgb(0xb4bcc4),
    tile: rgb(0x858c94),
    field: rgb(0xffffff),
    line: rgb(0xa9b1ba),
    text: rgb(0x14171a),
    muted: rgb(0x414850),
    danger: rgb(0x8f1610),
    outline: rgb(0x68717b),
    shine: Color32::from_rgba_premultiplied(190, 190, 190, 190),
    shadow: Color32::from_black_alpha(48),
    accent: rgb(0x075c4e),
    on_accent: rgb(0xffffff),
    accent_outline: rgb(0x043a31),
    checker: [Color32::from_gray(204), Color32::from_gray(236)],
    metal: metal(0xfdfdfe, 0xe6eaed, 0xc3cad1, 0xd9dee3),
    metal_hover: metal(0xffffff, 0xdcf3ee, 0xa9d8ce, 0xc9ebe4),
    metal_down: metal(0xaeb6be, 0xbac1c8, 0xa6afb8, 0xb7bfc7),
    accent_metal: metal(0x27826f, 0x187666, 0x075c4e, 0x0b6f5f),
    accent_hover: metal(0x2a8371, 0x1f7e6d, 0x0a6657, 0x0f7866),
    accent_down: metal(0x0a5447, 0x0b5c4e, 0x064b40, 0x085a4c),
};

pub fn colors(ctx: &Context) -> &'static Colors {
    match ctx.theme() {
        Theme::Dark => &DARK,
        Theme::Light => &LIGHT,
    }
}

/// Set up fonts and both themes. Call once, before the first frame.
pub fn apply(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);
    // Ctrl with + and - zooms the drawing, not the whole app.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    for (theme, c) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
        ctx.style_mut_of(theme, |s| {
            s.spacing.item_spacing = vec2(8.0, 6.0);
            s.spacing.button_padding = vec2(9.0, 4.0);
            // Rows start at control height, so everything in them lines up.
            s.spacing.interact_size.y = 28.0;
            // Scroll bars get room of their own, so they never cover what they scroll.
            let bar = &mut s.spacing.scroll;
            bar.bar_width = 7.0;
            bar.floating_width = 4.0;
            bar.bar_inner_margin = 2.0;
            bar.bar_outer_margin = 1.0;
            bar.floating_allocated_width = 10.0;
            bar.foreground_color = false;
            bar.dormant_handle_opacity = 1.0;
            bar.active_handle_opacity = 1.0;
            set_visuals(&mut s.visuals, c);
        });
    }
}

/// Colours for the parts egui still draws: text, fields, windows, scroll bars.
fn set_visuals(v: &mut Visuals, c: &Colors) {
    v.panel_fill = c.panel;
    v.window_fill = c.panel;
    v.window_stroke = Stroke::new(1.0, c.outline);
    v.window_corner_radius = CornerRadius::same(6);
    v.menu_corner_radius = CornerRadius::same(5);
    v.extreme_bg_color = c.field;
    v.selection.bg_fill = c.accent.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, c.text);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, c.line);
    v.widgets.noninteractive.fg_stroke.color = c.text;
    let w = &mut v.widgets;
    for w in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        w.corner_radius = CornerRadius::same(4);
        w.weak_bg_fill = c.field;
        w.bg_stroke = Stroke::new(1.0, c.outline);
        w.fg_stroke.color = c.text;
        w.expansion = 0.0;
    }
    // Window title bars.
    v.widgets.open.weak_bg_fill = c.card;
    // Also used for the scroll bar handle.
    v.widgets.inactive.bg_fill = c.line;
    let bright = c.line.lerp_to_gamma(c.muted, 0.5);
    v.widgets.hovered.bg_fill = bright;
    v.widgets.active.bg_fill = bright;
    v.widgets.hovered.bg_stroke.color = c.accent;
    v.widgets.active.bg_stroke.color = c.accent;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast ratio.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let luminance = |c: Color32| {
            let c = Rgba::from(c);
            0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b() + 0.05
        };
        let (a, b) = (luminance(a), luminance(b));
        a.max(b) / a.min(b)
    }

    /// The part of a button its label covers: the middle half.
    fn behind_text([a, b, c, d]: Metal) -> Metal {
        [a.lerp_to_gamma(b, 0.5), b, c, c.lerp_to_gamma(d, 0.5)]
    }

    #[test]
    fn text_is_readable_in_both_themes() {
        for (name, c) in [("dark", &DARK), ("light", &LIGHT)] {
            let mut pairs = Vec::new();
            for bg in [c.panel, c.card, c.canvas] {
                pairs.extend([(c.text, bg), (c.muted, bg)]);
            }
            pairs.extend([(c.text, c.field), (c.danger, c.panel)]);
            for m in [c.metal, c.metal_hover, c.metal_down] {
                pairs.extend(behind_text(m).map(|bg| (c.text, bg)));
            }
            pairs.extend(behind_text(c.metal).map(|bg| (c.danger, bg)));
            for m in [c.accent_metal, c.accent_hover, c.accent_down] {
                pairs.extend(behind_text(m).map(|bg| (c.on_accent, bg)));
            }
            for (fg, bg) in pairs {
                let ratio = contrast(fg, bg);
                assert!(ratio >= 4.5, "{name}: {fg:?} on {bg:?} is only {ratio:.2}");
            }
        }
    }

    #[test]
    fn light_controls_stand_out_from_their_panel() {
        for bg in [LIGHT.panel, LIGHT.card] {
            assert!(contrast(LIGHT.outline, bg) >= 3.0);
        }
    }
}
