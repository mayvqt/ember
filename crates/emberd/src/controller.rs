//! Applies the chosen power range and max temp to every card that allows it.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ember_core::gpu::{Gpu, Gpus};
use ember_core::power::{Control, Limits};

pub struct Controller {
    /// Held only while a limit is in force. NVIDIA's library is most of this
    /// service's memory, yet a driver nobody holds open can forget the limit.
    gpus: Option<Gpus>,
    control: Control,
    state: PathBuf,
}

impl Controller {
    pub fn open(state: &Path) -> Result<Self, String> {
        Ok(Self { gpus: None, control: load(state)?, state: state.into() })
    }

    pub fn control(&self) -> Control {
        self.control
    }

    /// Reapplies what was chosen before a restart: cards forget their limit.
    pub fn resume(&mut self) -> Result<(), String> {
        if self.control.changes_limits() { self.apply_high() } else { Ok(()) }
    }

    pub fn restore_defaults(&mut self) -> Result<(), String> {
        if self.control.changes_limits() {
            self.for_each_card(|_, limits| Some(limits.default))
        } else {
            Ok(())
        }
    }

    pub fn set(&mut self, control: Control) -> Result<(), String> {
        let control = control.check()?;
        let before = std::mem::replace(&mut self.control, control);
        // While Max temp stays on, its next steps bring the limit into the new
        // range; starting over at full power would undo its work.
        let applied = if before.auto && control.auto { self.tick() } else { self.apply_high() };
        let result = applied.and_then(|()| save(&self.state, control));
        if result.is_err() {
            self.control = before;
        }
        if !self.control.changes_limits() {
            self.gpus = None;
        }
        result
    }

    fn apply_high(&mut self) -> Result<(), String> {
        let high = self.control.high;
        self.for_each_card(|_, limits| Some(limits.watts(high)))
    }

    /// One step of Max temp.
    pub fn tick(&mut self) -> Result<(), String> {
        let control = self.control;
        self.for_each_card(|gpu, limits| Some(control.next_limit(limits, gpu.celsius?, gpu.limit?)))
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

fn load(path: &Path) -> Result<Control, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text)
            .map_err(|e| e.to_string())
            .and_then(Control::check)
            .map_err(|e| format!("{} is damaged, delete it to start afresh: {e}", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Control::default()),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

fn save(path: &Path, control: Control) -> Result<(), String> {
    let text = toml::to_string(&control).map_err(|e| e.to_string())?;
    ember_core::write_atomic(path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_survives_a_restart_and_rejects_damage() {
        let path = std::env::temp_dir().join(format!("emberd-test-{}.toml", std::process::id()));
        assert_eq!(load(&path), Ok(Control::default()));
        let chosen = Control { low: 55, high: 70, auto: true, target: 72 };
        save(&path, chosen).unwrap();
        assert_eq!(load(&path), Ok(chosen));
        save(&path, Control { target: 200, ..chosen }).unwrap();
        assert!(load(&path).is_err());
        std::fs::remove_file(&path).unwrap();
    }
}
