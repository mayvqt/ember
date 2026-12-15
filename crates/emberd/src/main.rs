//! The root service that sets GPU power limits for Ember. It does nothing
//! until asked, and leaves limits set by other tools alone until then.

mod bus;
mod controller;

use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use controller::Controller;

const STATE: &str = "/var/lib/ember/state.toml";
const AUTO_INTERVAL: Duration = Duration::from_secs(3);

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

    let (controller, changed) = &*shared;
    let mut controller = controller.lock().unwrap_or_else(PoisonError::into_inner);
    let mut last_error = None;
    loop {
        if controller.settings().auto {
            let error = controller.auto_tick().err();
            // Once per problem, not every few seconds.
            if error != last_error
                && let Some(e) = &error
            {
                eprintln!("emberd: {e}");
            }
            last_error = error;
            controller = changed
                .wait_timeout(controller, AUTO_INTERVAL)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        } else {
            controller = changed.wait(controller).unwrap_or_else(PoisonError::into_inner);
        }
    }
}
