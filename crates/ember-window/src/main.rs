//! Ember's window: every reading at a glance, GPU power and fans, and the
//! settings.
// It is its own program so the tray never carries the cost of a GUI toolkit.

mod controls;
mod curve;
mod history;
mod overview;
mod sensors;
mod settings;
mod theme;
mod widgets;
mod worker;

use std::path::PathBuf;
use std::process::ExitCode;

use eframe::egui::{self, Align, Layout, Margin, ScrollArea, Ui};
use ember_core::config::Config;
use ember_core::service::{State, claim};
use history::History;
use worker::{Command, Snapshot, Worker};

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
            .with_inner_size([440.0, 700.0])
            .with_min_inner_size([360.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Ember",
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            let worker = Worker::start(cc.egui_ctx.clone());
            let view = View { config, config_path, ..View::default() };
            Ok(Box::new(Ember { worker, view }))
        }),
    )
    .map_err(|e| format!("cannot open the window: {e}"))
}

struct Ember {
    worker: Worker,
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
    wanted: Option<State>,
    /// The same for the slowest steady fan speed.
    floor: Option<u8>,
    error: Option<String>,
    tab: Tab,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Overview,
    Gpu,
    Sensors,
    Settings,
}

impl Tab {
    const ALL: [Self; 4] = [Self::Overview, Self::Gpu, Self::Sensors, Self::Settings];

    fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Gpu => "GPU",
            Self::Sensors => "Sensors",
            Self::Settings => "Settings",
        }
    }
}

impl eframe::App for Ember {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        while let Some(update) = self.worker.next() {
            match update {
                Ok(snapshot) => {
                    self.view.history.push(snapshot.cpu, snapshot.gpu_celsius());
                    if matches!(&snapshot.state, Some(Ok(now)) if self.view.wanted == Some(*now)) {
                        self.view.wanted = None;
                    }
                    if self.view.floor == Some(snapshot.floor()) {
                        self.view.floor = None;
                    }
                    self.view.snapshot = snapshot;
                }
                Err(e) => {
                    self.view.wanted = None;
                    self.view.floor = None;
                    self.view.error = Some(e);
                }
            }
        }
        if let Some(command) = self.view.show(ui) {
            self.view.error = None;
            self.view.expect(&command);
            self.worker.send(command);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::SURFACE.to_normalized_gamma_f32()
    }
}

impl View {
    /// Shows what was asked for until the service answers.
    fn expect(&mut self, command: &Command) {
        match command {
            Command::Set(state) => self.wanted = Some(*state),
            Command::Floor(_, floor) => self.floor = Some(*floor),
            Command::Calibrate(_) => {}
        }
    }

    /// Draws the window and returns what the user asked the service to do.
    fn show(&mut self, ui: &mut Ui) -> Option<Command> {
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
                            let gpu = self.snapshot.gpu();
                            match self.tab {
                                Tab::Overview => self.overview(ui),
                                Tab::Gpu => command = gpu.and_then(|gpu| self.controls(ui, gpu)),
                                Tab::Sensors => self.sensors(ui),
                                Tab::Settings => self.settings(ui),
                            }
                        },
                    );
                });
            });
        });
        command
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.label(theme::display("Ember", 22.0));
        // The GPU tab holds only controls, so it goes when there are none.
        let controls = self.snapshot.gpu().is_some_and(|g| g.limits.is_some() || g.fans.is_some());
        let tabs: Vec<_> =
            Tab::ALL.into_iter().filter(|tab| *tab != Tab::Gpu || controls).collect();
        if !tabs.contains(&self.tab) {
            self.tab = Tab::Overview;
        }
        let titles: Vec<_> = tabs.iter().map(|tab| tab.title()).collect();
        let chosen = tabs.iter().position(|tab| *tab == self.tab);
        let bar = egui::Frame::new().fill(theme::CARD).corner_radius(16).inner_margin(4);
        if let Some(i) = bar.show(ui, |ui| widgets::segmented(ui, &titles, chosen)).inner {
            self.tab = tabs[i];
        }
    }
}

#[cfg(test)]
mod tests;
