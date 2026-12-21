//! A native macOS menu bar app showing the Persian Jalali date.

mod calendar;
mod date_service;
mod events;
mod events_data;

#[cfg(target_os = "macos")]
mod app;
#[cfg(target_os = "macos")]
mod calendar_ui;
#[cfg(target_os = "macos")]
mod fonts;
#[cfg(target_os = "macos")]
mod menu_bar;
#[cfg(target_os = "macos")]
mod notify;
#[cfg(target_os = "macos")]
mod popover;
#[cfg(target_os = "macos")]
mod user_events;

fn main() {
    #[cfg(target_os = "macos")]
    app::run();

    #[cfg(not(target_os = "macos"))]
    eprintln!("jalali-menu-bar is a macOS-only application");
}
