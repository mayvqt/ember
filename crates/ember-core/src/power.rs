//! GPU power limit presets and the automatic mode's steps.

use serde::{Deserialize, Serialize};

pub const TARGETS: std::ops::RangeInclusive<u8> = 60..=90;
pub const DEFAULT_TARGET: u8 = 80;

/// How far below the target the GPU must cool before its limit rises again.
/// Without the gap the limit would flap around the target.
const COOLED_BY: f32 = 8.0;
/// Automatic mode's floor and step, as shares of the card's default limit.
const FLOOR: f32 = 0.60;
const STEP: f32 = 0.05;

/// What a card accepts, in watts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    #[default]
    Full,
    Quiet,
    Cool,
}

impl Preset {
    pub const ALL: [Self; 3] = [Self::Full, Self::Quiet, Self::Cool];

    pub fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Quiet => "quiet",
            Self::Cool => "cool",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Full => "Full",
            Self::Quiet => "Quiet",
            Self::Cool => "Cool",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }

    fn share(self) -> f32 {
        match self {
            Self::Full => 1.0,
            Self::Quiet => 0.85,
            Self::Cool => 0.70,
        }
    }

    /// The preset's limit on this card. Cards with a narrow range, such as
    /// recent Radeons, can give several presets the same watts.
    pub fn watts(self, card: Limits) -> f32 {
        (card.default * self.share()).round().clamp(card.min, card.max)
    }
}

/// The limit automatic mode wants next, between the floor and the preset.
pub fn auto_step(card: Limits, preset: Preset, target: u8, celsius: f32, current: f32) -> f32 {
    let target = f32::from(target);
    let ceiling = preset.watts(card);
    let floor = (card.default * FLOOR).round().clamp(card.min, ceiling);
    let step = (card.default * STEP).round();
    let wanted = if celsius > target {
        current - step
    } else if celsius < target - COOLED_BY {
        current + step
    } else {
        current
    };
    wanted.clamp(floor, ceiling)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: Limits = Limits { min: 100.0, max: 216.0, default: 200.0 };

    #[test]
    fn presets_stay_inside_the_card() {
        assert_eq!(Preset::ALL.map(|p| p.watts(CARD)), [200.0, 170.0, 140.0]);
        let narrow = Limits { min: 180.0, ..CARD };
        assert_eq!(Preset::Cool.watts(narrow), 180.0);
    }

    #[test]
    fn auto_holds_between_target_and_cooled() {
        let step = |celsius, current| auto_step(CARD, Preset::Full, 80, celsius, current);
        assert_eq!(step(81.0, 200.0), 190.0);
        assert_eq!(step(80.0, 190.0), 190.0);
        assert_eq!(step(72.0, 190.0), 190.0);
        assert_eq!(step(71.0, 190.0), 200.0);
    }

    #[test]
    fn auto_stays_between_floor_and_preset() {
        assert_eq!(auto_step(CARD, Preset::Full, 80, 95.0, 120.0), 120.0);
        assert_eq!(auto_step(CARD, Preset::Cool, 80, 40.0, 140.0), 140.0);
        // A card that cannot go lower than its preset must not panic.
        let fixed = Limits { min: 200.0, max: 200.0, default: 200.0 };
        assert_eq!(auto_step(fixed, Preset::Cool, 80, 95.0, 200.0), 200.0);
    }
}
