//! Decides when a temperature deserves a notification.

use std::collections::HashMap;

/// Readings in a row above the limit, so a brief spike stays quiet.
const SUSTAINED: u8 = 3;
/// How far it must cool before it can alert again.
const REARM_BELOW: f32 = 5.0;

#[derive(Default)]
pub struct Alerts(HashMap<String, State>);

#[derive(Clone, Copy)]
enum State {
    Above(u8),
    Sent,
}

impl Alerts {
    /// True once each time `name` stays above its limit.
    pub fn check(&mut self, name: &str, celsius: f32, limit: u8) -> bool {
        let limit = f32::from(limit);
        let state = self.0.get(name).copied().unwrap_or(State::Above(0));
        let (next, alert) = match state {
            State::Sent if celsius < limit - REARM_BELOW => (State::Above(0), false),
            State::Sent => (State::Sent, false),
            State::Above(_) if celsius < limit => (State::Above(0), false),
            State::Above(count) if count + 1 < SUSTAINED => (State::Above(count + 1), false),
            State::Above(_) => (State::Sent, true),
        };
        self.0.insert(name.to_string(), next);
        alert
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(readings: &[f32]) -> Vec<bool> {
        let mut alerts = Alerts::default();
        readings.iter().map(|&c| alerts.check("CPU", c, 90)).collect()
    }

    #[test]
    fn ignores_spikes_and_alerts_once() {
        assert_eq!(run(&[95.0, 95.0, 80.0, 95.0]), [false; 4]);
        assert_eq!(run(&[90.0, 91.0, 92.0, 93.0]), [false, false, true, false]);
    }

    #[test]
    fn rearms_only_after_cooling() {
        let hot = [95.0; 3];
        assert_eq!(run(&[&hot[..], &[87.0], &hot].concat()).iter().filter(|a| **a).count(), 1);
        assert_eq!(run(&[&hot[..], &[84.0], &hot].concat()).iter().filter(|a| **a).count(), 2);
    }
}
