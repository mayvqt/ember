//! emberd on the system bus. Polkit decides who may change anything.

use std::collections::HashMap;
use std::sync::{MutexGuard, PoisonError};

use ember_core::power::Preset;
use ember_core::service::{NAME, PATH};
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::Value;
use zbus::{Connection, fdo};

use crate::Shared;
use crate::controller::{Controller, Settings};

const ACTION: &str = "io.github.mayvqt.ember.set-power-limit";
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
    async fn set_preset(
        &self,
        name: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        authorize(bus, &header).await?;
        let preset = Preset::from_name(name)
            .ok_or_else(|| fdo::Error::InvalidArgs(format!("there is no preset \"{name}\"")))?;
        self.change(|controller| controller.set_preset(preset))?;
        Ok(self.preset_changed(&emitter).await?)
    }

    async fn set_auto(
        &self,
        on: bool,
        target: u8,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        authorize(bus, &header).await?;
        self.change(|controller| controller.set_auto(on, target))?;
        self.auto_changed(&emitter).await?;
        Ok(self.target_changed(&emitter).await?)
    }

    #[zbus(property)]
    fn preset(&self) -> &'static str {
        self.settings().preset.name()
    }

    #[zbus(property)]
    fn auto(&self) -> bool {
        self.settings().auto
    }

    #[zbus(property)]
    fn target(&self) -> u8 {
        self.settings().target
    }
}

impl Service {
    fn controller(&self) -> MutexGuard<'_, Controller> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn settings(&self) -> Settings {
        self.controller().settings()
    }

    fn change(
        &self,
        change: impl FnOnce(&mut Controller) -> Result<(), String>,
    ) -> fdo::Result<()> {
        change(&mut self.controller()).map_err(fdo::Error::Failed)?;
        self.0.1.notify_one();
        Ok(())
    }
}

/// Asks polkit about the caller's bus name, which cannot be reused or faked.
async fn authorize(bus: &Connection, header: &Header<'_>) -> fdo::Result<()> {
    let sender = header
        .sender()
        .ok_or_else(|| fdo::Error::AccessDenied("the caller has no bus name".into()))?;
    let subject = ("system-bus-name", HashMap::from([("name", Value::from(sender.as_str()))]));
    let (allowed, _, _) = AuthorityProxy::new(bus)
        .await?
        .check_authorization(&subject, ACTION, &HashMap::new(), ALLOW_PASSWORD_PROMPT, "")
        .await?;
    if allowed {
        Ok(())
    } else {
        Err(fdo::Error::AccessDenied("you are not allowed to change the GPU power limit".into()))
    }
}
