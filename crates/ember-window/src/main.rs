//! Ember's window: every reading at a glance, GPU power and the settings.
// It is its own program so the tray never carries the cost of a GUI toolkit.

mod history;
mod overview;
mod settings;
mod theme;
mod widgets;
mod worker;

use std::path::PathBuf;
use std::process::ExitCode;

use eframe::egui::{self, Align, Layout, Margin, ScrollArea, Ui};
use ember_core::config::Config;
use ember_core::power::Control;
use ember_core::service::claim;
use history::History;
use worker::{Snapshot, Worker};

const APP_ID: &str = "io.github.mayvqt.Ember";
const BUS_NAME: &str = "io.github.mayvqt.Ember.Window";
/// Wide or tiled windows centre the content instead of stretching it.
const MAX_WIDTH: f32 = 520.0;
const MARGIN: f32 = 16.0;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ember-window: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let Some(_bus) = claim(BUS_NAME)? else { return Ok(()) };
    let config_path = Config::path()?;
    let config = Config::load(&config_path)?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id(APP_ID)
            .with_title("Ember")
            .with_inner_size([440.0, 820.0])
            .with_min_inner_size([360.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Ember",
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            let worker = Worker::start(cc.egui_ctx.clone());
            let ember = Ember {
                worker: Some(worker),
                view: View { config, config_path, ..View::default() },
            };
            Ok(Box::new(ember))
        }),
    )
    .map_err(|e| format!("cannot open the window: {e}"))
}

struct Ember {
    worker: Option<Worker>,
    view: View,
}

#[derive(Default)]
pub struct View {
    snapshot: Snapshot,
    history: History,
    config: Config,
    config_path: PathBuf,
    /// Sent to the service but not confirmed yet; shown in place of its answer
    /// so that a slider does not jump back while it is dragged.
    wanted: Option<Control>,
    error: Option<String>,
    in_settings: bool,
}

impl eframe::App for Ember {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        if let Some(worker) = &self.worker {
            while let Some(update) = worker.next() {
                match update {
                    Ok(snapshot) => {
                        self.view.history.push(snapshot.cpu, snapshot.gpu_celsius());
                        if matches!(&snapshot.control, Some(Ok(now)) if self.view.wanted == Some(*now))
                        {
                            self.view.wanted = None;
                        }
                        self.view.snapshot = snapshot;
                    }
                    Err(e) => {
                        self.view.wanted = None;
                        self.view.error = Some(e);
                    }
                }
            }
        }
        let command = self.view.show(ui);
        if let (Some(command), Some(worker)) = (command, &self.worker) {
            self.view.error = None;
            self.view.wanted = Some(command);
            worker.send(command);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::SURFACE.to_normalized_gamma_f32()
    }
}

impl View {
    /// Draws the window and returns what the user asked the service to do.
    fn show(&mut self, ui: &mut Ui) -> Option<Control> {
        let mut command = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let side = ((ui.available_width() - MAX_WIDTH) / 2.0).max(MARGIN);
            let width = ui.available_width() - 2.0 * side;
            let margin = Margin { top: 14, bottom: 16, ..Margin::ZERO };
            egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(side);
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(width);
                            ui.spacing_mut().item_spacing = egui::vec2(8.0, 12.0);
                            self.header(ui);
                            if let Some(e) = &self.error
                                && widgets::error(ui, e)
                            {
                                self.error = None;
                            }
                            if self.in_settings {
                                self.settings(ui);
                            } else {
                                command = self.overview(ui);
                            }
                        },
                    );
                });
            });
        });
        command
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let title = if self.in_settings { "Settings" } else { "Ember" };
            ui.label(theme::display(title, 22.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if self.in_settings { "Done" } else { "Settings" };
                if widgets::pill(ui, label).clicked() {
                    self.in_settings = !self.in_settings;
                }
            });
        });
    }
}

#[cfg(test)]
mod tests;
