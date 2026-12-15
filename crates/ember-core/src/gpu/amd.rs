use std::path::{Path, PathBuf};

use super::amd_fans::Fans;
use super::{Fan, Gpu, is_asleep, limits, pci_names, write_limit};
use crate::fan::Order;
use crate::hwmon::{chips, inputs, number, text};
use crate::power::Limits;

pub struct Card {
    hwmon: PathBuf,
    pci: String,
    name: String,
    temperature: Option<PathBuf>,
    hotspot: Option<PathBuf>,
    max_celsius: Option<f32>,
    max_hotspot: Option<f32>,
    limits: Option<Limits>,
    fans: Option<Fans>,
}

pub fn find(root: &Path) -> Vec<Card> {
    chips(root)
        .into_iter()
        .filter(|chip| text(&chip.join("name")).as_deref() == Some("amdgpu"))
        .map(Card::open)
        .collect()
}

impl Card {
    fn open(hwmon: PathBuf) -> Self {
        let sensors = inputs(&hwmon);
        let labelled = |name| sensors.iter().find(|(label, _)| label.as_deref() == Some(name));
        let temperature = labelled("edge").or(sensors.first()).map(|(_, input)| input.clone());
        let hotspot = labelled("junction").map(|(_, input)| input.clone());
        // The card throttles hard at a sensor's critical temperature; well
        // short of it is as hot as it should run.
        let max = |input: &Option<PathBuf>| {
            let input = input.as_ref()?;
            let file = input.file_name()?.to_str()?.replace("input", "crit");
            Some(number(&input.with_file_name(file))? / 1000.0 - 10.0)
        };
        let (max_celsius, max_hotspot) = (max(&temperature), max(&hotspot));
        let file = |name| watts(&hwmon, name);
        let limits = file("power1_cap_max")
            .zip(file("power1_cap_default"))
            .and_then(|(max, default)| limits(file("power1_cap_min").unwrap_or(0.0), max, default));
        let name = pci_names::of(&hwmon.join("device")).unwrap_or_else(|| "AMD Radeon".into());
        let fans = Fans::find(&hwmon);
        let device = hwmon.join("device").canonicalize().unwrap_or_default();
        let pci = device.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Self { hwmon, pci, name, temperature, hotspot, max_celsius, max_hotspot, limits, fans }
    }

    pub fn read(&self) -> Gpu {
        let mut gpu = Gpu {
            name: self.name.clone(),
            pci: self.pci.clone(),
            max_celsius: self.max_celsius,
            max_hotspot: self.max_hotspot,
            limits: self.limits,
            fans: self.fans.as_ref().map(Fans::support),
            ..Gpu::default()
        };
        if is_asleep(&self.hwmon.join("device")) {
            gpu.asleep = true;
            return gpu;
        }
        let file = |name| number(&self.hwmon.join(name));
        let celsius =
            |input: &Option<PathBuf>| input.as_deref().and_then(number).map(|t| t / 1000.0);
        gpu.celsius = celsius(&self.temperature);
        gpu.hotspot = celsius(&self.hotspot);
        // Which of the two exists depends on the card's generation.
        gpu.watts =
            watts(&self.hwmon, "power1_average").or_else(|| watts(&self.hwmon, "power1_input"));
        gpu.megahertz = file("freq1_input").map(|hertz| (hertz / 1e6).round() as u32);
        gpu.fan = file("fan1_input").map(|rpm| Fan::Rpm(rpm as u32));
        gpu.limit = watts(&self.hwmon, "power1_cap");
        gpu
    }

    pub fn set_limit(&self, watts: f32) -> Result<(), String> {
        write_limit(&self.hwmon.join("power1_cap"), &self.name, watts)
    }

    pub fn fan_rpms(&self) -> Vec<u32> {
        number(&self.hwmon.join("fan1_input")).map(|rpm| rpm as u32).into_iter().collect()
    }

    pub fn set_fans(&self, order: Order) -> Result<(), String> {
        let fans = self.fans.as_ref().ok_or("this card's fans cannot be set")?;
        fans.set(order).map_err(|e| format!("{} refused the fan setting: {e}", self.name))
    }
}

fn watts(hwmon: &Path, name: &str) -> Option<f32> {
    number(&hwmon.join(name)).map(|microwatts| microwatts / 1e6)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Tree;

    fn card(extra: &[(&str, &str)]) -> (Tree, Vec<Card>) {
        let mut files = vec![
            ("hwmon4/name", "amdgpu"),
            ("hwmon4/temp1_label", "edge"),
            ("hwmon4/temp1_input", "61000"),
            ("hwmon4/temp1_crit", "100000"),
            ("hwmon4/temp2_label", "junction"),
            ("hwmon4/temp2_input", "75000"),
            ("hwmon4/temp2_crit", "110000"),
            ("hwmon4/power1_average", "180000000"),
            ("hwmon4/power1_cap", "272000000"),
            ("hwmon4/power1_cap_default", "272000000"),
            ("hwmon4/power1_cap_min", "0"),
            ("hwmon4/power1_cap_max", "312000000"),
            ("hwmon4/freq1_input", "2310000000"),
            ("hwmon4/fan1_input", "1450"),
        ];
        files.extend_from_slice(extra);
        let tree = Tree::new(&files);
        let cards = find(tree.path());
        (tree, cards)
    }

    #[test]
    fn reads_and_limits_a_card() {
        let (_tree, cards) = card(&[]);
        let gpu = cards[0].read();
        assert_eq!((gpu.celsius, gpu.hotspot), (Some(61.0), Some(75.0)));
        assert_eq!((gpu.max_celsius, gpu.very_hot()), (Some(90.0), 90.0));
        assert_eq!((gpu.max_hotspot, gpu.over_very_hot()), (Some(100.0), Some(-25.0)));
        let hot_spot = Gpu { hotspot: Some(103.0), ..gpu };
        assert_eq!(hot_spot.over_very_hot(), Some(3.0), "the worse sensor decides");
        assert_eq!(gpu.watts, Some(180.0));
        assert_eq!(gpu.megahertz, Some(2310));
        assert_eq!(gpu.fan, Some(Fan::Rpm(1450)));
        assert_eq!(gpu.limits, Some(Limits { min: 108.8, max: 312.0, default: 272.0 }));
        cards[0].set_limit(190.4).unwrap();
        assert_eq!(cards[0].read().limit, Some(190.4));
    }

    #[test]
    fn leaves_a_sleeping_card_alone() {
        let (_tree, cards) = card(&[("hwmon4/device/power/runtime_status", "suspended\n")]);
        let gpu = cards[0].read();
        assert!(gpu.asleep);
        assert_eq!(gpu.celsius, None);
    }
}
