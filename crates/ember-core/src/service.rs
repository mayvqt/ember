//! The D-Bus contract with emberd, the root service that sets power limits
//! and fans.

use std::collections::HashMap;

use crate::fan::{Fans, Mode, Point};
use crate::power::Control;

pub const NAME: &str = "io.github.mayvqt.Ember";
pub const PATH: &str = "/io/github/mayvqt/Ember";

#[zbus::proxy(
    interface = "io.github.mayvqt.Ember1",
    default_service = "io.github.mayvqt.Ember",
    default_path = "/io/github/mayvqt/Ember",
    gen_async = false,
    blocking_name = "ServiceProxy"
)]
trait Service {
    fn set(&self, low: u8, high: u8, auto: bool, target: u8) -> zbus::Result<()>;

    #[zbus(property)]
    fn low(&self) -> zbus::Result<u8>;
    #[zbus(property)]
    fn high(&self) -> zbus::Result<u8>;
    #[zbus(property)]
    fn auto(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn target(&self) -> zbus::Result<u8>;

    fn set_fans(&self, mode: u8, fixed: u8, curve: &[Point]) -> zbus::Result<()>;

    /// A place in `Mode::ALL`.
    #[zbus(property)]
    fn fan_mode(&self) -> zbus::Result<u8>;
    #[zbus(property)]
    fn fan_fixed(&self) -> zbus::Result<u8>;
    #[zbus(property)]
    fn fan_curve(&self) -> zbus::Result<Vec<Point>>;

    fn set_fan_floor(&self, card: &str, floor: u8) -> zbus::Result<()>;
    fn calibrate_fans(&self, card: &str) -> zbus::Result<()>;

    /// The fields of `FanStatus`. It changes by itself, so it is asked for
    /// each time instead of being cached.
    #[zbus(property(emits_changed_signal = "false"))]
    fn fan_status(&self) -> zbus::Result<(HashMap<String, u8>, String, String)>;
}

/// Everything emberd was asked to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub control: Control,
    pub fans: Fans,
}

/// What emberd knows about the fans beyond what was chosen. Cards are named
/// by PCI address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FanStatus {
    /// The slowest steady speed of each card that has one.
    pub floors: HashMap<String, u8>,
    /// The card whose slowest steady speed is being found; empty when none.
    pub calibrating: String,
    /// Why the last search failed; empty when it did not.
    pub problem: String,
}

/// A connection to emberd. D-Bus starts the service on first use.
pub struct Service(ServiceProxy<'static>);

impl Service {
    pub fn connect() -> Result<Self, String> {
        let bus = zbus::blocking::Connection::system().map_err(explain)?;
        ServiceProxy::new(&bus).map(Self).map_err(explain)
    }

    /// Cheap to call often: zbus keeps the properties cached and current.
    pub fn state(&self) -> Result<State, String> {
        let control = Control {
            low: self.0.low().map_err(explain)?,
            high: self.0.high().map_err(explain)?,
            auto: self.0.auto().map_err(explain)?,
            target: self.0.target().map_err(explain)?,
        };
        let fans = fans(
            self.0.fan_mode().map_err(explain)?,
            self.0.fan_fixed().map_err(explain)?,
            &self.0.fan_curve().map_err(explain)?,
        )?;
        Ok(State { control, fans })
    }

    pub fn set(&self, to: Control) -> Result<(), String> {
        self.0.set(to.low, to.high, to.auto, to.target).map_err(explain)
    }

    pub fn set_fans(&self, to: Fans) -> Result<(), String> {
        self.0.set_fans(to.mode as u8, to.fixed, &to.curve).map_err(explain)
    }

    pub fn fan_status(&self) -> Result<FanStatus, String> {
        let (floors, calibrating, problem) = self.0.fan_status().map_err(explain)?;
        Ok(FanStatus { floors, calibrating, problem })
    }

    pub fn set_fan_floor(&self, card: &str, floor: u8) -> Result<(), String> {
        self.0.set_fan_floor(card, floor).map_err(explain)
    }

    /// Starts the search for a card's slowest steady speed, which takes about
    /// a minute; `fan_status` tells how it went.
    pub fn calibrate_fans(&self, card: &str) -> Result<(), String> {
        self.0.calibrate_fans(card).map_err(explain)
    }
}

/// Fan settings as they cross the bus, which carries no enums or fixed sizes.
pub fn fans(mode: u8, fixed: u8, curve: &[Point]) -> Result<Fans, String> {
    let mode = Mode::ALL.get(usize::from(mode)).ok_or("there is no such fan mode")?;
    let curve = curve.try_into().map_err(|_| "a fan curve has five points")?;
    Ok(Fans { mode: *mode, fixed, curve })
}

/// Joins the session bus as the only holder of `name`; None when another
/// program already holds it. The name is held until the connection is dropped.
pub fn claim(name: &'static str) -> Result<Option<zbus::blocking::Connection>, String> {
    let fail = |e| format!("cannot reach the desktop's session bus: {e}");
    let bus = zbus::blocking::Connection::session().map_err(fail)?;
    match bus.request_name(name) {
        Ok(()) => Ok(Some(bus)),
        Err(zbus::Error::NameTaken) => Ok(None),
        Err(e) => Err(fail(e)),
    }
}

fn explain(error: zbus::Error) -> String {
    match &error {
        zbus::Error::MethodError(name, _, _)
            if name.as_str() == "org.freedesktop.DBus.Error.ServiceUnknown" =>
        {
            "GPU power control needs Ember's system service, which is not installed".into()
        }
        zbus::Error::MethodError(_, Some(message), _) => message.clone(),
        _ => format!("cannot reach Ember's system service: {error}"),
    }
}
