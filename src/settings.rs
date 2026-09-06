use std::{mem::size_of, os::windows::ffi::OsStrExt};
use windows::{
    Win32::{Foundation::*, System::Registry::*},
    core::*,
};

const KEY: PCWSTR = w!("Software\\WinCaps");
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
pub const HOLD_PRESETS: [u32; 3] = [250, 350, 500];

pub struct Settings {
    pub hold_ms: u32,
    pub notifications: bool,
}

impl Settings {
    pub fn load() -> Self {
        let hold_ms = read(w!("HoldMs"))
            .filter(|value| HOLD_PRESETS.contains(value))
            .unwrap_or(350);
        Self {
            hold_ms,
            notifications: read(w!("Notifications")).unwrap_or(1) != 0,
        }
    }

    pub fn set_hold(&mut self, value: u32) -> Result<()> {
        write(w!("HoldMs"), value)?;
        self.hold_ms = value;
        Ok(())
    }

    pub fn set_notifications(&mut self, value: bool) -> Result<()> {
        write(w!("Notifications"), value as u32)?;
        self.notifications = value;
        Ok(())
    }
}

fn read(name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut bytes = size_of::<u32>() as u32;
    // SAFETY: The buffer holds one DWORD and remains valid throughout the call.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut _ as _),
            Some(&mut bytes),
        )
        .ok()
        .ok()
        .map(|()| value)
    }
}

fn write(name: PCWSTR, value: u32) -> Result<()> {
    // SAFETY: The DWORD buffer is valid; this creates only the application's user key.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            KEY,
            name,
            REG_DWORD.0,
            Some(&value as *const _ as _),
            size_of::<u32>() as u32,
        )
        .ok()
    }
}

pub fn startup_enabled() -> Result<bool> {
    // SAFETY: Only the presence of the application's named startup value is queried.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            w!("WinCaps"),
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    status.ok()?;
    Ok(true)
}

pub fn set_startup(enabled: bool) -> Result<()> {
    // SAFETY: Only WinCaps's named current-user value is written or removed.
    unsafe {
        if !enabled {
            let status = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("WinCaps"));
            return if status == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                status.ok()
            };
        }
        let executable =
            std::env::current_exe().map_err(|error| Error::new(E_FAIL, error.to_string()))?;
        let command: Vec<u16> = std::iter::once('"' as u16)
            .chain(executable.as_os_str().encode_wide())
            .chain(['"' as u16, 0])
            .collect();
        if command.len() > 260 {
            return Err(Error::new(
                E_INVALIDARG,
                "Move WinCaps to a shorter path before enabling startup",
            ));
        }
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN,
            w!("WinCaps"),
            REG_SZ.0,
            Some(command.as_ptr() as _),
            (command.len() * size_of::<u16>()) as u32,
        )
        .ok()
    }
}
