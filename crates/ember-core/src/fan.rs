//! How a GPU's fans are run: by the card, at one speed, or along a curve.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// Temperatures a curve can use, in °C.
pub const TEMPS: RangeInclusive<u8> = 30..=100;
/// Fixed speeds that can be chosen, in percent. A curve may also go to zero.
pub const SPEEDS: RangeInclusive<u8> = 20..=100;

/// Slowest steady speeds a card can be given, in percent. The lowest is no
/// floor at all, as nothing slower can be chosen.
pub const FLOORS: RangeInclusive<u8> = 20..=60;

/// How far a card must cool before its fans slow down again. Without the gap
/// they would start and stop around a step in the curve.
const COOLED_BY: f32 = 5.0;

/// The temperature to read a curve at, given the one used last time: it
/// follows a rise at once and a fall only after the gap.
pub fn settled(last: Option<f32>, celsius: f32) -> f32 {
    last.map_or(celsius, |last| last.clamp(celsius, celsius + COOLED_BY))
}

/// A temperature in °C and the speed in percent to run at there.
pub type Point = (u8, u8);
/// Newer Radeons take exactly five points, so every curve has five.
pub type Curve = [Point; 5];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The card runs its own fans.
    #[default]
    Auto,
    Fixed,
    Curve,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Fixed, Self::Curve];

    pub fn title(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Fixed => "Fixed",
            Self::Curve => "Curve",
        }
    }
}

/// What the user chose, for every card alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Fans {
    pub mode: Mode,
    /// The speed of Fixed, in percent.
    pub fixed: u8,
    pub curve: Curve,
}

impl Default for Fans {
    fn default() -> Self {
        // Stopped while cool, then straight to a speed that fans hold steadily:
        // many stall or hunt below half speed.
        let curve = [(49, 0), (50, 50), (65, 65), (80, 85), (90, 100)];
        Self { mode: Mode::Auto, fixed: 60, curve }
    }
}

/// How a card's fans can be set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    /// One speed at a time: Ember's service follows the curve for the card.
    Speed,
    /// A curve the card follows by itself, and nothing else.
    Curve,
}

/// What deciding a card's fans takes.
#[derive(Clone, Copy, Debug)]
pub struct Card {
    pub support: Support,
    /// None when the card does not say how hot it is.
    pub celsius: Option<f32>,
    /// How far the card is past very hot, in °C, on whichever of its sensors
    /// is worse. From zero up a fan Ember's service runs goes to full speed,
    /// whatever was chosen: a low fixed speed must not cook the card.
    pub over: Option<f32>,
    /// The slowest speed the fans hold steadily. Slower ones are raised to it,
    /// except zero, which still stops fans that can stop.
    pub floor: u8,
}

/// What a card is told to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Auto,
    Speed(u8),
    Curve(Curve),
}

impl Fans {
    pub fn check(self) -> Result<Self, String> {
        if !SPEEDS.contains(&self.fixed) {
            let (slowest, fastest) = (SPEEDS.start(), SPEEDS.end());
            return Err(format!(
                "a fixed fan speed must be between {slowest}% and {fastest}%, not {}%",
                self.fixed
            ));
        }
        let rising =
            self.curve.windows(2).all(|pair| pair[0].0 < pair[1].0 && pair[0].1 <= pair[1].1);
        let inside = self.curve.iter().all(|(temp, speed)| TEMPS.contains(temp) && *speed <= 100);
        if !rising || !inside {
            return Err(format!(
                "a fan curve must rise from {} to {} °C without its speed falling",
                TEMPS.start(),
                TEMPS.end()
            ));
        }
        Ok(self)
    }

    /// The curve with one point moved as near to `to` as its neighbours allow.
    pub fn with_point(self, index: usize, to: Point) -> Self {
        let before = index.checked_sub(1).map(|i| self.curve[i]);
        let after = self.curve.get(index + 1).copied();
        // Points left of this one need a degree each, as do those right of it.
        let coolest = before.map_or(*TEMPS.start(), |(temp, _)| temp + 1);
        let hottest = after.map_or(*TEMPS.end(), |(temp, _)| temp - 1);
        let slowest = before.map_or(0, |(_, speed)| speed);
        let fastest = after.map_or(100, |(_, speed)| speed);
        let mut curve = self.curve;
        curve[index] = (to.0.clamp(coolest, hottest), to.1.clamp(slowest, fastest));
        Self { curve, ..self }
    }

    /// The curve's speed at a temperature: flat outside its ends, straight
    /// lines between its points.
    pub fn speed_at(self, celsius: f32) -> u8 {
        let point = |(temp, speed): Point| (f32::from(temp), f32::from(speed));
        let (first, last) = (point(self.curve[0]), point(self.curve[4]));
        if celsius <= first.0 {
            return self.curve[0].1;
        }
        let rising = self.curve.windows(2).map(|pair| (point(pair[0]), point(pair[1])));
        let speed = rising
            .filter(|(from, to)| celsius > from.0 && celsius <= to.0)
            .map(|(from, to)| from.1 + (to.1 - from.1) * (celsius - from.0) / (to.0 - from.0))
            .next();
        speed.unwrap_or(last.1).round() as u8
    }

    pub fn order(self, card: Card) -> Order {
        let safe = |speed: u8| match card.over {
            Some(over) if over >= 0.0 => 100,
            _ if speed == 0 => 0,
            _ => speed.max(card.floor),
        };
        match (self.mode, card.support, card.celsius) {
            (Mode::Auto, _, _) => Order::Auto,
            (Mode::Fixed, Support::Speed, _) => Order::Speed(safe(self.fixed)),
            (Mode::Fixed, Support::Curve, _) => {
                Order::Curve(self.curve.map(|(temp, _)| (temp, self.fixed)))
            }
            (Mode::Curve, Support::Speed, Some(celsius)) => {
                Order::Speed(safe(self.speed_at(celsius)))
            }
            // A curve cannot be followed blind; the card knows its own heat.
            (Mode::Curve, Support::Speed, None) => Order::Auto,
            (Mode::Curve, Support::Curve, _) => Order::Curve(self.curve),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FANS: Fans = Fans {
        mode: Mode::Curve,
        fixed: 50,
        curve: [(40, 0), (50, 30), (60, 30), (80, 70), (90, 100)],
    };

    #[test]
    fn follows_the_curve_between_its_points() {
        let speeds = [20.0, 40.0, 45.0, 55.0, 70.0, 85.0, 95.0].map(|c| FANS.speed_at(c));
        assert_eq!(speeds, [0, 0, 15, 30, 50, 85, 100]);
    }

    #[test]
    fn fans_slow_only_after_the_card_has_cooled() {
        let readings = [48.0, 50.0, 49.0, 46.0, 44.0, 52.0];
        let mut last = None;
        let used = readings.map(|celsius| *last.insert(settled(last, celsius)));
        assert_eq!(used, [48.0, 50.0, 50.0, 50.0, 49.0, 52.0]);
    }

    fn order(fans: Fans, support: Support, celsius: Option<f32>) -> Order {
        fans.order(Card { support, celsius, over: celsius.map(|c| c - 90.0), floor: 20 })
    }

    #[test]
    fn orders_what_each_card_can_do() {
        let fixed = Fans { mode: Mode::Fixed, ..FANS };
        assert_eq!(order(FANS, Support::Speed, Some(70.0)), Order::Speed(50));
        assert_eq!(order(FANS, Support::Speed, None), Order::Auto);
        assert_eq!(order(FANS, Support::Curve, None), Order::Curve(FANS.curve));
        assert_eq!(order(fixed, Support::Speed, Some(70.0)), Order::Speed(50));
        let flat = [(40, 50), (50, 50), (60, 50), (80, 50), (90, 50)];
        assert_eq!(order(fixed, Support::Curve, Some(70.0)), Order::Curve(flat));
        assert_eq!(order(Fans::default(), Support::Speed, Some(70.0)), Order::Auto);
    }

    #[test]
    fn a_hot_card_gets_full_speed() {
        let fixed = Fans { mode: Mode::Fixed, ..FANS };
        assert_eq!(order(fixed, Support::Speed, Some(90.0)), Order::Speed(100));
        let lazy = Fans { curve: [(40, 0), (50, 10), (60, 10), (95, 20), (100, 30)], ..FANS };
        assert_eq!(order(lazy, Support::Speed, Some(92.0)), Order::Speed(100));
        // A hotspot past its own limit counts, however cool the card reads.
        let hotspot =
            Card { support: Support::Speed, celsius: Some(60.0), over: Some(2.0), floor: 20 };
        assert_eq!(fixed.order(hotspot), Order::Speed(100));
        assert_eq!(FANS.order(hotspot), Order::Speed(100));
    }

    #[test]
    fn speeds_below_the_floor_are_raised_to_it() {
        let card = |celsius| Card { support: Support::Speed, celsius, over: None, floor: 50 };
        let speeds = [40.0, 45.0, 55.0, 85.0].map(|celsius| FANS.order(card(Some(celsius))));
        assert_eq!(
            speeds.map(|order| order),
            [0, 50, 50, 85].map(Order::Speed),
            "zero still stops"
        );
        let fixed = Fans { mode: Mode::Fixed, fixed: 30, ..FANS };
        assert_eq!(fixed.order(card(None)), Order::Speed(50));
    }

    #[test]
    fn points_stay_between_their_neighbours() {
        assert_eq!(FANS.with_point(1, (20, 90)).curve[1], (41, 30));
        assert_eq!(FANS.with_point(1, (99, 10)).curve[1], (59, 10));
        assert_eq!(FANS.with_point(0, (0, 200)).curve[0], (30, 30));
        assert_eq!(FANS.with_point(4, (200, 0)).curve[4], (100, 70));
        assert!(FANS.with_point(2, (0, 0)).check().is_ok());
    }

    #[test]
    fn refuses_nonsense() {
        assert!(Fans::default().check().is_ok());
        assert!(FANS.check().is_ok());
        assert!(Fans { fixed: 5, ..FANS }.check().is_err());
        let falling = [(40, 50), (50, 40), (60, 40), (80, 70), (90, 100)];
        assert!(Fans { curve: falling, ..FANS }.check().is_err());
        let backwards = [(40, 0), (40, 30), (60, 30), (80, 70), (90, 100)];
        assert!(Fans { curve: backwards, ..FANS }.check().is_err());
        let cold = [(10, 0), (50, 30), (60, 30), (80, 70), (90, 100)];
        assert!(Fans { curve: cold, ..FANS }.check().is_err());
    }
}
