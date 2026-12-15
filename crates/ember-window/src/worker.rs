//! Reads sensors and talks to emberd off the drawing thread, so neither a
//! slow drive nor a password prompt can freeze the window.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use ember_core::fan::FLOORS;
use ember_core::gpu::{Gpu, Gpus, can_cool, can_limit, hottest};
use ember_core::hwmon::{Reading, Sensors, cpu_name};
use ember_core::service::{FanStatus, Service, State};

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
    pub fan_status: FanStatus,
}

/// What the window asks emberd to do. Cards are named by PCI address.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Set(State),
    /// A card's slowest steady fan speed.
    Floor(String, u8),
    /// Find that speed by trying.
    Calibrate(String),
}

impl Snapshot {
    pub fn gpu(&self) -> Option<&Gpu> {
        hottest(&self.gpus).or(self.gpus.first())
    }

    pub fn gpu_celsius(&self) -> Option<f32> {
        self.gpu()?.celsius
    }

    /// The shown card's slowest steady fan speed.
    pub fn floor(&self) -> u8 {
        let floor = self.gpu().and_then(|gpu| self.fan_status.floors.get(&gpu.pci));
        floor.copied().unwrap_or(*FLOORS.start())
    }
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
        if can_limit(&snapshot.gpus) || can_cool(&snapshot.gpus) {
            let service = service.get_or_insert_with(Service::connect);
            snapshot.state = Some(service.as_ref().map_err(Clone::clone).and_then(Service::state));
        }
        if let (true, Some(Ok(service))) = (can_cool(&snapshot.gpus), &service)
            && let Ok(status) = service.fan_status()
        {
            // A search runs in the service, so this is how its failure shows.
            if !status.problem.is_empty() && status.problem != snapshot.fan_status.problem {
                let _ = outbox.send(Err(status.problem.clone()));
            }
            snapshot.fan_status = status;
        }
        if outbox.send(Ok(snapshot.clone())).is_err() {
            return;
        }
        ctx.request_repaint();

        let first = match inbox.recv_timeout(INTERVAL) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let Some(Ok(service)) = &service else { continue };
        // Dragging a slider queues many of a kind; only the newest matters.
        let mut newest: [Option<Command>; 3] = [None, None, None];
        for command in first.into_iter().chain(inbox.try_iter()) {
            let kind = match command {
                Command::Set(_) => 0,
                Command::Floor(..) => 1,
                Command::Calibrate(_) => 2,
            };
            newest[kind] = Some(command);
        }
        for command in newest.into_iter().flatten() {
            let sent = match command {
                Command::Set(wanted) => set(service, &snapshot, wanted),
                Command::Floor(card, floor) => service.set_fan_floor(&card, floor),
                Command::Calibrate(card) => service.calibrate_fans(&card),
            };
            if let Err(e) = sent {
                let _ = outbox.send(Err(e));
            }
        }
    }
}

/// Power and fans each have their own permission, so only what changed is sent.
fn set(service: &Service, snapshot: &Snapshot, wanted: State) -> Result<(), String> {
    let now = snapshot.state.as_ref().and_then(|state| state.as_ref().ok());
    let power = match now.is_none_or(|now| now.control != wanted.control) {
        true => service.set(wanted.control),
        false => Ok(()),
    };
    let fans = match now.is_none_or(|now| now.fans != wanted.fans) {
        true => service.set_fans(wanted.fans),
        false => Ok(()),
    };
    power.and(fans)
}
