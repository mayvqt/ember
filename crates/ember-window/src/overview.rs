//! The main page: temperatures, recent history and GPU power.

use eframe::egui::{Align, Layout, RichText, Ui};
use ember_core::gpu::Gpu;
use ember_core::hwmon::Reading;
use ember_core::power::{DEFAULT_TARGET, Limits, Preset, TARGETS};

use crate::theme::{CPU, GPU, MUTED, muted};
use crate::worker::Command;
use crate::{View, widgets};

impl View {
    pub fn overview(&mut self, ui: &mut Ui) -> Option<Command> {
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

    fn gpu_card(&self, ui: &mut Ui, gpu: &Gpu) -> Option<Command> {
        let or_dash = |value: Option<String>| value.unwrap_or_else(|| "–".into());
        widgets::stats(
            ui,
            &[
                ("Power", or_dash(gpu.watts.map(|w| format!("{w:.0} W")))),
                ("Clock", or_dash(gpu.megahertz.map(|m| format!("{m} MHz")))),
                ("Fan", or_dash(gpu.fan.map(|f| f.to_string()))),
            ],
        );
        let limits = gpu.limits?;
        ui.add_space(4.0);
        let now = gpu.limit.map_or(String::new(), |w| format!("{w:.0} W"));
        widgets::line(ui, muted("Power limit"), RichText::new(now).size(13.0));
        match &self.snapshot.control {
            Some(Err(reason)) => {
                ui.label(RichText::new(reason).size(12.0).color(MUTED));
                None
            }
            Some(Ok(_)) | None => self.power_controls(ui, limits),
        }
    }

    fn power_controls(&self, ui: &mut Ui, limits: Limits) -> Option<Command> {
        let control = self.snapshot.control.as_ref().and_then(|c| c.as_ref().ok());
        let auto = control.is_some_and(|c| c.auto);
        let target = control.map_or(DEFAULT_TARGET, |c| c.target);
        let mut command = None;

        let presets =
            Preset::ALL.map(|p| (p.title().to_string(), format!("{:.0} W", p.watts(limits))));
        let chosen = Preset::ALL.iter().position(|p| Some(*p) == control.map(|c| c.preset));
        if let Some(i) = widgets::segmented(ui, &presets, chosen) {
            command = Some(Command::Preset(Preset::ALL[i]));
        }

        let detail = format!("Lowers power while the GPU is above {target} °C");
        if widgets::switch(ui, "Automatic", &detail, auto) {
            command = Some(Command::Auto(!auto, target));
        }
        if auto {
            // The service's answer lags behind the slider, so hold the wanted
            // value until it arrives or the change fails.
            let id = ui.scope_id().with("target");
            let held = ui.data(|data| data.get_temp::<u8>(id));
            let mut wanted = held.unwrap_or(target);
            if widgets::slider(ui, "Keep below", &mut wanted, TARGETS) {
                ui.data_mut(|data| data.insert_temp(id, wanted));
                command = Some(Command::Auto(true, wanted));
            } else if held == Some(target) || self.error.is_some() {
                ui.data_mut(|data| data.remove::<u8>(id));
            }
        }
        command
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
