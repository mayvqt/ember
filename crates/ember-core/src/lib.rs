//! What Ember's programs share: sensor reading, settings and the contract with
//! the root service.

pub mod config;
pub mod fan;
pub mod gpu;
pub mod hwmon;
pub mod palette;
pub mod power;
pub mod service;
#[cfg(test)]
mod testing;

/// Writes through a temporary file, so a reader never sees half a file.
pub fn write_atomic(path: &std::path::Path, text: &str) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&temp, text).map_err(fail)?;
    std::fs::rename(&temp, path).map_err(fail)
}
