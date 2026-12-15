//! CPU, drive and motherboard temperatures from the kernel's hwmon files.

use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const ROOT: &str = "/sys/class/hwmon";

#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub label: String,
    pub celsius: f32,
}

#[derive(Debug)]
struct Sensor {
    label: String,
    input: PathBuf,
}

impl Sensor {
    /// None while the device is gone or asleep: its file then fails to read.
    fn read(&self) -> Option<Reading> {
        let celsius = number(&self.input)? / 1000.0;
        Some(Reading { label: self.label.clone(), celsius })
    }
}

#[derive(Debug, Default)]
pub struct Sensors {
    package: Option<Sensor>,
    cores: Vec<Sensor>,
    drives: Vec<Sensor>,
    board: Vec<Sensor>,
}

impl Sensors {
    pub fn find() -> Self {
        Self::find_in(Path::new(ROOT))
    }

    fn find_in(root: &Path) -> Self {
        let mut found = Self::default();
        for chip in chips(root) {
            let Some(name) = text(&chip.join("name")) else { continue };
            match name.as_str() {
                "coretemp" | "k10temp" | "zenpower" => found.add_cpu(&chip),
                "nvme" | "drivetemp" => found.add_drive(&chip),
                // Read through the gpu module instead.
                "amdgpu" | "i915" | "xe" | "nouveau" => {}
                _ => found.board.extend(inputs(&chip).into_iter().map(|(label, input)| {
                    let label = label.unwrap_or_else(|| file_number(&input));
                    Sensor { label: format!("{} {label}", chip_title(&name)), input }
                })),
            }
        }
        found
    }

    fn add_cpu(&mut self, chip: &Path) {
        for (label, input) in inputs(chip) {
            let label = label.unwrap_or_default();
            // Tdie is the real temperature where Tctl carries a fan offset.
            let headline = label.starts_with("Package id") || label == "Tdie" || label == "Tctl";
            if headline && (self.package.is_none() || label == "Tdie") {
                self.package = Some(Sensor { label: "CPU".into(), input });
            } else if label.starts_with("Core ") || label.starts_with("Tccd") {
                self.cores.push(Sensor { label, input });
            }
        }
    }

    fn add_drive(&mut self, chip: &Path) {
        // The first input is the drive's own overall temperature.
        if let Some((_, input)) = inputs(chip).into_iter().next() {
            let label = text(&chip.join("device/model")).unwrap_or_else(|| "Drive".into());
            self.drives.push(Sensor { label, input });
        }
    }

    pub fn cpu(&self) -> Option<f32> {
        Some(self.package.as_ref()?.read()?.celsius)
    }

    pub fn cores(&self) -> Vec<Reading> {
        read_all(&self.cores)
    }

    /// Asks the drives themselves, which can keep them from sleeping: call it
    /// far less often than the CPU.
    pub fn drives(&self) -> Vec<Reading> {
        read_all(&self.drives)
    }

    pub fn board(&self) -> Vec<Reading> {
        // Boards report unconnected sensors as zero, negative or 127.
        let mut readings = read_all(&self.board);
        readings.retain(|r| r.celsius > 0.0 && r.celsius < 126.0);
        readings
    }
}

pub fn cpu_name() -> Option<String> {
    let info = fs::read_to_string("/proc/cpuinfo").ok()?;
    let line = info.lines().find(|l| l.starts_with("model name"))?;
    Some(short_cpu_name(line.split_once(':')?.1))
}

fn short_cpu_name(full: &str) -> String {
    let plain = full.replace("(R)", "").replace("(TM)", "");
    let plain = plain.split(" CPU").next().unwrap_or_default();
    let words = plain.split_whitespace();
    words.take_while(|w| !w.ends_with("-Core")).collect::<Vec<_>>().join(" ")
}

pub(crate) fn chips(root: &Path) -> Vec<PathBuf> {
    let mut chips: Vec<_> =
        fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path()).collect();
    chips.sort_by_key(|path| (path.as_os_str().len(), path.clone()));
    chips
}

pub(crate) fn text(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

pub(crate) fn number(path: &Path) -> Option<f32> {
    text(path)?.parse().ok()
}

/// Each temperature file with its label, in the chip's own order.
pub(crate) fn inputs(chip: &Path) -> Vec<(Option<String>, PathBuf)> {
    (1..=64)
        .map(|n| (chip.join(format!("temp{n}_label")), chip.join(format!("temp{n}_input"))))
        .filter(|(_, input)| input.exists())
        .map(|(label, input)| (text(&label), input))
        .collect()
}

fn read_all(sensors: &[Sensor]) -> Vec<Reading> {
    sensors.iter().filter_map(Sensor::read).collect()
}

fn file_number(input: &Path) -> String {
    let name = input.file_name().unwrap_or_default().to_string_lossy();
    name.chars().filter(char::is_ascii_digit).collect()
}

fn chip_title(name: &str) -> String {
    match name {
        "acpitz" => "ACPI".into(),
        "asusec" => "ASUS".into(),
        "gigabyte_wmi" => "Gigabyte".into(),
        _ if name.starts_with("r8169") => "Ethernet".into(),
        _ if name.starts_with("iwlwifi") || name.starts_with("mt79") => "Wi-Fi".into(),
        _ => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Tree;

    #[test]
    fn sorts_chips_into_groups() {
        let tree = Tree::new(&[
            ("hwmon0/name", "coretemp"),
            ("hwmon0/temp1_label", "Package id 0"),
            ("hwmon0/temp1_input", "45000"),
            ("hwmon0/temp2_label", "Core 0"),
            ("hwmon0/temp2_input", "43000"),
            ("hwmon1/name", "nvme"),
            ("hwmon1/device/model", "Fast SSD  "),
            ("hwmon1/temp1_input", "38850"),
            ("hwmon1/temp2_input", "60000"),
            ("hwmon2/name", "gigabyte_wmi"),
            ("hwmon2/temp1_input", "31000"),
            ("hwmon2/temp2_input", "0"),
            ("hwmon3/name", "amdgpu"),
            ("hwmon3/temp1_input", "50000"),
        ]);
        let sensors = Sensors::find_in(tree.path());
        let reading = |label: &str, celsius| Reading { label: label.into(), celsius };
        assert_eq!(sensors.cpu(), Some(45.0));
        assert_eq!(sensors.cores(), [reading("Core 0", 43.0)]);
        assert_eq!(sensors.drives(), [reading("Fast SSD", 38.85)]);
        assert_eq!(sensors.board(), [reading("Gigabyte 1", 31.0)]);
    }

    #[test]
    fn prefers_tdie_over_offset_tctl() {
        let tree = Tree::new(&[
            ("hwmon0/name", "k10temp"),
            ("hwmon0/temp1_label", "Tctl"),
            ("hwmon0/temp1_input", "70000"),
            ("hwmon0/temp2_label", "Tdie"),
            ("hwmon0/temp2_input", "50000"),
            ("hwmon0/temp3_label", "Tccd1"),
            ("hwmon0/temp3_input", "49000"),
        ]);
        let sensors = Sensors::find_in(tree.path());
        assert_eq!(sensors.cpu(), Some(50.0));
        assert_eq!(sensors.cores().len(), 1);
    }

    #[test]
    fn shortens_cpu_names() {
        assert_eq!(
            short_cpu_name(" Intel(R) Core(TM) i7-10700K CPU @ 3.80GHz"),
            "Intel Core i7-10700K"
        );
        assert_eq!(short_cpu_name("AMD Ryzen 7 7800X3D 8-Core Processor"), "AMD Ryzen 7 7800X3D");
    }
}
