//! The first tab: temperatures, recent history and what the GPU is doing.

use eframe::egui::{Align, Layout, Ui};
use ember_core::gpu::Gpu;
use ember_core::hwmon::Reading;

use crate::theme::{CPU, GPU, muted};
use crate::{View, widgets};

impl View {
    pub fn overview(&self, ui: &mut Ui) {
        let gpu = self.snapshot.gpu();
        widgets::card(ui, |ui| self.gauges(ui, gpu));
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
        if let Some(gpu) = gpu {
            widgets::card(ui, |ui| stats(ui, gpu));
        }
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
}

fn stats(ui: &mut Ui, gpu: &Gpu) {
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
    if let Some(celsius) = gpu.hotspot {
        widgets::readings(ui, &[Reading { label: "Hotspot".into(), celsius }]);
    }
}
