//! The GPU tab: its power limit and how its fans run.

use eframe::egui::{RichText, Ui};
use ember_core::fan::{FULL_AT, Fans, Mode, SPEEDS, Support};
use ember_core::gpu::Gpu;
use ember_core::power::{Control, Limits, TARGETS};
use ember_core::service::State;

use crate::theme::{HOT, muted};
use crate::{View, curve, widgets};

/// Max temps above this are marked as a risk: cards slow themselves near it.
const VERY_HOT: u8 = 90;

impl View {
    /// Returns what the user asked the service for.
    pub fn controls(&self, ui: &mut Ui, gpu: &Gpu) -> Option<State> {
        let confirmed = match &self.snapshot.state {
            Some(Err(reason)) => {
                widgets::card(ui, |ui| ui.label(muted(reason)));
                return None;
            }
            Some(Ok(state)) => *state,
            None => State::default(),
        };
        let state = self.wanted.unwrap_or(confirmed);
        let mut wanted = state;
        if let Some(limits) = gpu.limits {
            wanted.control = widgets::card(ui, |ui| power(ui, limits, state.control));
        }
        if let Some(support) = gpu.fans {
            wanted.fans = widgets::card(ui, |ui| fans(ui, state.fans, support, gpu.celsius));
        }
        (wanted != state).then_some(wanted)
    }
}

fn power(ui: &mut Ui, card: Limits, control: Control) -> Control {
    let mut wanted = control;
    let percents = card.percents();
    let within = |percent: u8| percent.clamp(*percents.start(), *percents.end());
    let mut high = within(control.high);
    let mut low = within(control.low).min(high);
    let mark = Some(100);
    if control.auto {
        let watts = format!("{:.0} – {:.0} W", card.watts(low), card.watts(high));
        let mut range = [low, high];
        if widgets::slider(ui, "Power range", &watts, &mut range, &percents, mark) {
            [low, high] = range;
            wanted = Control { low, high, ..wanted };
        }
    } else {
        let watts = format!("{:.0} W", card.watts(high));
        let high = std::slice::from_mut(&mut high);
        if widgets::slider(ui, "Max power", &watts, high, &percents, mark) {
            wanted = wanted.with_high(high[0]);
        }
    }

    let options = Control::PRESETS.map(|(title, _)| title);
    let chosen = Control::PRESETS.iter().position(|(_, high)| *high == control.high);
    if let Some(i) = widgets::segmented(ui, &options, chosen) {
        wanted = wanted.with_high(Control::PRESETS[i].1);
    }

    ui.add_space(6.0);
    let detail = "Scales power within its range to stay cool";
    if widgets::switch(ui, "Max temp", detail, control.auto) {
        wanted.auto = !control.auto;
    }
    if control.auto {
        let value = format!("{} °C", control.target);
        let target = std::slice::from_mut(&mut wanted.target);
        widgets::slider(ui, "Stay below", &value, target, &TARGETS, Some(VERY_HOT));
        if control.target > VERY_HOT {
            let warning = "Very hot for a graphics card";
            ui.label(RichText::new(warning).size(12.0).color(HOT));
        }
    }
    wanted
}

fn fans(ui: &mut Ui, fans: Fans, card: Support, celsius: Option<f32>) -> Fans {
    let mut wanted = fans;
    ui.label(RichText::new("Fans").size(14.0));
    let chosen = Mode::ALL.iter().position(|mode| *mode == fans.mode);
    if let Some(i) = widgets::segmented(ui, &Mode::ALL.map(Mode::title), chosen) {
        wanted.mode = Mode::ALL[i];
    }
    match fans.mode {
        Mode::Auto => {
            ui.label(muted("The card runs its own fans."));
            return wanted;
        }
        Mode::Fixed => {
            let shown = format!("{}%", fans.fixed);
            let fixed = std::slice::from_mut(&mut wanted.fixed);
            widgets::slider(ui, "Speed", &shown, fixed, &SPEEDS, None);
        }
        Mode::Curve => {
            if let Some((index, to)) = curve::editor(ui, fans, celsius) {
                wanted = wanted.with_point(index, to);
            }
        }
    }
    ui.label(muted(match card {
        Support::Speed => format!("Full speed from {FULL_AT} °C, whatever is set here."),
        Support::Curve => "This card goes by its hotspot, which is hotter than shown.".into(),
    }));
    wanted
}
