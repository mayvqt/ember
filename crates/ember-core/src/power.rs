//! How far a GPU's power may go, and how Max temp moves it in between.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// Max temps that can be chosen, in °C.
pub const TARGETS: RangeInclusive<u8> = 50..=100;

/// How far below the max temp the GPU must cool before its limit rises again.
/// Without the gap the limit would flap around the target.
const COOLED_BY: f32 = 5.0;

/// What a card accepts, in watts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

impl Limits {
    /// The percentages of the default that this card can be set to.
    pub fn percents(self) -> RangeInclusive<u8> {
        let percent = |watts: f32| watts / self.default * 100.0;
        // Forgives rounding, so that 120.00001 W is still 60%.
        let low = (percent(self.min) - 0.01).ceil();
        let high = (percent(self.max) + 0.01).floor();
        low as u8..=high as u8
    }

    pub fn watts(self, percent: u8) -> f32 {
        (self.default * f32::from(percent) / 100.0).round().clamp(self.min, self.max)
    }
}

/// What the user chose. Power is in percent of a card's default limit, so one
/// choice suits every card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    /// The least power Max temp may go down to.
    pub low: u8,
    /// Max power.
    pub high: u8,
    /// Whether Max temp is on.
    pub auto: bool,
    /// Max temp in °C.
    pub target: u8,
}

impl Default for Control {
    fn default() -> Self {
        Self { low: 60, high: 100, auto: false, target: 80 }
    }
}

impl Control {
    /// Shortcuts for max power.
    pub const PRESETS: [(&'static str, u8); 3] = [("Full", 100), ("Quiet", 85), ("Cool", 70)];

    pub fn with_high(self, high: u8) -> Self {
        Self { high, low: self.low.min(high), ..self }
    }

    pub fn check(self) -> Result<Self, String> {
        let (coolest, hottest) = (TARGETS.start(), TARGETS.end());
        if !TARGETS.contains(&self.target) {
            return Err(format!(
                "max temp must be between {coolest} and {hottest} °C, not {}",
                self.target
            ));
        }
        if self.low == 0 || self.low > self.high {
            return Err(format!("{}% to {}% is not a power range", self.low, self.high));
        }
        Ok(self)
    }

    /// Whether anything differs from how the card came.
    pub fn changes_limits(self) -> bool {
        self.auto || self.high != 100
    }

    /// The limit Max temp wants next. It moves further the hotter the card is,
    /// so it neither lags behind a heat spike nor makes a game stutter.
    pub fn next_limit(self, card: Limits, celsius: f32, current: f32) -> f32 {
        let over = celsius - f32::from(self.target);
        let percent = if over > 0.0 {
            -over.clamp(1.0, 5.0)
        } else if over < -COOLED_BY {
            2.0
        } else {
            0.0
        };
        let wanted = current + (card.default * percent / 100.0).round();
        wanted.clamp(card.watts(self.low), card.watts(self.high))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: Limits = Limits { min: 100.0, max: 216.0, default: 200.0 };
    const AUTO: Control = Control { low: 60, high: 100, auto: true, target: 80 };

    #[test]
    fn percentages_reach_both_ends_of_the_card() {
        assert_eq!(CARD.percents(), 50..=108);
        assert_eq!([50, 100, 108].map(|p| CARD.watts(p)), [100.0, 200.0, 216.0]);
        assert_eq!([1, 200].map(|p| CARD.watts(p)), [100.0, 216.0], "never outside it");
    }

    #[test]
    fn steps_grow_with_the_heat() {
        let next = |celsius, current| AUTO.next_limit(CARD, celsius, current);
        assert_eq!(next(80.5, 200.0), 198.0);
        assert_eq!(next(83.0, 200.0), 194.0);
        assert_eq!(next(99.0, 200.0), 190.0);
        assert_eq!(next(80.0, 190.0), 190.0);
        assert_eq!(next(75.0, 190.0), 190.0);
        assert_eq!(next(74.0, 190.0), 194.0);
    }

    #[test]
    fn stays_inside_the_chosen_range() {
        assert_eq!(AUTO.next_limit(CARD, 99.0, 121.0), 120.0);
        assert_eq!(AUTO.next_limit(CARD, 40.0, 199.0), 200.0);
        assert_eq!(Control { high: 85, ..AUTO }.next_limit(CARD, 40.0, 200.0), 170.0);
        // A card that cannot go as low as the range must not panic.
        let narrow = Limits { min: 180.0, ..CARD };
        assert_eq!(Control { high: 70, ..AUTO }.next_limit(narrow, 99.0, 180.0), 180.0);
    }

    #[test]
    fn refuses_nonsense() {
        assert!(AUTO.check().is_ok());
        assert!(Control { target: 20, ..AUTO }.check().is_err());
        assert!(Control { low: 90, high: 80, ..AUTO }.check().is_err());
        assert!(Control { low: 0, ..AUTO }.check().is_err());
        assert_eq!(AUTO.with_high(50).check().map(|c| c.low), Ok(50));
    }
}
