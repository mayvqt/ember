//! Applies the chosen power range, max temp and fan settings to every card
//! that allows it.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ember_core::fan::{Card, Fans, Mode, Order, settled};
use ember_core::gpu::{Gpu, Gpus, can_cool, can_limit};
use ember_core::power::{Control, Limits};
use ember_core::service::State;
use serde::Serialize;
use serde::de::DeserializeOwned;

pub struct Controller {
    /// Held only while something is in force. NVIDIA's library is most of this
    /// service's memory, yet a driver nobody holds open can forget its limit.
    gpus: Option<Gpus>,
    state: State,
    /// What each card's fans were last told, so a curve is not sent again.
    sent: Vec<Option<Order>>,
    /// The temperature each card's fan speed was last read from the curve at.
    felt: Vec<Option<f32>>,
    power_file: PathBuf,
    fans_file: PathBuf,
}

impl Controller {
    pub fn open(dir: &Path) -> Result<Self, String> {
        let (power_file, fans_file) = (dir.join("state.toml"), dir.join("fans.toml"));
        let state = State {
            control: load(&power_file, Control::check)?,
            fans: load(&fans_file, Fans::check)?,
        };
        Ok(Self { gpus: None, state, sent: Vec::new(), felt: Vec::new(), power_file, fans_file })
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// Whether `tick` has work to do every few seconds.
    pub fn is_busy(&self) -> bool {
        self.state.control.auto || self.state.fans.mode != Mode::Auto
    }

    /// Reapplies what was chosen before a restart: cards forget it.
    pub fn resume(&mut self) -> Result<(), String> {
        if self.state.control.changes_limits() {
            self.apply_high()?;
        }
        self.tick_fans()
    }

    pub fn restore_defaults(&mut self) -> Result<(), String> {
        let power = match self.state.control.changes_limits() {
            true => self.limit_each_card(|_, limits| Some(limits.default)),
            false => Ok(()),
        };
        let fans = match self.state.fans.mode {
            Mode::Auto => Ok(()),
            _ => self.apply_fans(Fans::default()),
        };
        power.and(fans)
    }

    pub fn set(&mut self, control: Control) -> Result<(), String> {
        let control = control.check()?;
        let before = std::mem::replace(&mut self.state.control, control);
        // While Max temp stays on, its next steps bring the limit into the new
        // range; starting over at full power would undo its work.
        let applied =
            if before.auto && control.auto { self.tick_power() } else { self.apply_high() };
        let result = applied.and_then(|()| save(&self.power_file, &control));
        if result.is_err() {
            self.state.control = before;
        }
        self.release_if_idle();
        result
    }

    pub fn set_fans(&mut self, fans: Fans) -> Result<(), String> {
        let fans = fans.check()?;
        let result = self.apply_fans(fans).and_then(|()| save(&self.fans_file, &fans));
        if result.is_ok() {
            self.state.fans = fans;
        }
        self.release_if_idle();
        result
    }

    /// One step of Max temp and of the fans.
    pub fn tick(&mut self) -> Result<(), String> {
        let power = if self.state.control.auto { self.tick_power() } else { Ok(()) };
        power.and(self.tick_fans())
    }

    fn tick_power(&mut self) -> Result<(), String> {
        let control = self.state.control;
        self.limit_each_card(|gpu, limits| {
            Some(control.next_limit(limits, gpu.celsius?, gpu.limit?))
        })
    }

    fn tick_fans(&mut self) -> Result<(), String> {
        match self.state.fans.mode {
            Mode::Auto => Ok(()),
            _ => self.apply_fans(self.state.fans),
        }
    }

    fn apply_high(&mut self) -> Result<(), String> {
        let high = self.state.control.high;
        self.limit_each_card(|_, limits| Some(limits.watts(high)))
    }

    fn limit_each_card(
        &mut self,
        limit: impl Fn(&Gpu, Limits) -> Option<f32>,
    ) -> Result<(), String> {
        let cards = open(&mut self.gpus)?;
        let gpus = cards.read();
        if !can_limit(&gpus) {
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

    fn apply_fans(&mut self, fans: Fans) -> Result<(), String> {
        let cards = open(&mut self.gpus)?;
        let gpus = cards.read();
        if !can_cool(&gpus) {
            return Err("no graphics card here lets its fans be set".into());
        }
        self.sent.resize(gpus.len(), None);
        self.felt.resize(gpus.len(), None);
        for (index, gpu) in gpus.iter().enumerate() {
            let Some(support) = gpu.fans.filter(|_| !gpu.asleep) else { continue };
            self.felt[index] = gpu.celsius.map(|celsius| settled(self.felt[index], celsius));
            let card = Card { support, celsius: self.felt[index], full_at: gpu.very_hot() };
            let order = fans.order(card);
            // A speed is sent every time: a card that slept has forgotten it.
            if matches!(order, Order::Speed(_)) || self.sent[index] != Some(order) {
                cards.set_fans(index, order)?;
                self.sent[index] = Some(order);
            }
        }
        Ok(())
    }

    fn release_if_idle(&mut self) {
        if !self.state.control.changes_limits() && self.state.fans.mode == Mode::Auto {
            self.gpus = None;
            self.sent.clear();
            self.felt.clear();
        }
    }
}

fn open(gpus: &mut Option<Gpus>) -> Result<&Gpus, String> {
    let cards = match gpus.take() {
        Some(cards) => cards,
        None => Gpus::find()?,
    };
    Ok(gpus.insert(cards))
}

fn load<T: DeserializeOwned + Default>(
    path: &Path,
    check: fn(T) -> Result<T, String>,
) -> Result<T, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text)
            .map_err(|e| e.to_string())
            .and_then(check)
            .map_err(|e| format!("{} is damaged, delete it to start afresh: {e}", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

fn save(path: &Path, chosen: &impl Serialize) -> Result<(), String> {
    let text = toml::to_string(chosen).map_err(|e| e.to_string())?;
    ember_core::write_atomic(path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_survives_a_restart_and_rejects_damage() {
        let dir = std::env::temp_dir().join(format!("emberd-test-{}", std::process::id()));
        assert_eq!(Controller::open(&dir).unwrap().state(), State::default());
        let control = Control { low: 55, high: 70, auto: true, target: 72 };
        let fans = Fans { mode: Mode::Curve, fixed: 45, ..Fans::default() }.with_point(0, (35, 0));
        save(&dir.join("state.toml"), &control).unwrap();
        save(&dir.join("fans.toml"), &fans).unwrap();
        assert_eq!(Controller::open(&dir).unwrap().state(), State { control, fans });
        save(&dir.join("fans.toml"), &Fans { fixed: 200, ..fans }).unwrap();
        assert!(Controller::open(&dir).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
