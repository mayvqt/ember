//! Keeps the latest readings, reading slow or costly things less often.

use std::time::{Duration, Instant};

use ember_core::gpu::{Gpu, Gpus, hottest};
use ember_core::hwmon::{Reading, Sensors};
use ember_core::service::{Control, Service};

/// Drives are asked rarely so they can sleep; new devices are also picked up
/// at this pace.
const SLOW: Duration = Duration::from_secs(30);

pub struct Monitor {
    sensors: Sensors,
    gpus: Gpus,
    service: Option<Service>,
    last_slow: Option<Instant>,
    pub latest: Latest,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Latest {
    pub cpu: Option<f32>,
    pub gpus: Vec<Gpu>,
    /// None while emberd cannot be reached.
    pub control: Option<Control>,
}

impl Latest {
    pub fn gpu(&self) -> Option<f32> {
        hottest(&self.gpus)?.celsius
    }

    pub fn can_limit_gpu(&self) -> bool {
        self.gpus.iter().any(|gpu| gpu.limits.is_some())
    }
}

impl Monitor {
    pub fn new(gpus: Gpus) -> Self {
        Self {
            sensors: Sensors::default(),
            gpus,
            service: None,
            last_slow: None,
            latest: Latest::default(),
        }
    }

    /// Reads everything due. Drives are returned only when they were read.
    pub fn tick(&mut self) -> Vec<Reading> {
        let slow = self.last_slow.is_none_or(|at| at.elapsed() >= SLOW);
        if slow {
            self.last_slow = Some(Instant::now());
            self.sensors = Sensors::find();
        }
        self.latest.cpu = self.sensors.cpu();
        self.latest.gpus = self.gpus.read();
        // While emberd is unreachable each try costs a round trip.
        if self.latest.can_limit_gpu() && (slow || self.latest.control.is_some()) {
            self.latest.control = self.service().and_then(|s| s.control()).ok();
        }
        if slow { self.sensors.drives() } else { Vec::new() }
    }

    pub fn change(
        &mut self,
        change: impl FnOnce(&Service) -> Result<(), String>,
    ) -> Result<(), String> {
        change(self.service()?)?;
        self.last_slow = None;
        Ok(())
    }

    fn service(&mut self) -> Result<&Service, String> {
        if self.service.is_none() {
            self.service = Some(Service::connect()?);
        }
        self.service.as_ref().ok_or_else(|| "not connected".into())
    }
}
