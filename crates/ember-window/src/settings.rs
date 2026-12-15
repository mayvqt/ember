//! The settings page. The tray notices changes to the file by itself.

use eframe::egui::{RichText, Ui};
use ember_core::config::Show;

use crate::theme::muted;
use crate::{View, widgets};

const ALERT_RANGE: std::ops::RangeInclusive<u8> = 50..=110;
const INTERVALS: [u8; 4] = [1, 2, 5, 10];

impl View {
    pub fn settings(&mut self, ui: &mut Ui) {
        let before = self.config.clone();
        let config = &mut self.config;
        widgets::card(ui, |ui| {
            ui.label(RichText::new("Tray icon shows").size(14.0));
            let options = Show::ALL.map(|s| s.title());
            let chosen = Show::ALL.iter().position(|s| *s == config.icon);
            if let Some(i) = widgets::segmented(ui, &options, chosen) {
                config.icon = Show::ALL[i];
            }
            ui.add_space(4.0);
            ui.label(RichText::new("Tray updates every").size(14.0));
            let options = INTERVALS.map(|s| format!("{s} s"));
            let chosen = INTERVALS.iter().position(|s| *s == config.interval);
            if let Some(i) = widgets::segmented(ui, &options, chosen) {
                config.interval = INTERVALS[i];
            }
        });
        widgets::card(ui, |ui| {
            if widgets::switch(
                ui,
                "Heat alerts",
                "Notifies you when something stays hot",
                config.alerts,
            ) {
                config.alerts = !config.alerts;
            }
            if config.alerts {
                for (title, value) in [
                    ("CPU", &mut config.cpu_alert),
                    ("GPU", &mut config.gpu_alert),
                    ("Drives", &mut config.drive_alert),
                ] {
                    let shown = format!("{value} °C");
                    let value = std::slice::from_mut(value);
                    widgets::slider(ui, title, &shown, value, &ALERT_RANGE, None);
                }
            }
        });
        ui.label(muted("Changes are saved as you make them."));
        if self.config != before
            && let Err(e) = self.config.save(&self.config_path)
        {
            self.config = before;
            self.error = Some(e);
        }
    }
}
