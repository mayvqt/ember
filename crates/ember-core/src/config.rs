//! The user's settings, in `~/.config/ember/config.toml`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Show {
    /// The hotter of the two.
    #[default]
    Hottest,
    Cpu,
    Gpu,
    /// One icon split in two. Some bars drop a second icon from one program.
    Both,
}

impl Show {
    pub const ALL: [Self; 4] = [Self::Hottest, Self::Cpu, Self::Gpu, Self::Both];

    pub fn title(self) -> &'static str {
        match self {
            Self::Hottest => "Hottest",
            Self::Cpu => "CPU",
            Self::Gpu => "GPU",
            Self::Both => "Both",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub icon: Show,
    /// Seconds between readings.
    pub interval: u8,
    pub alerts: bool,
    pub cpu_alert: u8,
    pub gpu_alert: u8,
    pub drive_alert: u8,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            icon: Show::default(),
            interval: 2,
            alerts: true,
            cpu_alert: 90,
            gpu_alert: 85,
            drive_alert: 75,
        }
    }
}

impl Config {
    pub fn path() -> Result<PathBuf, String> {
        let var = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let dir = var("XDG_CONFIG_HOME")
            .or_else(|| Some(var("HOME")?.join(".config")))
            .ok_or("cannot find your settings: neither XDG_CONFIG_HOME nor HOME is set")?;
        Ok(dir.join("ember/config.toml"))
    }

    /// The defaults when there is no file yet.
    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("cannot read {}: {e}", path.display())),
        }
    }

    fn parse(text: &str) -> Result<Self, String> {
        let config: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        if config.interval == 0 {
            return Err("interval must be at least 1 second".into());
        }
        Ok(config)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        crate::write_atomic(path, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_fills_gaps() {
        let config = Config { icon: Show::Both, gpu_alert: 70, ..Config::default() };
        assert_eq!(Config::parse(&toml::to_string(&config).unwrap()), Ok(config));
        let partial = Config::parse("icon = \"gpu\"").unwrap();
        assert_eq!(partial, Config { icon: Show::Gpu, ..Config::default() });
    }

    #[test]
    fn rejects_mistakes() {
        assert!(Config::parse("interval = 0").is_err());
        assert!(Config::parse("icno = \"gpu\"").is_err());
    }
}
