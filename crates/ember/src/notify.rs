//! Desktop notifications.

use std::collections::HashMap;

use zbus::blocking::Connection;
use zbus::zvariant::Value;

/// Also logs the message, which is all that is left if no desktop shows it.
pub fn notify(bus: &Connection, title: &str, body: &str) {
    eprintln!("ember: {title}: {body}");
    let sent = bus.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &(
            "Ember",
            0u32,
            "io.github.mayvqt.Ember",
            title,
            body,
            Vec::<&str>::new(),
            HashMap::<&str, Value<'_>>::new(),
            -1i32,
        ),
    );
    if let Err(e) = sent {
        eprintln!("ember: cannot show a notification: {e}");
    }
}
