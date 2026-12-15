//! The GPU tab: its power limit and how its fans run.

use eframe::egui::{RichText, Ui};
use ember_core::fan::{FLOORS, Fans, Mode, SPEEDS, Support};
use ember_core::gpu::Gpu;
use ember_core::power::{Control, Limits, TARGETS};
use ember_core::service::State;

use crate::theme::{HOT, muted};
use crate::worker::Command;
use crate::{View, curve, widgets};

impl View {
    /// Returns what the user asked the service for.
    pub fn controls(&self, ui: &mut Ui, gpu: &Gpu) -> Option<Command> {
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
        let mut asked = None;
        if let Some(limits) = gpu.limits {
            wanted.control = widgets::card(ui, |ui| power(ui, limits, state.control, gpu));
        }
        if let Some(support) = gpu.fans {
            widgets::card(ui, |ui| {
                // Only fans the service runs have a slowest steady speed.
                let floor = (support == Support::Speed)
                    .then(|| self.floor.unwrap_or_else(|| self.snapshot.floor()));
                wanted.fans = fans(ui, state.fans, floor, gpu);
                if let (Some(floor), true) = (floor, state.fans.mode != Mode::Auto) {
                    let searching = self.snapshot.fan_status.calibrating == gpu.pci;
                    asked = steady_speed(ui, floor, searching, &gpu.pci);
                }
            });
        }
        asked.or((wanted != state).then_some(Command::Set(wanted)))
    }
}

fn power(ui: &mut Ui, card: Limits, control: Control, gpu: &Gpu) -> Control {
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
        // Marked as a risk from where the card itself counts as very hot.
        let very_hot = gpu.very_hot() as u8;
        widgets::slider(ui, "Stay below", &value, target, &TARGETS, Some(very_hot));
        if control.target > very_hot {
            let warning = "Very hot for this graphics card";
            ui.label(RichText::new(warning).size(12.0).color(HOT));
        }
    }
    wanted
}

fn fans(ui: &mut Ui, fans: Fans, floor: Option<u8>, gpu: &Gpu) -> Fans {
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
            widgets::slider(ui, "Speed", &shown, fixed, &SPEEDS, floor);
        }
        Mode::Curve => {
            // The marker shows the temperature the curve is followed by.
            let celsius = if floor.is_some() { gpu.celsius } else { gpu.hotspot.or(gpu.celsius) };
            if let Some((index, to)) = curve::editor(ui, fans, celsius, floor) {
                wanted = wanted.with_point(index, to);
            }
        }
    }
    ui.label(muted(match floor {
        Some(_) => format!("Full speed from {:.0} °C, whatever is set here.", gpu.very_hot()),
        None => "The card follows this by its hotspot temperature.".into(),
    }));
    wanted
}

/// The slowest speed the fans hold steadily, set by hand or found by trying.
fn steady_speed(ui: &mut Ui, floor: u8, searching: bool, card: &str) -> Option<Command> {
    ui.add_space(6.0);
    if searching {
        ui.label(muted("Finding the slowest steady speed. This takes about a minute."));
        return None;
    }
    let mut chosen = floor;
    let shown = format!("{floor}%");
    let title = "Slowest steady speed";
    widgets::slider(ui, title, &shown, std::slice::from_mut(&mut chosen), &FLOORS, None);
    ui.label(muted("Slower speeds are raised to this, so the fans never stall."));
    if widgets::pill(ui, "Find it for me").clicked() {
        return Some(Command::Calibrate(card.into()));
    }
    (chosen != floor).then(|| Command::Floor(card.into(), chosen))
}
