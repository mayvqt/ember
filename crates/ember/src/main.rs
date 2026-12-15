//! Ember in the system tray: temperatures, heat alerts, GPU power presets and
//! fan modes.

mod alerts;
mod icon;
mod monitor;
mod notify;
mod tray;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, SystemTime};

use alerts::Alerts;
use ember_core::config::Config;
use ember_core::gpu::Gpus;
use ember_core::hwmon::{Reading, Sensors};
use ember_core::service::claim;
use ksni::blocking::{Handle, TrayMethods};
use monitor::{Latest, Monitor};
use notify::notify;
use tray::{Action, TrayIcon};
use zbus::blocking::Connection;

const USAGE: &str = "usage: ember            run in the system tray
       ember status     print the temperatures once";
const BUS_NAME: &str = "io.github.mayvqt.Ember.Tray";

fn main() -> ExitCode {
    let result = match std::env::args().nth(1).as_deref() {
        None => App::start().and_then(App::run),
        Some("status") => print_status(),
        Some("-V" | "--version") => {
            println!("ember {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("-h" | "--help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(_) => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ember: {e}");
            ExitCode::FAILURE
        }
    }
}

fn print_status() -> Result<(), String> {
    let sensors = Sensors::find();
    let cpu = sensors.cpu().map(|celsius| Reading { label: "CPU".into(), celsius });
    for Reading { label, celsius } in cpu.into_iter().chain(sensors.drives()).chain(sensors.board())
    {
        println!("{label:<28} {celsius:>4.0} °C");
    }
    for gpu in Gpus::find()?.read() {
        match gpu.celsius {
            Some(celsius) => {
                println!("{:<28} {celsius:>4.0} °C  {}", gpu.name, tray::gpu_details(&gpu));
            }
            None => println!("{:<28} {}", gpu.name, if gpu.asleep { "asleep" } else { "–" }),
        }
    }
    Ok(())
}

struct App {
    bus: Connection,
    config_path: PathBuf,
    config_changed: Option<SystemTime>,
    config: Config,
    monitor: Monitor,
    alerts: Alerts,
    icon: Handle<TrayIcon>,
    /// What the icon shows, to leave it alone while nothing changed.
    shown: (Config, Latest),
    windows: Vec<Child>,
    receiver: Receiver<Action>,
}

impl App {
    fn start() -> Result<Self, String> {
        let bus = claim(BUS_NAME)?.ok_or("Ember is already running in the tray")?;
        let config_path = Config::path()?;
        let config = Config::load(&config_path)
            .inspect_err(|e| notify(&bus, "Ember cannot start: your settings have a mistake", e))?;
        // CPU temperatures still work without a graphics driver.
        let gpus = Gpus::find().unwrap_or_else(|e| {
            notify(&bus, "No GPU readings", &e);
            Gpus::default()
        });
        let (actions, receiver) = channel();
        let mut monitor = Monitor::new(gpus);
        monitor.tick();
        let shown = (config.clone(), rounded(&monitor.latest));
        let icon = TrayIcon { config: shown.0.clone(), latest: shown.1.clone(), actions };
        Ok(Self {
            bus,
            config_changed: modified(&config_path),
            config_path,
            config,
            monitor,
            alerts: Alerts::default(),
            // At login Ember can start before the bar does; wait for it.
            icon: icon
                .assume_sni_available(true)
                .spawn()
                .map_err(|e| format!("cannot add the tray icon: {e}"))?,
            shown,
            windows: Vec::new(),
            receiver,
        })
    }

    fn run(mut self) -> Result<(), String> {
        loop {
            match self.receiver.recv_timeout(Duration::from_secs(self.config.interval.into())) {
                Ok(Action::Quit) => return Ok(()),
                Ok(action) => {
                    if let Err(e) = self.act(action) {
                        notify(&self.bus, "That did not work", &e);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err("the tray stopped".into()),
            }
            self.tick();
            self.reload_config();
            self.refresh_icon();
        }
    }

    fn act(&mut self, action: Action) -> Result<(), String> {
        match action {
            Action::OpenWindow => self.open_window(),
            Action::Show(icon) => self.save(Config { icon, ..self.config.clone() }),
            Action::Alerts(alerts) => self.save(Config { alerts, ..self.config.clone() }),
            Action::Control(control) => self.monitor.set_control(control),
            Action::Fans(fans) => self.monitor.set_fans(fans),
            Action::Quit => Ok(()),
        }
    }

    fn tick(&mut self) {
        let drives = self.monitor.tick();
        self.windows.retain_mut(|window| matches!(window.try_wait(), Ok(None)));
        if !self.config.alerts {
            return;
        }
        let config = &self.config;
        let cpu = self.monitor.latest.cpu.map(|c| ("CPU".to_string(), c, config.cpu_alert));
        let gpus = self.monitor.latest.gpus.iter();
        let gpus = gpus.filter_map(|g| Some((g.name.clone(), g.celsius?, config.gpu_alert)));
        let drives = drives.into_iter().map(|d| (d.label, d.celsius, config.drive_alert));
        for (name, celsius, limit) in cpu.into_iter().chain(gpus).chain(drives) {
            if self.alerts.check(&name, celsius, limit) {
                let title = format!("{name} is at {celsius:.0} °C");
                notify(&self.bus, &title, &format!("Your alert is set to {limit} °C."));
            }
        }
        // A hotspot has its own limit, which no alert setting is about.
        for gpu in &self.monitor.latest.gpus {
            let Some((hotspot, max)) = gpu.hotspot.zip(gpu.max_hotspot) else { continue };
            if self.alerts.check(&format!("{} hotspot", gpu.name), hotspot, max as u8) {
                let title = format!("{}'s hotspot is at {hotspot:.0} °C", gpu.name);
                notify(
                    &self.bus,
                    &title,
                    &format!("The card should stay below {max:.0} °C there."),
                );
            }
        }
    }

    fn open_window(&mut self) -> Result<(), String> {
        let program = std::env::current_exe()
            .map_err(|e| format!("cannot find Ember's own folder: {e}"))?
            .with_file_name("ember-window");
        let window = Command::new(&program)
            .spawn()
            .map_err(|e| format!("cannot open {}: {e}", program.display()))?;
        self.windows.push(window);
        Ok(())
    }

    fn save(&self, config: Config) -> Result<(), String> {
        config.save(&self.config_path)
    }

    /// Picks up changes from the menu, the window or an editor alike.
    fn reload_config(&mut self) {
        let changed = modified(&self.config_path);
        if changed == self.config_changed {
            return;
        }
        self.config_changed = changed;
        match Config::load(&self.config_path) {
            Ok(config) => self.config = config,
            Err(e) => notify(&self.bus, "Your settings have a mistake", &e),
        }
    }

    fn refresh_icon(&mut self) {
        let now = (self.config.clone(), rounded(&self.monitor.latest));
        if now != self.shown {
            self.icon.update(|icon| (icon.config, icon.latest) = now.clone());
            self.shown = now;
        }
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    path.metadata().and_then(|m| m.modified()).ok()
}

/// Only what the icon can show, so it is not redrawn for invisible changes.
fn rounded(latest: &Latest) -> Latest {
    let mut latest = latest.clone();
    latest.cpu = latest.cpu.map(f32::round);
    for gpu in &mut latest.gpus {
        gpu.celsius = gpu.celsius.map(f32::round);
        gpu.watts = gpu.watts.map(f32::round);
    }
    latest
}
