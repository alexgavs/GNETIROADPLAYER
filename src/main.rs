#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#[cfg(windows)]
mod drives;
#[cfg(windows)]
mod i18n;
mod media;
mod telemetry;
#[cfg(windows)]
mod vlc;
#[cfg(windows)]
include!("windows.rs");
#[cfg(unix)]
mod portable;
#[cfg(unix)]
fn main() {
    if let Err(e) = portable::run() {
        eprintln!("JDR Player: {e}");
        std::process::exit(1);
    }
}
