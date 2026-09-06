#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod keyboard;
mod osd;
mod settings;
mod state;

fn main() {
    if let Err(error) = app::run() {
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
