//! Tells systemd the service is alive. One that hangs with a fan held at a
//! fixed speed is then killed, which hands the fans back to the card.

use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixDatagram};
use std::time::Duration;

pub struct Watchdog {
    socket: UnixDatagram,
    systemd: SocketAddr,
    /// How often to report: twice within the time systemd allows.
    pub every: Duration,
}

impl Watchdog {
    /// None when systemd is not watching, as when the service is run by hand.
    pub fn from_env() -> Option<Self> {
        let microseconds = std::env::var("WATCHDOG_USEC").ok()?.parse().ok()?;
        Self::new(&std::env::var("NOTIFY_SOCKET").ok()?, Duration::from_micros(microseconds))
    }

    fn new(address: &str, allowed: Duration) -> Option<Self> {
        // A leading @ is systemd's way of writing an abstract socket.
        let systemd = match address.strip_prefix('@') {
            Some(name) => SocketAddr::from_abstract_name(name),
            None => SocketAddr::from_pathname(address),
        };
        let socket = UnixDatagram::unbound().ok()?;
        Some(Self { socket, systemd: systemd.ok()?, every: allowed / 2 })
    }

    pub fn report(&self) {
        // If this fails systemd restarts the service, which is the safe side.
        let _ = self.socket.send_to_addr(b"WATCHDOG=1", &self.systemd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_to_systemd() {
        let path = std::env::temp_dir().join(format!("emberd-notify-{}", std::process::id()));
        let systemd = UnixDatagram::bind(&path).unwrap();
        let watchdog = Watchdog::new(path.to_str().unwrap(), Duration::from_secs(15)).unwrap();
        watchdog.report();
        let mut message = [0; 32];
        let length = systemd.recv(&mut message).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(&message[..length], b"WATCHDOG=1");
        assert!(watchdog.every < Duration::from_secs(15));
    }
}
