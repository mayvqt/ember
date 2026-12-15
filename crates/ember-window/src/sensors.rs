//! The Sensors tab: CPU cores, drives and the motherboard.

use eframe::egui::Ui;
use ember_core::hwmon::Reading;

use crate::theme::muted;
use crate::{View, widgets};

impl View {
    pub fn sensors(&self, ui: &mut Ui) {
        // Ryzens report each chiplet instead; a lone one only repeats the CPU.
        let cores = &self.snapshot.cores;
        if cores.len() > 1 {
            let chiplets = cores[0].label.starts_with("Tccd");
            widgets::card(ui, |ui| {
                ui.label(muted(if chiplets { "CPU chiplets" } else { "CPU cores" }));
                widgets::cores(ui, cores);
            });
        }
        group(ui, "Drives", &self.snapshot.drives);
        group(ui, "Motherboard", &self.snapshot.board);
        if cores.len() < 2 && self.snapshot.drives.is_empty() && self.snapshot.board.is_empty() {
            ui.label(muted("This PC reports no other temperatures."));
        }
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
