use eframe::egui::{
    Color32, Context, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Theme, Visuals, vec2,
};

pub const AMBER: Color32 = Color32::from_rgb(0xFF, 0xB5, 0x2E);

pub struct Colors {
    pub canvas: Color32,
    pub border: Color32,
    pub accent: Color32,
}

pub fn colors(dark: bool) -> Colors {
    if dark {
        Colors {
            canvas: Color32::from_rgb(0x11, 0x17, 0x18),
            border: Color32::from_rgb(0x2C, 0x38, 0x39),
            accent: Color32::from_rgb(0x4F, 0xBF, 0xB7),
        }
    } else {
        Colors {
            canvas: Color32::from_rgb(0xE3, 0xE8, 0xE7),
            border: Color32::from_rgb(0xCB, 0xD4, 0xD2),
            accent: Color32::from_rgb(0x0B, 0x6E, 0x69),
        }
    }
}

pub fn install(ctx: &Context) {
    for theme in [Theme::Dark, Theme::Light] {
        let dark = theme == Theme::Dark;
        let c = colors(dark);
        let (panel, text, hover, active, select) = if dark {
            (
                Color32::from_rgb(0x1A, 0x22, 0x23),
                Color32::from_rgb(0xDC, 0xE4, 0xE2),
                Color32::from_rgb(0x2A, 0x36, 0x37),
                Color32::from_rgb(0x35, 0x44, 0x45),
                Color32::from_rgb(0x17, 0x4F, 0x4C),
            )
        } else {
            (
                Color32::from_rgb(0xF7, 0xF9, 0xF8),
                Color32::from_rgb(0x1B, 0x2A, 0x2B),
                Color32::from_rgb(0xE4, 0xEC, 0xEA),
                Color32::from_rgb(0xD5, 0xE1, 0xDF),
                Color32::from_rgb(0xBF, 0xE0, 0xDC),
            )
        };
        ctx.style_mut_of(theme, |style| {
            let mut v = if dark { Visuals::dark() } else { Visuals::light() };
            v.panel_fill = panel;
            v.window_fill = panel;
            v.extreme_bg_color = c.canvas;
            v.hyperlink_color = c.accent;
            v.selection.bg_fill = select;
            v.selection.stroke = Stroke::new(1.0, text);
            let radius = CornerRadius::same(5);
            let w = &mut v.widgets;
            for state in
                [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open]
            {
                state.corner_radius = radius;
                state.fg_stroke = Stroke::new(1.0, text);
                state.expansion = 0.0;
            }
            w.noninteractive.bg_stroke = Stroke::new(1.0, c.border);
            w.inactive.weak_bg_fill = Color32::TRANSPARENT;
            w.hovered.weak_bg_fill = hover;
            w.hovered.bg_stroke = Stroke::NONE;
            w.active.weak_bg_fill = active;
            w.active.bg_stroke = Stroke::new(1.0, c.accent);
            style.visuals = v;
            style.spacing.item_spacing = vec2(6.0, 4.0);
            style.spacing.button_padding = vec2(9.0, 5.0);
            style.spacing.interact_size.y = 28.0;
            // The default edge shadows would smudge white pages.
            style.spacing.scroll.fade.strength = 0.0;
            // Instant feedback, and no extra frames spent on fades.
            style.animation_time = 0.0;
            style.text_styles.insert(TextStyle::Body, FontId::new(13.5, FontFamily::Proportional));
            style
                .text_styles
                .insert(TextStyle::Button, FontId::new(13.5, FontFamily::Proportional));
        });
    }
}
