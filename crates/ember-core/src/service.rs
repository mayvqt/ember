//! The D-Bus contract with emberd, the root service that sets power limits.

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
}

/// A connection to emberd. D-Bus starts the service on first use.
pub struct Service(ServiceProxy<'static>);

impl Service {
    pub fn connect() -> Result<Self, String> {
        let bus = zbus::blocking::Connection::system().map_err(explain)?;
        ServiceProxy::new(&bus).map(Self).map_err(explain)
    }

    /// Cheap to call often: zbus keeps the properties cached and current.
    pub fn control(&self) -> Result<Control, String> {
        Ok(Control {
            low: self.0.low().map_err(explain)?,
            high: self.0.high().map_err(explain)?,
            auto: self.0.auto().map_err(explain)?,
            target: self.0.target().map_err(explain)?,
        })
    }

    pub fn set(&self, to: Control) -> Result<(), String> {
        self.0.set(to.low, to.high, to.auto, to.target).map_err(explain)
    }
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
