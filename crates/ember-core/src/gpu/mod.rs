//! Graphics cards: NVIDIA through its management library, AMD and Intel
//! through sysfs.

mod amd;
mod amd_fans;
mod intel;
mod nvidia;
mod pci_names;

use std::path::Path;

use crate::fan::{Order, Support};
use crate::power::Limits;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fan {
    Percent(u32),
    Rpm(u32),
}

impl std::fmt::Display for Fan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Percent(0) | Self::Rpm(0) => write!(f, "Off"),
            Self::Percent(n) => write!(f, "{n}%"),
            Self::Rpm(n) => write!(f, "{n} RPM"),
        }
    }
}

/// One card now. Anything the card does not report is None.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gpu {
    pub name: String,
    /// The card's PCI address, which tells it from another of the same name.
    pub pci: String,
    /// Powered down by the laptop's hybrid graphics; nothing else is read.
    pub asleep: bool,
    pub celsius: Option<f32>,
    /// The hottest spot on the chip, where the card reports one.
    pub hotspot: Option<f32>,
    /// The hottest the card is meant to run, by its own account.
    pub max_celsius: Option<f32>,
    /// The same for its hotspot, which has a limit of its own.
    pub max_hotspot: Option<f32>,
    pub watts: Option<f32>,
    pub megahertz: Option<u32>,
    pub fan: Option<Fan>,
    /// The power limit in force, in watts.
    pub limit: Option<f32>,
    /// None when the card's power limit cannot be changed.
    pub limits: Option<Limits>,
    /// None when the card's fans cannot be set.
    pub fans: Option<Support>,
}

impl Gpu {
    /// Where this card counts as very hot: its own figure, or 90 °C when it
    /// gives none. Kept within reason, as sensors do report nonsense.
    pub fn very_hot(&self) -> f32 {
        self.max_celsius.map_or(90.0, |max| max.clamp(70.0, 95.0))
    }

    /// How far past very hot the card is, in °C, on whichever sensor is worse:
    /// a hotspot can be at its limit while the card as a whole reads cool.
    pub fn over_very_hot(&self) -> Option<f32> {
        let whole = self.celsius.map(|celsius| celsius - self.very_hot());
        let hotspot = self.hotspot.zip(self.max_hotspot).map(|(now, max)| now - max);
        whole.zip(hotspot).map(|(whole, hotspot)| whole.max(hotspot)).or(whole).or(hotspot)
    }
}

#[derive(Default)]
pub struct Gpus {
    nvidia: nvidia::Cards,
    amd: Vec<amd::Card>,
    intel: Vec<intel::Card>,
}

impl Gpus {
    pub fn find() -> Result<Self, String> {
        Ok(Self {
            nvidia: nvidia::Cards::find()?,
            amd: amd::find(Path::new(crate::hwmon::ROOT)),
            intel: intel::find(Path::new("/sys/class/drm")),
        })
    }

    pub fn read(&self) -> Vec<Gpu> {
        let mut gpus = self.nvidia.read();
        gpus.extend(self.amd.iter().map(amd::Card::read));
        gpus.extend(self.intel.iter().map(intel::Card::read));
        gpus
    }

    /// Sets the limit of the card at `index` in what `read` returns. Needs root.
    pub fn set_limit(&self, index: usize, watts: f32) -> Result<(), String> {
        match self.card(index) {
            Card::Nvidia(index) => self.nvidia.set_limit(index, watts),
            Card::Amd(card) => card.set_limit(watts),
            Card::Intel(card) => card.set_limit(watts),
        }
    }

    /// Tells the fans of the card at `index` what to do. Needs root.
    pub fn set_fans(&self, index: usize, order: Order) -> Result<(), String> {
        match self.card(index) {
            Card::Nvidia(index) => self.nvidia.set_fans(index, order),
            Card::Amd(card) => card.set_fans(order),
            Card::Intel(_) => Err("Intel cards run their own fans".into()),
        }
    }

    /// How fast each fan of the card at `index` turns, in RPM.
    pub fn fan_rpms(&self, index: usize) -> Vec<u32> {
        match self.card(index) {
            Card::Nvidia(index) => self.nvidia.fan_rpms(index),
            Card::Amd(card) => card.fan_rpms(),
            Card::Intel(_) => Vec::new(),
        }
    }

    fn card(&self, index: usize) -> Card<'_> {
        let Some(index) = index.checked_sub(self.nvidia.len()) else {
            return Card::Nvidia(index);
        };
        match index.checked_sub(self.amd.len()) {
            None => Card::Amd(&self.amd[index]),
            Some(index) => Card::Intel(&self.intel[index]),
        }
    }
}

/// A card by its place in what `read` returns.
enum Card<'a> {
    Nvidia(usize),
    Amd(&'a amd::Card),
    Intel(&'a intel::Card),
}

/// The hottest card that reports a temperature, which is the one working.
pub fn hottest(gpus: &[Gpu]) -> Option<&Gpu> {
    gpus.iter()
        .filter(|g| g.celsius.is_some())
        .max_by(|a, b| a.celsius.partial_cmp(&b.celsius).unwrap_or(std::cmp::Ordering::Equal))
}

/// Whether any card's power limit can be changed.
pub fn can_limit(gpus: &[Gpu]) -> bool {
    gpus.iter().any(|gpu| gpu.limits.is_some())
}

/// Whether any card's fans can be set.
pub fn can_cool(gpus: &[Gpu]) -> bool {
    gpus.iter().any(|gpu| gpu.fans.is_some())
}

/// Reading a card that hybrid graphics has powered down would wake it.
fn is_asleep(pci_device: &Path) -> bool {
    crate::hwmon::text(&pci_device.join("power/runtime_status")).as_deref() == Some("suspended")
}

/// The lowest limit offered, as a share of the default, for cards that claim
/// to accept anything. On Intel's, zero would even remove the limit.
const LOWEST: f32 = 0.40;

fn limits(min: f32, max: f32, default: f32) -> Option<Limits> {
    let min = min.max(default * LOWEST);
    (max > min && default > 0.0).then_some(Limits { min, max, default })
}

/// Writes a limit to a sysfs file that takes microwatts.
fn write_limit(file: &Path, card: &str, watts: f32) -> Result<(), String> {
    let microwatts = (f64::from(watts) * 1e6).round() as u64;
    std::fs::write(file, microwatts.to_string())
        .map_err(|e| format!("{card} refused a {watts:.0} W power limit: {e}"))
}
