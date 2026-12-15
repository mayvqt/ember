//! Keeps the latest readings, reading slow or costly things less often.

use std::time::{Duration, Instant};

use ember_core::fan::Fans;
use ember_core::gpu::{Gpu, Gpus, can_cool, can_limit, hottest};
use ember_core::hwmon::{Reading, Sensors};
use ember_core::power::Control;
use ember_core::service::{Service, State};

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
    pub state: Option<State>,
}

impl Latest {
    pub fn gpu(&self) -> Option<f32> {
        hottest(&self.gpus)?.celsius
    }

    pub fn can_limit_gpu(&self) -> bool {
        can_limit(&self.gpus)
    }

    pub fn can_set_fans(&self) -> bool {
        can_cool(&self.gpus)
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
        let served = self.latest.can_limit_gpu() || self.latest.can_set_fans();
        if served && (slow || self.latest.state.is_some()) {
            self.latest.state = self.service().and_then(|s| s.state()).ok();
        }
        if slow { self.sensors.drives() } else { Vec::new() }
    }

    pub fn set_control(&mut self, control: Control) -> Result<(), String> {
        self.service()?.set(control)?;
        self.latest.state.get_or_insert_default().control = control;
        Ok(())
    }

    pub fn set_fans(&mut self, fans: Fans) -> Result<(), String> {
        self.service()?.set_fans(fans)?;
        self.latest.state.get_or_insert_default().fans = fans;
        Ok(())
    }

    fn service(&mut self) -> Result<&Service, String> {
        let service = match self.service.take() {
            Some(service) => service,
            None => Service::connect()?,
        };
        Ok(self.service.insert(service))
    }
}
