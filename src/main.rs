#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod keyboard;
mod osd;
mod settings;
mod startup;
mod state;

fn main() {
    let command = std::env::args().nth(1);
    let maintenance = matches!(
        command.as_deref(),
        Some("--refresh-startup" | "--remove-startup")
    );
    let result = match command.as_deref() {
        Some("--refresh-startup") => startup::refresh(),
        Some("--remove-startup") => startup::set_enabled(false),
        _ => app::run(),
    };
    if let Err(error) = result {
        if maintenance {
            eprintln!("Startup configuration failed: {error}");
            std::process::exit(1);
        }
        let message: Vec<u16> = format!("WinCaps could not start: {error}\0")
            .encode_utf16()
            .collect();
        // SAFETY: Both strings are terminated and remain valid throughout the call.
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                None,
                windows::core::PCWSTR(message.as_ptr()),
                windows::core::w!("WinCaps"),
                windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
            );
        }
    }
}
