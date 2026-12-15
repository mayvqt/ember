//! Reads sensors and talks to emberd off the drawing thread, so neither a
//! slow drive nor a password prompt can freeze the window.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use ember_core::gpu::{Gpu, Gpus, can_cool, can_limit, hottest};
use ember_core::hwmon::{Reading, Sensors, cpu_name};
use ember_core::service::{Service, State};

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
    /// What emberd was asked to do, or why it cannot be reached. None when
    /// no card here can be controlled.
    pub state: Option<Result<State, String>>,
}

impl Snapshot {
    pub fn gpu(&self) -> Option<&Gpu> {
        hottest(&self.gpus).or(self.gpus.first())
    }

    pub fn gpu_celsius(&self) -> Option<f32> {
        self.gpu()?.celsius
    }
}

pub struct Worker {
    commands: Sender<State>,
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

    pub fn send(&self, wanted: State) {
        // The worker only stops when the window closes.
        let _ = self.commands.send(wanted);
    }
}

fn work(inbox: &Receiver<State>, outbox: &Sender<Result<Snapshot, String>>, ctx: &egui::Context) {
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
        if can_limit(&snapshot.gpus) || can_cool(&snapshot.gpus) {
            let service = service.get_or_insert_with(Service::connect);
            snapshot.state = Some(service.as_ref().map_err(Clone::clone).and_then(Service::state));
        }
        if outbox.send(Ok(snapshot.clone())).is_err() {
            return;
        }
        ctx.request_repaint();

        let mut wanted = match inbox.recv_timeout(INTERVAL) {
            Ok(state) => Some(state),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Dragging the slider queues many; only the newest matters.
        while let Ok(newer) = inbox.try_recv() {
            wanted = Some(newer);
        }
        if let (Some(wanted), Some(Ok(service))) = (wanted, &service) {
            // Each half has its own permission, so only what changed is sent.
            let now = snapshot.state.as_ref().and_then(|state| state.as_ref().ok());
            let power = match now.is_none_or(|now| now.control != wanted.control) {
                true => service.set(wanted.control),
                false => Ok(()),
            };
            let fans = match now.is_none_or(|now| now.fans != wanted.fans) {
                true => service.set_fans(wanted.fans),
                false => Ok(()),
            };
            if let Err(e) = power.and(fans) {
                let _ = outbox.send(Err(e));
            }
        }
    }
}
