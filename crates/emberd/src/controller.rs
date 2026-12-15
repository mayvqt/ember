//! Applies the chosen power range, max temp and fan settings to every card
//! that allows it.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ember_core::fan::{Card, FLOORS, Fans, Mode, Order, Support, settled};
use ember_core::gpu::{Gpu, Gpus, can_cool, can_limit};
use ember_core::power::{Control, Limits};
use ember_core::service::{FanStatus, State};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::calibration::{Calibration, Step};

/// Fans are not slowed to find their floor on a card hotter than this.
const TOO_HOT: f32 = 70.0;

pub struct Controller {
    /// Held only while something is in force. NVIDIA's library is most of this
    /// service's memory, yet a driver nobody holds open can forget its limit.
    gpus: Option<Gpus>,
    state: State,
    /// What each card's fans were last told, so a curve is not sent again.
    sent: Vec<Option<Order>>,
    /// The readings each card's fans were last set by.
    felt: Vec<Felt>,
    /// Each card's slowest steady speed, the search for one, and how the last
    /// search failed.
    status: FanStatus,
    calibration: Option<Calibration>,
    power_file: PathBuf,
    fans_file: PathBuf,
    floors_file: PathBuf,
    /// Exists while a search holds a card's fans, so that a reset after a
    /// crash knows to hand them back even when the fans are set to Auto.
    searching_file: PathBuf,
}

/// What a card's fans go by. Both lag behind a fall, so fans do not hunt.
#[derive(Clone, Copy, Default)]
struct Felt {
    celsius: Option<f32>,
    /// How far past very hot the card is.
    over: Option<f32>,
}

impl Controller {
    pub fn open(dir: &Path) -> Result<Self, String> {
        let file = |name: &str| dir.join(name);
        let state = State {
            control: load(&file("state.toml"), Control::check)?,
            fans: load(&file("fans.toml"), Fans::check)?,
        };
        let floors = load(&file("floors.toml"), |floors: HashMap<String, u8>| {
            floors.values().try_for_each(|floor| check_floor(*floor)).map(|()| floors)
        })?;
        Ok(Self {
            gpus: None,
            state,
            sent: Vec::new(),
            felt: Vec::new(),
            status: FanStatus { floors, ..FanStatus::default() },
            calibration: None,
            power_file: file("state.toml"),
            fans_file: file("fans.toml"),
            floors_file: file("floors.toml"),
            searching_file: file("searching"),
        })
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn fan_status(&self) -> &FanStatus {
        &self.status
    }

    /// Whether `tick` has work to do every few seconds.
    pub fn is_busy(&self) -> bool {
        self.state.control.auto || self.state.fans.mode != Mode::Auto || self.calibration.is_some()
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
        let searching = self.searching_file.exists();
        let fans = match self.state.fans.mode {
            Mode::Auto if !searching => Ok(()),
            _ => self.apply_fans(Fans::default()).and_then(|()| self.end_search()),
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

    pub fn set_fan_floor(&mut self, card: &str, floor: u8) -> Result<(), String> {
        // Only for cards that are here, so the file cannot be filled with junk.
        let known = self.speed_card(card).map(|_| ());
        self.release_if_idle();
        known.and_then(|()| self.store_floor(card, floor))
    }

    fn store_floor(&mut self, card: &str, floor: u8) -> Result<(), String> {
        check_floor(floor)?;
        let mut floors = self.status.floors.clone();
        floors.insert(card.into(), floor);
        save(&self.floors_file, &floors)?;
        self.status.floors = floors;
        Ok(())
    }

    /// Starts the search for a card's slowest steady speed; `tick` carries it
    /// on and `fan_status` tells how it went.
    pub fn calibrate_fans(&mut self, card: &str) -> Result<(), String> {
        if self.calibration.is_some() {
            return Err("a search for the slowest steady speed is already running".into());
        }
        let (index, gpu) = self.speed_card(card)?;
        if gpu.celsius.is_none_or(|celsius| celsius >= TOO_HOT) {
            self.release_if_idle();
            return Err(format!("let the card cool below {TOO_HOT:.0} °C first"));
        }
        let calibration = Calibration::new(card.into());
        ember_core::write_atomic(&self.searching_file, "")?;
        let started = open(&mut self.gpus)
            .and_then(|cards| cards.set_fans(index, Order::Speed(calibration.speed())));
        if let Err(e) = started {
            self.end_search()?;
            self.release_if_idle();
            return Err(e);
        }
        self.status.calibrating = card.into();
        self.status.problem.clear();
        self.calibration = Some(calibration);
        Ok(())
    }

    /// The card with this PCI address, if its fans take a speed.
    fn speed_card(&mut self, card: &str) -> Result<(usize, Gpu), String> {
        let gpus = open(&mut self.gpus)?.read();
        let found = gpus.into_iter().enumerate();
        let mut found =
            found.filter(|(_, gpu)| gpu.pci == card && gpu.fans == Some(Support::Speed));
        found.next().ok_or_else(|| "this card's fans cannot be set to a speed".into())
    }

    /// One step of Max temp, of a search and of the fans.
    pub fn tick(&mut self) -> Result<(), String> {
        let power = if self.state.control.auto { self.tick_power() } else { Ok(()) };
        if let Err(problem) = self.tick_calibration() {
            self.status.problem = problem;
        }
        power.and(self.tick_fans())
    }

    fn tick_calibration(&mut self) -> Result<(), String> {
        let Some(mut calibration) = self.calibration.take() else { return Ok(()) };
        let step = self.search_on(&mut calibration);
        if let Ok(Step::Hold(_)) = step {
            self.calibration = Some(calibration);
            return Ok(());
        }
        self.status.calibrating.clear();
        let handed_back = self.hand_back(&calibration.card).and_then(|()| self.end_search());
        self.release_if_idle();
        match step? {
            Step::Done(Some(floor)) => {
                handed_back.and_then(|()| self.store_floor(&calibration.card, floor))
            }
            _ => Err("the fans did not hold a steady speed at any speed tried".into()),
        }
    }

    fn search_on(&mut self, calibration: &mut Calibration) -> Result<Step, String> {
        let cards = open(&mut self.gpus)?;
        let gpus = cards.read();
        let index = gpus.iter().position(|gpu| gpu.pci == calibration.card);
        let index = index.ok_or("the card is no longer there")?;
        if gpus[index].celsius.is_none_or(|celsius| celsius >= TOO_HOT) {
            return Err(format!("the card passed {TOO_HOT:.0} °C; try again when it is cooler"));
        }
        let step = calibration.step(&cards.fan_rpms(index));
        if let Step::Hold(speed) = step {
            cards.set_fans(index, Order::Speed(speed))?;
        }
        Ok(step)
    }

    /// Gives a card's fans back to it; `tick_fans` then sets what was chosen.
    fn hand_back(&mut self, card: &str) -> Result<(), String> {
        let cards = open(&mut self.gpus)?;
        let gpus = cards.read();
        let Some(index) = gpus.iter().position(|gpu| gpu.pci == card) else { return Ok(()) };
        cards.set_fans(index, Order::Auto)?;
        self.sent.resize(gpus.len(), None);
        self.sent[index] = None;
        Ok(())
    }

    fn end_search(&self) -> Result<(), String> {
        match std::fs::remove_file(&self.searching_file) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                Err(format!("cannot remove {}: {e}", self.searching_file.display()))
            }
            _ => Ok(()),
        }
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
        self.felt.resize(gpus.len(), Felt::default());
        for (index, gpu) in gpus.iter().enumerate() {
            let Some(support) = gpu.fans.filter(|_| !gpu.asleep) else { continue };
            // A search has this card's fans until it is done.
            if self.calibration.as_ref().is_some_and(|search| search.card == gpu.pci) {
                continue;
            }
            let last = self.felt[index];
            let felt = Felt {
                celsius: gpu.celsius.map(|celsius| settled(last.celsius, celsius)),
                over: gpu.over_very_hot().map(|over| settled(last.over, over)),
            };
            self.felt[index] = felt;
            let floor = self.status.floors.get(&gpu.pci).copied().unwrap_or(*FLOORS.start());
            let card = Card { support, celsius: felt.celsius, over: felt.over, floor };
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
        let idle = self.state.fans.mode == Mode::Auto && self.calibration.is_none();
        if !self.state.control.changes_limits() && idle {
            self.gpus = None;
            self.sent.clear();
            self.felt.clear();
        }
    }
}

fn check_floor(floor: u8) -> Result<(), String> {
    match FLOORS.contains(&floor) {
        true => Ok(()),
        false => Err(format!(
            "a slowest steady speed must be between {}% and {}%, not {floor}%",
            FLOORS.start(),
            FLOORS.end()
        )),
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
    check: impl Fn(T) -> Result<T, String>,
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
        let mut controller = Controller::open(&dir).unwrap();
        controller.store_floor("0000:01:00.0", 50).unwrap();
        assert!(controller.store_floor("0000:01:00.0", 90).is_err());
        let reopened = Controller::open(&dir).unwrap();
        assert_eq!(reopened.fan_status().floors.get("0000:01:00.0"), Some(&50));
        save(&dir.join("fans.toml"), &Fans { fixed: 200, ..fans }).unwrap();
        assert!(Controller::open(&dir).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
