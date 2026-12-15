use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::{Fan, Gpu, is_asleep, limits, pci_names};
use crate::hwmon::{chips, inputs, number, text};
use crate::power::Limits;

pub struct Card {
    drm: PathBuf,
    pci_device: PathBuf,
    name: String,
    /// Only discrete cards have one; integrated graphics share the CPU's heat.
    hwmon: Option<PathBuf>,
    temperature: Option<PathBuf>,
    energy: Option<PathBuf>,
    /// The file holding the sustained power limit.
    limit: Option<PathBuf>,
    limits: Option<Limits>,
    /// Intel counts energy; power is how fast the count grows.
    last_energy: Cell<Option<(Instant, f64)>>,
}

/// Looks under `/sys/class/drm`, as integrated graphics have no hwmon.
pub fn find(root: &Path) -> Vec<Card> {
    chips(root)
        .into_iter()
        // Skips the outputs, such as card1-DP-1.
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.strip_prefix("card").is_some_and(|n| n.parse::<u32>().is_ok())
        })
        .filter(|drm| {
            let driver = std::fs::read_link(drm.join("device/driver")).unwrap_or_default();
            driver.ends_with("i915") || driver.ends_with("xe")
        })
        .map(Card::open)
        .collect()
}

impl Card {
    fn open(drm: PathBuf) -> Self {
        let pci_device = drm.join("device");
        let hwmon = chips(&pci_device.join("hwmon")).into_iter().next();
        let mut card = Self {
            name: pci_names::of(&pci_device).unwrap_or_else(|| "Intel Graphics".into()),
            drm,
            pci_device,
            hwmon: None,
            temperature: None,
            energy: None,
            limit: None,
            limits: None,
            last_energy: Cell::new(None),
        };
        let Some(hwmon) = hwmon else { return card };
        let sensors = inputs(&hwmon);
        let package = sensors.iter().position(|(label, _)| label.as_deref() == Some("pkg"));
        card.temperature = sensors.into_iter().nth(package.unwrap_or(0)).map(|(_, input)| input);
        // Channel 1 is the whole card, 2 the chip; which exists varies by card.
        for channel in [1, 2] {
            let energy = hwmon.join(format!("energy{channel}_input"));
            if card.energy.is_none() && energy.exists() {
                card.energy = Some(energy);
            }
            let limit = hwmon.join(format!("power{channel}_max"));
            let rated = number(&hwmon.join(format!("power{channel}_rated_max")));
            if card.limits.is_none()
                && limit.exists()
                && let Some(rated) = rated.map(|microwatts| microwatts / 1e6)
            {
                card.limits = limits(0.0, rated, rated);
                card.limit = Some(limit);
            }
        }
        card.hwmon = Some(hwmon);
        card
    }

    pub fn read(&self) -> Gpu {
        let mut gpu = Gpu { name: self.name.clone(), limits: self.limits, ..Gpu::default() };
        if is_asleep(&self.pci_device) {
            gpu.asleep = true;
            self.last_energy.set(None);
            return gpu;
        }
        gpu.celsius = self.temperature.as_deref().and_then(number).map(|t| t / 1000.0);
        gpu.watts = self.watts();
        let clock = ["gt_act_freq_mhz", "device/tile0/gt0/freq0/act_freq"];
        gpu.megahertz =
            clock.iter().find_map(|file| number(&self.drm.join(file))).map(|mhz| mhz as u32);
        let fan = self.hwmon.as_ref().and_then(|hwmon| number(&hwmon.join("fan1_input")));
        gpu.fan = fan.map(|rpm| Fan::Rpm(rpm as u32));
        // Zero means no limit is in force, which is the card's rating.
        let limit = self.limit.as_deref().and_then(number).map(|microwatts| microwatts / 1e6);
        gpu.limit = match limit {
            Some(0.0) => self.limits.map(|limits| limits.default),
            limit => limit,
        };
        gpu
    }

    /// Average power since the last call; None the first time.
    fn watts(&self) -> Option<f32> {
        let microjoules: f64 = text(self.energy.as_deref()?)?.parse().ok()?;
        let now = Instant::now();
        let (then, before) = self.last_energy.replace(Some((now, microjoules)))?;
        let seconds = now.duration_since(then).as_secs_f64();
        // The count restarts when it overflows.
        (seconds > 0.0 && microjoules >= before)
            .then(|| ((microjoules - before) / 1e6 / seconds) as f32)
    }

    pub fn set_limit(&self, watts: f32) -> Result<(), String> {
        let file = self.limit.as_ref().ok_or("this card has no power limit")?;
        let microwatts = (f64::from(watts) * 1e6).round() as u64;
        std::fs::write(file, microwatts.to_string())
            .map_err(|e| format!("{} refused a {watts:.0} W power limit: {e}", self.name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Tree;

    fn card(driver: &str, files: &[(&str, &str)]) -> (Tree, Vec<Card>) {
        let tree = Tree::new(files);
        std::fs::create_dir_all(tree.path().join("card0-DP-1")).unwrap();
        let link = tree.path().join("card0/device/driver");
        std::os::unix::fs::symlink(format!("/drivers/{driver}"), link).unwrap();
        let cards = find(tree.path());
        (tree, cards)
    }

    #[test]
    fn reads_and_limits_an_arc_card() {
        let (tree, cards) = card(
            "xe",
            &[
                ("card0/device/hwmon/hwmon3/temp2_label", "pkg"),
                ("card0/device/hwmon/hwmon3/temp2_input", "58000"),
                ("card0/device/hwmon/hwmon3/temp3_label", "vram"),
                ("card0/device/hwmon/hwmon3/temp3_input", "70000"),
                ("card0/device/hwmon/hwmon3/energy1_input", "5000000"),
                ("card0/device/hwmon/hwmon3/power1_max", "0"),
                ("card0/device/hwmon/hwmon3/power1_rated_max", "190000000"),
                ("card0/device/hwmon/hwmon3/fan1_input", "900"),
                ("card0/device/tile0/gt0/freq0/act_freq", "2400"),
            ],
        );
        assert_eq!(cards.len(), 1);
        let gpu = cards[0].read();
        assert_eq!((gpu.celsius, gpu.megahertz), (Some(58.0), Some(2400)));
        assert_eq!((gpu.fan, gpu.watts), (Some(Fan::Rpm(900)), None));
        assert_eq!(gpu.limit, Some(190.0), "no limit in force means the rating");

        let energy = tree.path().join("card0/device/hwmon/hwmon3/energy1_input");
        std::fs::write(energy, "9000000").unwrap();
        assert!(cards[0].read().watts.is_some_and(|watts| watts > 0.0));
        cards[0].set_limit(150.0).unwrap();
        assert_eq!(cards[0].read().limit, Some(150.0));
    }

    #[test]
    fn integrated_graphics_have_a_clock_only() {
        let (_tree, cards) =
            card("i915", &[("card0/gt_act_freq_mhz", "1150"), ("card0/device/vendor", "0x8086")]);
        let gpu = cards[0].read();
        assert_eq!((gpu.megahertz, gpu.celsius, gpu.limits), (Some(1150), None, None));
    }

    #[test]
    fn leaves_other_drivers_alone() {
        let (_tree, cards) = card("nvidia", &[("card0/device/vendor", "0x10de")]);
        assert!(cards.is_empty());
    }
}
