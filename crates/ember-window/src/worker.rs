//! Reads sensors and talks to emberd off the drawing thread, so neither a
//! slow drive nor a password prompt can freeze the window.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use ember_core::gpu::{Gpu, Gpus, hottest};
use ember_core::hwmon::{Reading, Sensors, cpu_name};
use ember_core::power::Preset;
use ember_core::service::{Control, Service};

const INTERVAL: Duration = Duration::from_secs(1);
const DRIVES_INTERVAL: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub cpu_name: String,
    pub cpu: Option<f32>,
    pub cores: Vec<Reading>,
    pub gpus: Vec<Gpu>,
    pub drives: Vec<Reading>,
    pub board: Vec<Reading>,
    /// Why power control is unavailable, or its state.
    pub control: Option<Result<Control, String>>,
}

impl Snapshot {
    pub fn gpu(&self) -> Option<&Gpu> {
        hottest(&self.gpus).or(self.gpus.first())
    }

    pub fn gpu_celsius(&self) -> Option<f32> {
        self.gpu()?.celsius
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Preset(Preset),
    Auto(bool, u8),
}

pub struct Worker {
    commands: Sender<Command>,
    updates: Receiver<Result<Snapshot, String>>,
}

impl Worker {
    pub fn start(ctx: egui::Context) -> Self {
        let (commands, inbox) = channel();
        let (outbox, updates) = channel();
        thread::spawn(move || work(&inbox, &outbox, &ctx));
        Self { commands, updates }
    }

    pub fn next(&self) -> Option<Result<Snapshot, String>> {
        self.updates.try_recv().ok()
    }

    pub fn send(&self, command: Command) {
        // The worker only stops when the window closes.
        let _ = self.commands.send(command);
    }
}

fn work(inbox: &Receiver<Command>, outbox: &Sender<Result<Snapshot, String>>, ctx: &egui::Context) {
    let sensors = Sensors::find();
    let gpus = Gpus::find().unwrap_or_else(|e| {
        let _ = outbox.send(Err(e));
        Gpus::default()
    });
    let mut service = None;
    let mut drives_read: Option<Instant> = None;
    let mut snapshot = Snapshot {
        cpu_name: cpu_name().unwrap_or_else(|| "Processor".into()),
        ..Default::default()
    };
    loop {
        snapshot.cpu = sensors.cpu();
        snapshot.cores = sensors.cores();
        snapshot.gpus = gpus.read();
        snapshot.board = sensors.board();
        if drives_read.is_none_or(|at| at.elapsed() >= DRIVES_INTERVAL) {
            drives_read = Some(Instant::now());
            snapshot.drives = sensors.drives();
        }
        if snapshot.gpus.iter().any(|gpu| gpu.limits.is_some()) {
            let service = service.get_or_insert_with(Service::connect);
            snapshot.control =
                Some(service.as_ref().map_err(Clone::clone).and_then(Service::control));
        }
        if outbox.send(Ok(snapshot.clone())).is_err() {
            return;
        }
        ctx.request_repaint();

        let mut command = match inbox.recv_timeout(INTERVAL) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Dragging the slider queues many; only the newest matters.
        while let Ok(newer) = inbox.try_recv() {
            command = Some(newer);
        }
        if let (Some(command), Some(Ok(service))) = (command, &service) {
            let result = match command {
                Command::Preset(preset) => service.set_preset(preset),
                Command::Auto(on, target) => service.set_auto(on, target),
            };
            if let Err(e) = result {
                let _ = outbox.send(Err(e));
            }
        }
    }
}
