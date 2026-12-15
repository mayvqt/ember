use std::ffi::OsStr;
use std::path::PathBuf;

use nvml_wrapper::Nvml;
use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor, TemperatureThreshold};
use nvml_wrapper::error::NvmlError;

use super::{Fan, Gpu, is_asleep, limits};
use crate::fan::{Order, Support};
use crate::power::Limits;

struct Card {
    index: u32,
    name: String,
    pci_device: PathBuf,
    limits: Option<Limits>,
    max_celsius: Option<f32>,
    /// How many fans can be set, and the slowest and fastest they accept.
    fans: Option<(u32, u32, u32)>,
}

#[derive(Default)]
pub struct Cards {
    library: Option<Nvml>,
    cards: Vec<Card>,
}

impl Cards {
    /// Empty without NVIDIA's driver; an error when the driver is there but
    /// broken, as after an update that still needs a reboot.
    pub fn find() -> Result<Self, String> {
        let library = OsStr::new("libnvidia-ml.so.1");
        let nvml = match Nvml::builder().lib_path(library).init() {
            Ok(nvml) => nvml,
            Err(NvmlError::LibloadingError(_) | NvmlError::DriverNotLoaded) => {
                return Ok(Self::default());
            }
            Err(e) => {
                return Err(format!(
                    "NVIDIA's driver is not answering: {e}. If it was just updated, restart the PC"
                ));
            }
        };
        let cards = (0..nvml.device_count().map_err(explain)?)
            .map(|index| Card::open(&nvml, index).map_err(explain))
            .collect::<Result<_, _>>()?;
        Ok(Self { library: Some(nvml), cards })
    }

    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn read(&self) -> Vec<Gpu> {
        let Some(nvml) = &self.library else { return Vec::new() };
        self.cards.iter().map(|card| card.read(nvml)).collect()
    }

    pub fn set_limit(&self, index: usize, watts: f32) -> Result<(), String> {
        let nvml = self.library.as_ref().ok_or("NVIDIA's driver is not loaded")?;
        let card = &self.cards[index];
        let mut device = nvml.device_by_index(card.index).map_err(explain)?;
        device
            .set_power_management_limit((watts * 1000.0).round() as u32)
            .map_err(|e| format!("{} refused a {watts:.0} W power limit: {e}", card.name))
    }

    pub fn fan_rpms(&self, index: usize) -> Vec<u32> {
        let card = &self.cards[index];
        let device = self.library.as_ref().and_then(|nvml| nvml.device_by_index(card.index).ok());
        let (Some(device), Some((count, _, _))) = (device, card.fans) else { return Vec::new() };
        (0..count).filter_map(|fan| device.fan_speed_rpm(fan).ok()).collect()
    }

    pub fn set_fans(&self, index: usize, order: Order) -> Result<(), String> {
        let nvml = self.library.as_ref().ok_or("NVIDIA's driver is not loaded")?;
        let card = &self.cards[index];
        let (count, slowest, fastest) = card.fans.ok_or("this card's fans cannot be set")?;
        let mut device = nvml.device_by_index(card.index).map_err(explain)?;
        for fan in 0..count {
            match order {
                Order::Auto => device.set_default_fan_speed(fan),
                Order::Speed(percent) => {
                    device.set_fan_speed(fan, u32::from(percent).clamp(slowest, fastest))
                }
                Order::Curve(_) => Err(NvmlError::NotSupported),
            }
            .map_err(|e| format!("{} refused the fan setting: {e}", card.name))?;
        }
        Ok(())
    }
}

impl Card {
    fn open(nvml: &Nvml, index: u32) -> Result<Self, NvmlError> {
        let device = nvml.device_by_index(index)?;
        // NVML writes the PCI domain with eight digits, sysfs with four.
        let bus_id = device.pci_info()?.bus_id.to_lowercase();
        let bus_id = bus_id.strip_prefix("0000").unwrap_or(&bus_id);
        let range = device.power_management_limit_constraints();
        let default = device.power_management_limit_default();
        let limits = range.ok().zip(default.ok()).and_then(|(range, default)| {
            limits(watts(range.min_limit), watts(range.max_limit), watts(default))
        });
        let fans = device.num_fans().ok().filter(|count| *count > 0);
        let fans = fans.zip(device.min_max_fan_speed().ok()).map(|(n, (min, max))| (n, min, max));
        // Older drivers give only the point of throttling, a little above.
        let threshold = |which| device.temperature_threshold(which).ok().map(|t| t as f32);
        let max_celsius = threshold(TemperatureThreshold::GpuMax)
            .or_else(|| Some(threshold(TemperatureThreshold::Slowdown)? - 5.0));
        Ok(Self {
            index,
            name: device.name()?,
            pci_device: PathBuf::from("/sys/bus/pci/devices").join(bus_id),
            limits,
            max_celsius,
            fans,
        })
    }

    fn read(&self, nvml: &Nvml) -> Gpu {
        let mut gpu = Gpu {
            name: self.name.clone(),
            pci: self.pci_device.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            max_celsius: self.max_celsius,
            limits: self.limits,
            fans: self.fans.map(|_| Support::Speed),
            ..Gpu::default()
        };
        if is_asleep(&self.pci_device) {
            gpu.asleep = true;
            return gpu;
        }
        let Ok(device) = nvml.device_by_index(self.index) else { return gpu };
        gpu.celsius = device.temperature(TemperatureSensor::Gpu).ok().map(|t| t as f32);
        gpu.watts = device.power_usage().ok().map(watts);
        gpu.megahertz = device.clock_info(Clock::Graphics).ok();
        gpu.fan = device.fan_speed(0).ok().map(Fan::Percent);
        gpu.limit = device.power_management_limit().ok().map(watts);
        gpu
    }
}

fn watts(milliwatts: u32) -> f32 {
    milliwatts as f32 / 1000.0
}

fn explain(error: NvmlError) -> String {
    format!("cannot read the NVIDIA card: {error}")
}
