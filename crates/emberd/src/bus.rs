//! emberd on the system bus. Polkit decides who may change anything.

use std::collections::HashMap;
use std::sync::{MutexGuard, PoisonError};

use ember_core::fan::Point;
use ember_core::power::Control;
use ember_core::service::{NAME, PATH, fans};
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::Value;
use zbus::{Connection, fdo};

use crate::Shared;
use crate::controller::Controller;

const SET_POWER: &str = "io.github.mayvqt.ember.set-power-limit";
const SET_FANS: &str = "io.github.mayvqt.ember.set-fans";
const ALLOW_PASSWORD_PROMPT: u32 = 1;

#[zbus::proxy(
    interface = "org.freedesktop.PolicyKit1.Authority",
    default_service = "org.freedesktop.PolicyKit1",
    default_path = "/org/freedesktop/PolicyKit1/Authority",
    gen_blocking = false
)]
trait Authority {
    #[allow(clippy::type_complexity)]
    fn check_authorization(
        &self,
        subject: &(&str, HashMap<&str, Value<'_>>),
        action_id: &str,
        details: &HashMap<&str, &str>,
        flags: u32,
        cancellation_id: &str,
    ) -> zbus::Result<(bool, bool, HashMap<String, String>)>;
}

struct Service(Shared);

pub fn serve(shared: Shared) -> Result<zbus::blocking::Connection, String> {
    zbus::blocking::connection::Builder::system()
        .and_then(|bus| bus.serve_at(PATH, Service(shared)))
        .and_then(|bus| bus.name(NAME))
        .and_then(|bus| bus.build())
        .map_err(|e| format!("cannot join the system bus: {e}"))
}

#[zbus::interface(name = "io.github.mayvqt.Ember1")]
impl Service {
    #[allow(clippy::too_many_arguments)]
    async fn set(
        &self,
        low: u8,
        high: u8,
        auto: bool,
        target: u8,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        authorize(bus, &header, SET_POWER).await?;
        self.controller().set(Control { low, high, auto, target }).map_err(fdo::Error::Failed)?;
        self.0.1.notify_one();
        self.low_changed(&emitter).await?;
        self.high_changed(&emitter).await?;
        self.auto_changed(&emitter).await?;
        Ok(self.target_changed(&emitter).await?)
    }

    #[zbus(property)]
    fn low(&self) -> u8 {
        self.controller().state().control.low
    }

    #[zbus(property)]
    fn high(&self) -> u8 {
        self.controller().state().control.high
    }

    #[zbus(property)]
    fn auto(&self) -> bool {
        self.controller().state().control.auto
    }

    #[zbus(property)]
    fn target(&self) -> u8 {
        self.controller().state().control.target
    }

    async fn set_fans(
        &self,
        mode: u8,
        fixed: u8,
        curve: Vec<Point>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        authorize(bus, &header, SET_FANS).await?;
        let wanted = fans(mode, fixed, &curve).map_err(fdo::Error::InvalidArgs)?;
        self.controller().set_fans(wanted).map_err(fdo::Error::Failed)?;
        self.0.1.notify_one();
        self.fan_mode_changed(&emitter).await?;
        self.fan_fixed_changed(&emitter).await?;
        Ok(self.fan_curve_changed(&emitter).await?)
    }

    #[zbus(property)]
    fn fan_mode(&self) -> u8 {
        self.controller().state().fans.mode as u8
    }

    #[zbus(property)]
    fn fan_fixed(&self) -> u8 {
        self.controller().state().fans.fixed
    }

    #[zbus(property)]
    fn fan_curve(&self) -> Vec<Point> {
        self.controller().state().fans.curve.to_vec()
    }

    async fn set_fan_floor(
        &self,
        card: &str,
        floor: u8,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
    ) -> fdo::Result<()> {
        authorize(bus, &header, SET_FANS).await?;
        self.controller().set_fan_floor(card, floor).map_err(fdo::Error::Failed)
    }

    async fn calibrate_fans(
        &self,
        card: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
    ) -> fdo::Result<()> {
        authorize(bus, &header, SET_FANS).await?;
        self.controller().calibrate_fans(card).map_err(fdo::Error::Failed)?;
        self.0.1.notify_one();
        Ok(())
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn fan_status(&self) -> (HashMap<String, u8>, String, String) {
        let status = self.controller().fan_status().clone();
        (status.floors, status.calibrating, status.problem)
    }
}

impl Service {
    fn controller(&self) -> MutexGuard<'_, Controller> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Asks polkit about the caller's bus name, which cannot be reused or faked.
async fn authorize(bus: &Connection, header: &Header<'_>, action: &str) -> fdo::Result<()> {
    let sender = header
        .sender()
        .ok_or_else(|| fdo::Error::AccessDenied("the caller has no bus name".into()))?;
    let subject = ("system-bus-name", HashMap::from([("name", Value::from(sender.as_str()))]));
    let (allowed, _, _) = AuthorityProxy::new(bus)
        .await?
        .check_authorization(&subject, action, &HashMap::new(), ALLOW_PASSWORD_PROMPT, "")
        .await?;
    if allowed {
        Ok(())
    } else {
        Err(fdo::Error::AccessDenied(
            "you are not allowed to change the GPU's power or fans".into(),
        ))
    }
}
