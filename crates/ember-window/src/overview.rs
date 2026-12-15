//! The main page: temperatures, recent history and GPU power.

use eframe::egui::{Align, Layout, RichText, Ui};
use ember_core::gpu::Gpu;
use ember_core::hwmon::Reading;
use ember_core::power::{Control, Limits, TARGETS};

use crate::theme::{CPU, GPU, HOT, MUTED, muted};
use crate::{View, widgets};

/// Max temps above this are marked as a risk: cards slow themselves near it.
const VERY_HOT: u8 = 90;

impl View {
    pub fn overview(&mut self, ui: &mut Ui) -> Option<Control> {
        let gpu = self.snapshot.gpu().cloned();
        widgets::card(ui, |ui| self.gauges(ui, gpu.as_ref()));
        widgets::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(muted("Last 3 minutes"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    if gpu.is_some() {
                        widgets::legend(ui, "GPU", GPU);
                    }
                    widgets::legend(ui, "CPU", CPU);
                });
            });
            widgets::chart(ui, [(&self.history.gpu, GPU), (&self.history.cpu, CPU)]);
        });
        let command = gpu.and_then(|gpu| widgets::card(ui, |ui| self.gpu_card(ui, &gpu)));
        // Ryzens report each chiplet instead; a lone one only repeats the CPU.
        let cores = &self.snapshot.cores;
        if cores.len() > 1 {
            let chiplets = cores[0].label.starts_with("Tccd");
            widgets::card(ui, |ui| {
                ui.label(muted(if chiplets { "CPU chiplets" } else { "CPU cores" }));
                widgets::cores(ui, cores);
            });
        }
        for (title, readings) in
            [("Drives", &self.snapshot.drives), ("Motherboard", &self.snapshot.board)]
        {
            group(ui, title, readings);
        }
        command
    }

    fn gauges(&self, ui: &mut Ui, gpu: Option<&Gpu>) {
        let columns = if gpu.is_some() { 2.0 } else { 1.0 };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let width = ui.available_width() / columns;
            widgets::gauge(ui, "CPU", &self.snapshot.cpu_name, self.snapshot.cpu, width);
            if let Some(gpu) = gpu {
                let name = gpu.name.trim_start_matches("NVIDIA ");
                let name = if gpu.asleep { format!("{name} (asleep)") } else { name.into() };
                widgets::gauge(ui, "GPU", &name, gpu.celsius, width);
            }
        });
    }

    fn gpu_card(&self, ui: &mut Ui, gpu: &Gpu) -> Option<Control> {
        let or_dash = |value: Option<String>| value.unwrap_or_else(|| "–".into());
        let limit = gpu.limits.and(gpu.limit);
        let power = limit.map_or("Power".into(), |w| format!("Limited to {w:.0} W"));
        widgets::stats(
            ui,
            &[
                (&power, or_dash(gpu.watts.map(|w| format!("{w:.0} W")))),
                ("Clock", or_dash(gpu.megahertz.map(|m| format!("{m} MHz")))),
                ("Fan", or_dash(gpu.fan.map(|f| f.to_string()))),
            ],
        );
        let limits = gpu.limits?;
        ui.add_space(6.0);
        if let Some(Err(reason)) = &self.snapshot.control {
            ui.label(RichText::new(reason).size(12.0).color(MUTED));
            return None;
        }
        let confirmed = self.snapshot.control.as_ref().and_then(|c| c.as_ref().ok().copied());
        self.power_controls(ui, limits, self.wanted.or(confirmed).unwrap_or_default())
    }

    fn power_controls(&self, ui: &mut Ui, card: Limits, control: Control) -> Option<Control> {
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
            if widgets::slider(
                ui,
                "Max power",
                &watts,
                std::slice::from_mut(&mut high),
                &percents,
                mark,
            ) {
                wanted = wanted.with_high(high);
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
        (wanted != control).then_some(wanted)
    }
}

fn group(ui: &mut Ui, title: &str, readings: &[Reading]) {
    if !readings.is_empty() {
        widgets::card(ui, |ui| {
            ui.label(muted(title));
            widgets::readings(ui, readings);
        });
    }
}
