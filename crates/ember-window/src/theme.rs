//! The Obsidian palette and Inter, applied to egui.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke,
};
use ember_core::palette::{self, Rgb};

pub const SURFACE: Color32 = colour(palette::SURFACE);
pub const CARD: Color32 = colour(palette::CARD);
pub const CONTAINER: Color32 = colour(palette::CONTAINER);
pub const OUTLINE: Color32 = colour(palette::OUTLINE);
pub const TEXT: Color32 = colour(palette::TEXT);
pub const MUTED: Color32 = colour(palette::MUTED);
pub const EMBER: Color32 = colour(palette::EMBER);
pub const CPU: Color32 = colour(palette::CPU);
pub const GPU: Color32 = colour(palette::GPU);
pub const HOT: Color32 = colour(palette::HOT);

const DISPLAY: &str = "display";

const fn colour([r, g, b]: Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub fn heat(celsius: f32) -> Color32 {
    colour(palette::heat(celsius))
}

pub fn body_font(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn display_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(DISPLAY.into()))
}

pub fn display(text: &str, size: f32) -> RichText {
    RichText::new(text).font(display_font(size)).color(TEXT)
}

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.0).color(MUTED)
}

pub fn apply(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::empty();
    for (name, family, data) in [
        (
            "inter",
            FontFamily::Proportional,
            include_bytes!("../assets/Inter-Medium.ttf").as_slice(),
        ),
        (
            "inter-display",
            FontFamily::Name(DISPLAY.into()),
            include_bytes!("../assets/InterDisplay-SemiBold.ttf").as_slice(),
        ),
    ] {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(data)));
        fonts.families.insert(family, vec![name.into()]);
    }
    // egui panics if this family is missing, even when nothing uses it.
    fonts.families.insert(FontFamily::Monospace, vec!["inter".into()]);
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.interaction.selectable_labels = false;
        style.spacing.slider_rail_height = 4.0;
        style.spacing.interact_size.y = 20.0;
        let visuals = &mut style.visuals;
        visuals.panel_fill = SURFACE;
        visuals.override_text_color = Some(TEXT);
        visuals.selection.bg_fill = EMBER;
        visuals.slider_trailing_fill = true;
        visuals.handle_shape = egui::style::HandleShape::Circle;
        let widgets = &mut visuals.widgets;
        for (state, knob) in [
            (&mut widgets.inactive, TEXT),
            (&mut widgets.hovered, Color32::WHITE),
            (&mut widgets.active, Color32::WHITE),
        ] {
            state.bg_fill = knob;
            state.bg_stroke = Stroke::NONE;
            state.fg_stroke = Stroke::NONE;
            state.corner_radius = CornerRadius::same(2);
            state.expansion = 0.0;
        }
        widgets.inactive.bg_fill = CONTAINER;
    });
}
