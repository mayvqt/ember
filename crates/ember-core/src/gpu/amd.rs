use std::path::{Path, PathBuf};

use super::{Fan, Gpu, is_asleep, limits};
use crate::hwmon::{chips, inputs, number, text};
use crate::power::Limits;

const PCI_NAMES: &str = "/usr/share/hwdata/pci.ids";

pub struct Card {
    hwmon: PathBuf,
    name: String,
    temperature: Option<PathBuf>,
    limits: Option<Limits>,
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
        let edge = sensors.iter().position(|(label, _)| label.as_deref() == Some("edge"));
        let temperature = sensors.into_iter().nth(edge.unwrap_or(0)).map(|(_, input)| input);
        let file = |name| watts(&hwmon, name);
        let limits = file("power1_cap_max")
            .zip(file("power1_cap_default"))
            .and_then(|(max, default)| limits(file("power1_cap_min").unwrap_or(0.0), max, default));
        let name = text(&hwmon.join("device/device"))
            .and_then(|id| name_in(&std::fs::read_to_string(PCI_NAMES).ok()?, &id))
            .unwrap_or_else(|| "AMD Radeon".into());
        Self { hwmon, name, temperature, limits }
    }

    pub fn read(&self) -> Gpu {
        let mut gpu = Gpu { name: self.name.clone(), limits: self.limits, ..Gpu::default() };
        if is_asleep(&self.hwmon.join("device")) {
            gpu.asleep = true;
            return gpu;
        }
        let file = |name| number(&self.hwmon.join(name));
        gpu.celsius = self.temperature.as_deref().and_then(number).map(|t| t / 1000.0);
        // Which of the two exists depends on the card's generation.
        gpu.watts =
            watts(&self.hwmon, "power1_average").or_else(|| watts(&self.hwmon, "power1_input"));
        gpu.megahertz = file("freq1_input").map(|hertz| (hertz / 1e6).round() as u32);
        gpu.fan = file("fan1_input").map(|rpm| Fan::Rpm(rpm as u32));
        gpu.limit = watts(&self.hwmon, "power1_cap");
        gpu
    }

    pub fn set_limit(&self, watts: f32) -> Result<(), String> {
        let microwatts = (f64::from(watts) * 1e6).round() as u64;
        std::fs::write(self.hwmon.join("power1_cap"), microwatts.to_string())
            .map_err(|e| format!("{} refused a {watts:.0} W power limit: {e}", self.name))
    }
}

fn watts(hwmon: &Path, name: &str) -> Option<f32> {
    number(&hwmon.join(name)).map(|microwatts| microwatts / 1e6)
}

/// The marketing name pci.ids keeps in brackets after the chip's code name.
fn name_in(pci_ids: &str, device: &str) -> Option<String> {
    let device = device.trim_start_matches("0x");
    let line = pci_ids
        .lines()
        .skip_while(|line| !line.starts_with("1002 "))
        .skip(1)
        .take_while(|line| line.starts_with(['\t', '#']))
        .find_map(|line| line.strip_prefix('\t')?.strip_prefix(device)?.strip_prefix("  "))?;
    let name = line.split_once('[').map_or(line, |(_, rest)| rest.trim_end_matches(']'));
    Some(name.to_string())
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
            ("hwmon4/temp2_label", "junction"),
            ("hwmon4/temp2_input", "75000"),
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
        assert_eq!(gpu.celsius, Some(61.0));
        assert_eq!(gpu.watts, Some(180.0));
        assert_eq!(gpu.megahertz, Some(2310));
        assert_eq!(gpu.fan, Some(Fan::Rpm(1450)));
        assert_eq!(gpu.limits, Some(Limits { min: 0.0, max: 312.0, default: 272.0 }));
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

    #[test]
    fn finds_marketing_names() {
        let ids = "1001  Other\n\t73bf  Wrong\n1002  AMD\n\t73bf  Navi 21 [Radeon RX 6800]\n\t\t1002 0e3a  Sub\n1003  Next\n";
        assert_eq!(name_in(ids, "0x73bf").as_deref(), Some("Radeon RX 6800"));
        assert_eq!(name_in(ids, "0xffff"), None);
    }
}
