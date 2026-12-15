//! A Radeon's fans. Older cards take a speed; RX 7000 and newer take only a
//! curve, and only when overdrive is enabled on the kernel command line.

use std::fs::write;
use std::io::{Error, ErrorKind, Result};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use crate::fan::{Order, Support};
use crate::hwmon::text;

pub enum Fans {
    Pwm {
        hwmon: PathBuf,
    },
    Curve {
        file: PathBuf,
        /// What the card accepts; it refuses a whole curve over one point.
        temps: RangeInclusive<u8>,
        speeds: RangeInclusive<u8>,
    },
}

impl Fans {
    pub fn find(hwmon: &Path) -> Option<Self> {
        let file = hwmon.join("device/gpu_od/fan_ctrl/fan_curve");
        if let Some(shown) = text(&file) {
            let (temps, speeds) = (range(&shown, "temp", 'C')?, range(&shown, "speed", '%')?);
            return Some(Self::Curve { file, temps, speeds });
        }
        hwmon.join("pwm1_enable").exists().then(|| Self::Pwm { hwmon: hwmon.into() })
    }

    pub fn support(&self) -> Support {
        match self {
            Self::Pwm { .. } => Support::Speed,
            Self::Curve { .. } => Support::Curve,
        }
    }

    pub fn set(&self, order: Order) -> Result<()> {
        match (self, order) {
            (Self::Pwm { hwmon }, Order::Auto) => write(hwmon.join("pwm1_enable"), "2"),
            (Self::Pwm { hwmon }, Order::Speed(percent)) => {
                write(hwmon.join("pwm1_enable"), "1")?;
                let of_255 = (u32::from(percent) * 255 + 50) / 100;
                write(hwmon.join("pwm1"), of_255.to_string())
            }
            (Self::Curve { file, .. }, Order::Auto) => {
                write(file, "r")?;
                write(file, "c")
            }
            (Self::Curve { file, temps, speeds }, Order::Curve(points)) => {
                for (index, (temp, speed)) in points.into_iter().enumerate() {
                    let temp = temp.clamp(*temps.start(), *temps.end());
                    let speed = speed.clamp(*speeds.start(), *speeds.end());
                    write(file, format!("{index} {temp} {speed}"))?;
                }
                // Nothing takes effect until it is committed.
                write(file, "c")
            }
            _ => Err(Error::new(ErrorKind::InvalidInput, "the card does not work that way")),
        }
    }
}

/// One of the ranges the curve file lists, as in
/// `FAN_CURVE(hotspot temp): 25C 100C`.
fn range(shown: &str, what: &str, unit: char) -> Option<RangeInclusive<u8>> {
    let line = shown.lines().find(|line| line.starts_with("FAN_CURVE(") && line.contains(what))?;
    let mut ends = line.split_once(':')?.1.split_whitespace();
    let mut end = || ends.next()?.trim_end_matches(unit).parse::<u8>().ok();
    Some(end()?..=end()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Tree;

    #[test]
    fn older_cards_take_a_speed() {
        let tree = Tree::new(&[("pwm1_enable", "2"), ("pwm1", "0")]);
        let fans = Fans::find(tree.path()).unwrap();
        assert_eq!(fans.support(), Support::Speed);
        fans.set(Order::Speed(60)).unwrap();
        let read = |name| text(&tree.path().join(name));
        assert_eq!((read("pwm1_enable"), read("pwm1")), (Some("1".into()), Some("153".into())));
        fans.set(Order::Auto).unwrap();
        assert_eq!(read("pwm1_enable"), Some("2".into()));
        assert!(fans.set(Order::Curve([(40, 30); 5])).is_err());
    }

    #[test]
    fn newer_cards_take_a_curve() {
        let shown = "OD_FAN_CURVE:\n0: 0C 0%\n1: 0C 0%\n2: 0C 0%\n3: 0C 0%\n4: 0C 0%\nOD_RANGE:\n\
                     FAN_CURVE(hotspot temp): 25C 100C\nFAN_CURVE(fan speed): 15% 100%\n";
        let tree = Tree::new(&[("pwm1_enable", "2"), ("device/gpu_od/fan_ctrl/fan_curve", shown)]);
        let fans = Fans::find(tree.path()).unwrap();
        assert_eq!(fans.support(), Support::Curve);
        assert!(matches!(&fans, Fans::Curve { temps, speeds, .. }
            if (temps, speeds) == (&(25..=100), &(15..=100))));
        fans.set(Order::Curve([(40, 0), (50, 30), (60, 30), (80, 70), (90, 100)])).unwrap();
        assert!(fans.set(Order::Speed(60)).is_err());
    }

    #[test]
    fn cards_without_fan_files_are_left_alone() {
        assert!(Fans::find(Tree::new(&[("name", "amdgpu")]).path()).is_none());
    }
}
