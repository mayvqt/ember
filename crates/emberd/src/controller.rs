//! Applies the chosen preset and automatic mode to every card that allows it.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ember_core::gpu::{Gpu, Gpus};
use ember_core::power::{DEFAULT_TARGET, Limits, Preset, TARGETS, auto_step};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub preset: Preset,
    pub auto: bool,
    pub target: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self { preset: Preset::Full, auto: false, target: DEFAULT_TARGET }
    }
}

impl Settings {
    fn changes_limits(self) -> bool {
        self.preset != Preset::Full || self.auto
    }
}

pub struct Controller {
    /// Held only while a limit is in force. NVIDIA's library is most of this
    /// service's memory, yet a driver nobody holds open can forget the limit.
    gpus: Option<Gpus>,
    settings: Settings,
    state: PathBuf,
}

impl Controller {
    pub fn open(state: &Path) -> Result<Self, String> {
        Ok(Self { gpus: None, settings: load(state)?, state: state.into() })
    }

    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// Reapplies what was chosen before a restart: cards forget their limit.
    pub fn resume(&mut self) -> Result<(), String> {
        if self.settings.changes_limits() { self.apply_preset() } else { Ok(()) }
    }

    pub fn restore_defaults(&mut self) -> Result<(), String> {
        if self.settings.changes_limits() {
            self.for_each_card(|_, limits| Some(limits.default))
        } else {
            Ok(())
        }
    }

    pub fn set_preset(&mut self, preset: Preset) -> Result<(), String> {
        self.change(Settings { preset, ..self.settings })
    }

    pub fn set_auto(&mut self, auto: bool, target: u8) -> Result<(), String> {
        if !TARGETS.contains(&target) {
            let (low, high) = (TARGETS.start(), TARGETS.end());
            return Err(format!("the target must be between {low} and {high} °C, not {target}"));
        }
        self.change(Settings { auto, target, ..self.settings })
    }

    fn change(&mut self, settings: Settings) -> Result<(), String> {
        let before = std::mem::replace(&mut self.settings, settings);
        // A new target alone must not jump the limit back up to the preset.
        let keeps_stepping = before.auto && settings.auto && before.preset == settings.preset;
        let applied = if keeps_stepping { Ok(()) } else { self.apply_preset() };
        let result = applied.and_then(|()| save(&self.state, settings));
        if result.is_err() {
            self.settings = before;
        }
        if !self.settings.changes_limits() {
            self.gpus = None;
        }
        result
    }

    fn apply_preset(&mut self) -> Result<(), String> {
        let preset = self.settings.preset;
        self.for_each_card(|_, limits| Some(preset.watts(limits)))
    }

    /// One step of automatic mode.
    pub fn auto_tick(&mut self) -> Result<(), String> {
        let Settings { preset, target, .. } = self.settings;
        self.for_each_card(|gpu, limits| match (gpu.celsius, gpu.limit) {
            (Some(celsius), Some(limit)) => Some(auto_step(limits, preset, target, celsius, limit)),
            _ => None,
        })
    }

    fn for_each_card(&mut self, limit: impl Fn(&Gpu, Limits) -> Option<f32>) -> Result<(), String> {
        let cards = match self.gpus.take() {
            Some(cards) => cards,
            None => Gpus::find()?,
        };
        let cards = self.gpus.insert(cards);
        let gpus = cards.read();
        if gpus.iter().all(|gpu| gpu.limits.is_none()) {
            return Err("no graphics card here allows its power limit to be changed".into());
        }
        for (index, gpu) in gpus.iter().enumerate() {
            let Some(wanted) = gpu.limits.and_then(|limits| limit(gpu, limits)) else { continue };
            if gpu.limit.is_none_or(|now| (now - wanted).abs() >= 0.5) {
                cards.set_limit(index, wanted)?;
            }
        }
        Ok(())
    }
}

fn load(path: &Path) -> Result<Settings, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text)
            .ok()
            .filter(|s: &Settings| TARGETS.contains(&s.target))
            .ok_or_else(|| format!("{} is damaged; delete it to start afresh", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

fn save(path: &Path, settings: Settings) -> Result<(), String> {
    let text = toml::to_string(&settings).map_err(|e| e.to_string())?;
    ember_core::write_atomic(path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_survives_a_restart_and_rejects_damage() {
        let path = std::env::temp_dir().join(format!("emberd-test-{}.toml", std::process::id()));
        assert_eq!(load(&path), Ok(Settings::default()));
        let chosen = Settings { preset: Preset::Cool, auto: true, target: 72 };
        save(&path, chosen).unwrap();
        assert_eq!(load(&path), Ok(chosen));
        save(&path, Settings { target: 200, ..chosen }).unwrap();
        assert!(load(&path).is_err());
        std::fs::remove_file(&path).unwrap();
    }
}
