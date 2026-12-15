//! Finds the slowest speed a card's fans hold steadily, by stepping them down
//! and watching whether every fan keeps turning.

use ember_core::fan::FLOORS;

/// Fans turn this fast on any card worth cooling, so the search starts here.
const START: u8 = 60;
const STEP: u8 = 5;
/// Ticks at each speed before the fans are judged: they take seconds to settle.
const SETTLE: u8 = 3;

pub struct Calibration {
    /// The card's PCI address.
    pub card: String,
    speed: u8,
    waited: u8,
    before: Vec<u32>,
    found: Option<u8>,
}

#[derive(Debug, PartialEq)]
pub enum Step {
    /// Hold the fans at this speed until the next tick.
    Hold(u8),
    /// The slowest steady speed, or None when even the first was not steady.
    Done(Option<u8>),
}

impl Calibration {
    pub fn new(card: String) -> Self {
        Self { card, speed: START, waited: 0, before: Vec::new(), found: None }
    }

    pub fn speed(&self) -> u8 {
        self.speed
    }

    /// Takes every fan's speed in RPM, once a tick.
    pub fn step(&mut self, rpms: &[u32]) -> Step {
        self.waited += 1;
        if self.waited < SETTLE {
            self.before = rpms.to_vec();
            return Step::Hold(self.speed);
        }
        // A fan that cannot hold a speed stalls, or surges to restart itself.
        let steady = !rpms.is_empty()
            && rpms.len() == self.before.len()
            && rpms
                .iter()
                .zip(&self.before)
                .all(|(now, before)| *now > 0 && now.abs_diff(*before) * 10 <= *now);
        if !steady {
            return Step::Done(self.found);
        }
        self.found = Some(self.speed);
        if self.speed < FLOORS.start() + STEP {
            return Step::Done(self.found);
        }
        self.speed -= STEP;
        self.waited = 0;
        Step::Hold(self.speed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs with fans that turn at `rpm(speed)`, as read on each tick.
    fn run(rpm: impl Fn(u8, u8) -> [u32; 2]) -> Option<u8> {
        let mut calibration = Calibration::new("card".into());
        for tick in 0..=u8::MAX {
            if let Step::Done(found) = calibration.step(&rpm(calibration.speed(), tick)) {
                return found;
            }
        }
        panic!("it never finished");
    }

    #[test]
    fn stops_where_a_fan_stalls_or_surges() {
        let spins = |speed: u8| u32::from(speed) * 25;
        // Like an RTX 4070: steady from 50%, one fan stalled at 45%.
        assert_eq!(
            run(|speed, _| [spins(speed), if speed < 50 { 0 } else { spins(speed) }]),
            Some(50)
        );
        let surging = |speed: u8, tick: u8| {
            if speed < 40 { spins(speed) + u32::from(tick % 2) * 600 } else { spins(speed) }
        };
        assert_eq!(run(|speed, tick| [surging(speed, tick), spins(speed)]), Some(40));
    }

    #[test]
    fn goes_no_lower_than_can_be_chosen() {
        assert_eq!(run(|speed, _| [u32::from(speed) * 25; 2]), Some(*FLOORS.start()));
    }

    #[test]
    fn says_when_nothing_is_steady() {
        assert_eq!(run(|_, _| [0, 0]), None);
        let mut calibration = Calibration::new("card".into());
        assert_eq!(calibration.step(&[]), Step::Hold(60));
    }
}
