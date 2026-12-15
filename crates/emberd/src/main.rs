//! The root service that sets GPU power limits and fans for Ember. It does
//! nothing until asked, and leaves what other tools set alone until then.

mod bus;
mod calibration;
mod controller;
mod watchdog;

use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use controller::Controller;
use watchdog::Watchdog;

const STATE: &str = "/var/lib/ember";
const INTERVAL: Duration = Duration::from_secs(3);

/// The controller, and the signal that its settings changed.
type Shared = Arc<(Mutex<Controller>, Condvar)>;

fn main() -> ExitCode {
    let result = match std::env::args().nth(1).as_deref() {
        None => run(),
        // Run by systemd when the service stops or crashes.
        Some("--reset") => {
            Controller::open(Path::new(STATE)).and_then(|mut c| c.restore_defaults())
        }
        Some(other) => Err(format!("unknown argument {other}; usage: emberd [--reset]")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("emberd: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut controller = Controller::open(Path::new(STATE))?;
    controller.resume()?;
    let shared: Shared = Arc::new((Mutex::new(controller), Condvar::new()));
    let _connection = bus::serve(shared.clone())?;

    let watchdog = Watchdog::from_env();
    let (controller, changed) = &*shared;
    let mut controller = controller.lock().unwrap_or_else(PoisonError::into_inner);
    let mut last_error = None;
    loop {
        // Reported from the loop that holds the lock, so a stuck driver call
        // anywhere in the service stops the reports.
        if let Some(watchdog) = &watchdog {
            watchdog.report();
        }
        let pause = if controller.is_busy() {
            let error = controller.tick().err();
            // Once per problem, not every few seconds.
            if error != last_error
                && let Some(e) = &error
            {
                eprintln!("emberd: {e}");
            }
            last_error = error;
            Some(INTERVAL)
        } else {
            watchdog.as_ref().map(|watchdog| watchdog.every)
        };
        controller = match pause {
            Some(pause) => {
                changed.wait_timeout(controller, pause).unwrap_or_else(PoisonError::into_inner).0
            }
            None => changed.wait(controller).unwrap_or_else(PoisonError::into_inner),
        };
    }
}
