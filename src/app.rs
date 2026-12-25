use crate::{
    keyboard::{self, Worker},
    osd::{self, Osd},
    settings::{HOLD_PRESETS, Settings},
};
use std::{
    cell::{Cell, RefCell},
    mem::size_of,
};
use windows::{
    Win32::{
        Foundation::*,
        System::{
            LibraryLoader::GetModuleHandleW, RemoteDesktop::*, Rpc::RPC_S_INVALID_BINDING,
            Threading::CreateMutexW,
        },
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

const TRAY: u32 = WM_APP + 10;
const TOGGLE: usize = 1;
const EXIT: usize = 2;
const NOTIFICATIONS: usize = 3;
const STARTUP: usize = 4;
const HOLD_FIRST: usize = 10;
const SESSION_TIMER: usize = 1;
const TRAY_TIMER: usize = 2;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

struct App {
    worker: Worker,
    osd: Osd,
    tray: NOTIFYICONDATAW,
    pause: PauseState,
    settings: Settings,
    session_registered: bool,
    tray_added: bool,
}

#[derive(Clone, Copy)]
struct PauseState {
    manual: bool,
    rdp: bool,
}

impl PauseState {
    fn paused(self) -> bool {
        self.manual || self.rdp
    }

    fn toggle(&mut self) {
        if !self.rdp {
            self.manual = !self.manual;
        }
    }
}

impl App {
    fn refresh_session(&mut self) {
        let rdp = in_rdp_session();
        let changed = self.pause.rdp != rdp;
        self.pause.rdp = rdp;
        self.worker.reset(self.pause.paused());
        self.osd.hide();
        if changed {
            self.update_tooltip();
        }
    }

    fn update_tooltip(&mut self) {
        tooltip(&mut self.tray, self.pause);
        // SAFETY: The UI thread owns the notification icon and its data.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &self.tray);
        }
    }
}

pub fn run() -> Result<()> {
    // SAFETY: The main thread creates and owns the UI windows and runs their message loop.
    unsafe {
        let _instance = Owned::new(CreateMutexW(None, false, w!("Local\\WinCaps"))?);
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        let instance = GetModuleHandleW(None)?;
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: w!("WinCaps"),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(Error::from_thread());
        }
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!("WinCaps"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        // Subscribe before the initial query so a connection change cannot be missed.
        let session_registered = register_session(window);
        let result = (|| -> Result<()> {
            let settings = Settings::load();
            let pause = PauseState {
                manual: false,
                rdp: in_rdp_session(),
            };
            let worker = Worker::start(window, settings.hold_ms, pause.paused())?;
            let osd = Osd::new(window)?;
            let mut tray = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: window,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: TRAY,
                hIcon: tray_icon()?,
                ..Default::default()
            };
            tooltip(&mut tray, pause);
            let tray_added = add_tray(window, &tray);
            APP.with_borrow_mut(|app| {
                *app = Some(App {
                    worker,
                    osd,
                    tray,
                    pause,
                    settings,
                    session_registered,
                    tray_added,
                })
            });
            let mut message = MSG::default();
            loop {
                match GetMessageW(&mut message, None, 0, 0).0 {
                    -1 => return Err(Error::from_thread()),
                    0 => break,
                    _ => {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
            }
            Ok(())
        })();
        APP.with_borrow_mut(|app| {
            let _ = KillTimer(Some(window), SESSION_TIMER);
            if app
                .as_ref()
                .map_or(session_registered, |app| app.session_registered)
            {
                let _ = WTSUnRegisterSessionNotification(window);
            }
            if let Some(app) = app.take() {
                let _ = KillTimer(Some(window), TRAY_TIMER);
                if app.tray_added {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &app.tray);
                }
                let _ = DestroyIcon(app.tray.hIcon);
                drop(app);
            }
        });
        let _ = DestroyWindow(window);
        result
    }
}

fn add_tray(window: HWND, tray: &NOTIFYICONDATAW) -> bool {
    // SAFETY: The UI thread owns the window, icon, and retry timer.
    unsafe {
        let added = Shell_NotifyIconW(NIM_ADD, tray).as_bool();
        if added {
            let _ = KillTimer(Some(window), TRAY_TIMER);
        } else if SetTimer(Some(window), TRAY_TIMER, 1000, None) == 0 {
            eprintln!("Could not schedule tray retry");
        }
        added
    }
}

fn checked(value: bool) -> MENU_ITEM_FLAGS {
    if value { MF_CHECKED } else { MF_UNCHECKED }
}

fn in_rdp_session() -> bool {
    // SAFETY: WTSClientProtocolType returns a USHORT for this process's session.
    // Check its size before reading and free the WTS allocation even on a short result.
    unsafe {
        let mut buffer = PWSTR::null();
        let mut bytes = 0;
        if WTSQuerySessionInformationW(
            None,
            WTS_CURRENT_SESSION,
            WTSClientProtocolType,
            &mut buffer,
            &mut bytes,
        )
        .is_ok()
            && !buffer.is_null()
        {
            let protocol = (bytes as usize >= size_of::<u16>()).then(|| buffer.0.read_unaligned());
            WTSFreeMemory(buffer.0.cast());
            if let Some(protocol) = protocol {
                return u32::from(protocol) == WTS_PROTOCOL_TYPE_RDP;
            }
        }
        // Remote Desktop Services may still be starting at login.
        GetSystemMetrics(SM_REMOTESESSION) != 0
    }
}

fn register_session(window: HWND) -> bool {
    // SAFETY: The main window owns this retry timer and the session registration.
    unsafe {
        let _ = KillTimer(Some(window), SESSION_TIMER);
        match WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) {
            Ok(()) => true,
            Err(error) => {
                if error.code() == HRESULT::from_win32(RPC_S_INVALID_BINDING.0 as u32) {
                    // Retry only while the service is unavailable; keep the keyboard usable.
                    SetTimer(Some(window), SESSION_TIMER, 1000, None);
                } else {
                    eprintln!("Session notifications: {error}");
                }
                false
            }
        }
    }
}

fn report_setting_error(window: HWND, result: Result<()>) {
    if let Err(error) = result {
        let text = HSTRING::from(format!("Could not save the setting: {error}"));
        // SAFETY: The owner window and message text live throughout this modal call.
        unsafe {
            MessageBoxW(Some(window), &text, w!("WinCaps"), MB_OK | MB_ICONERROR);
        }
    }
}

fn tooltip(tray: &mut NOTIFYICONDATAW, pause: PauseState) {
    tray.szTip.fill(0);
    let text = if pause.rdp {
        "WinCaps - paused (RDP session)"
    } else if pause.manual {
        "WinCaps - paused"
    } else {
        "WinCaps - active"
    };
    for (slot, ch) in tray.szTip.iter_mut().zip(text.encode_utf16()) {
        *slot = ch;
    }
}

fn tray_icon() -> Result<HICON> {
    // SAFETY: Resource 1 is embedded by build.rs. LoadImageW selects the closest
    // size and returns an owned icon, released by the tray cleanup code.
    unsafe {
        let icon = LoadImageW(
            Some(GetModuleHandleW(None)?.into()),
            PCWSTR(std::ptr::without_provenance(1)),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        )?;
        Ok(HICON(icon.0))
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: All handles belong to this UI thread; menu tracking runs without a borrowed App.
    unsafe {
        match message {
            WM_TIMER if wparam.0 == TRAY_TIMER => APP.with_borrow_mut(|app| {
                if let Some(app) = app
                    && !app.tray_added
                {
                    app.tray_added = add_tray(window, &app.tray);
                }
            }),
            WM_TIMER if wparam.0 == SESSION_TIMER => APP.with_borrow_mut(|app| {
                if let Some(app) = app
                    && !app.session_registered
                {
                    app.session_registered = register_session(window);
                    if app.session_registered {
                        app.refresh_session();
                    }
                }
            }),
            TRAY if lparam.0 as u32 == WM_RBUTTONUP || lparam.0 as u32 == WM_CONTEXTMENU => {
                let (pause, hold_ms, notifications) = APP.with_borrow(|app| {
                    let app = app.as_ref().unwrap();
                    (app.pause, app.settings.hold_ms, app.settings.notifications)
                });
                if let Ok(menu) = CreatePopupMenu() {
                    let (flags, label) = if pause.rdp {
                        (MF_STRING | MF_GRAYED, w!("Paused (RDP session)"))
                    } else if pause.manual {
                        (MF_STRING, w!("Resume"))
                    } else {
                        (MF_STRING, w!("Pause"))
                    };
                    let _ = AppendMenuW(menu, flags, TOGGLE, label);
                    if let Ok(holds) = CreatePopupMenu() {
                        for (index, value) in HOLD_PRESETS.into_iter().enumerate() {
                            let label = HSTRING::from(format!("{value} ms"));
                            let _ = AppendMenuW(
                                holds,
                                MF_STRING | checked(value == hold_ms),
                                HOLD_FIRST + index,
                                &label,
                            );
                        }
                        let _ = AppendMenuW(menu, MF_POPUP, holds.0 as usize, w!("Hold threshold"));
                    }
                    let _ = AppendMenuW(
                        menu,
                        MF_STRING | checked(notifications),
                        NOTIFICATIONS,
                        w!("Show notifications"),
                    );
                    let startup = crate::startup::enabled();
                    let flags = match startup {
                        Ok(enabled) => MF_STRING | checked(enabled),
                        Err(_) => MF_STRING | MF_GRAYED,
                    };
                    let _ = AppendMenuW(menu, flags, STARTUP, w!("Start at login"));
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                    let _ = AppendMenuW(menu, MF_STRING, EXIT, w!("Exit"));
                    let mut point = POINT::default();
                    let _ = GetCursorPos(&mut point);
                    let _ = SetForegroundWindow(window);
                    let choice = TrackPopupMenu(
                        menu,
                        TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                        point.x,
                        point.y,
                        Some(0),
                        window,
                        None,
                    );
                    let _ = DestroyMenu(menu);
                    let _ = PostMessageW(
                        Some(window),
                        WM_COMMAND,
                        WPARAM(choice.0 as usize),
                        LPARAM(0),
                    );
                    let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
                }
            }
            WM_COMMAND if wparam.0 == TOGGLE => APP.with_borrow_mut(|app| {
                if let Some(app) = app {
                    app.pause.toggle();
                    app.worker.pause(app.pause.paused());
                    app.osd.hide();
                    app.update_tooltip();
                }
            }),
            WM_COMMAND if wparam.0 == STARTUP => {
                let result = crate::startup::enabled()
                    .and_then(|enabled| crate::startup::set_enabled(!enabled));
                report_setting_error(window, result);
            }
            WM_COMMAND
                if wparam.0 == NOTIFICATIONS
                    || (HOLD_FIRST..HOLD_FIRST + HOLD_PRESETS.len()).contains(&wparam.0) =>
            {
                let result = APP.with_borrow_mut(|app| -> Result<()> {
                    let app = app.as_mut().unwrap();
                    if wparam.0 == NOTIFICATIONS {
                        app.settings
                            .set_notifications(!app.settings.notifications)?;
                        app.osd.hide();
                    } else {
                        app.settings.set_hold(HOLD_PRESETS[wparam.0 - HOLD_FIRST])?;
                        app.worker.set_hold(app.settings.hold_ms);
                    }
                    Ok(())
                });
                report_setting_error(window, result);
            }
            WM_COMMAND if wparam.0 == EXIT => PostQuitMessage(0),
            WM_CLOSE => PostQuitMessage(0),
            WM_ENDSESSION if wparam.0 != 0 => PostQuitMessage(0),
            WM_WTSSESSION_CHANGE | WM_POWERBROADCAST
                if message == WM_WTSSESSION_CHANGE
                    || matches!(
                        wparam.0 as u32,
                        PBT_APMSUSPEND | PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND
                    ) =>
            {
                APP.with_borrow_mut(|app| {
                    if let Some(app) = app {
                        app.refresh_session();
                    }
                });
                return LRESULT(1);
            }
            WM_DISPLAYCHANGE => APP.with_borrow(|app| {
                if let Some(app) = app {
                    app.osd.hide();
                }
            }),
            keyboard::CAPS_CHANGED => APP.with_borrow_mut(|app| {
                if let Some(app) = app
                    && !app.pause.paused()
                    && app.settings.notifications
                    && let Err(error) = app.osd.show(wparam.0 != 0)
                {
                    eprintln!("Status window: {error}");
                }
            }),
            osd::REDRAW | WM_SETTINGCHANGE => APP.with_borrow_mut(|app| {
                if let Some(app) = app {
                    let _ = app.osd.draw();
                }
            }),
            _ if message != 0 && message == TASKBAR_CREATED.get() => {
                APP.with_borrow_mut(|app| {
                    if let Some(app) = app {
                        app.tray_added = add_tray(window, &app.tray);
                    }
                });
                return DefWindowProcW(window, message, wparam, lparam);
            }
            // Window positioning can synchronously reenter here while App is borrowed.
            _ => return DefWindowProcW(window, message, wparam, lparam),
        }
        LRESULT(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rdp_pause_preserves_the_local_choice() {
        for manual in [false, true] {
            let mut pause = PauseState { manual, rdp: false };
            assert_eq!(pause.paused(), manual);

            pause.rdp = true;
            assert!(pause.paused());
            // A command from a menu opened before the switch must not change the local choice.
            pause.toggle();
            assert!(pause.paused());

            pause.rdp = false;
            assert_eq!(pause.paused(), manual);
            pause.toggle();
            assert_eq!(pause.paused(), !manual);
        }
    }

    #[test]
    fn window_callbacks_allow_borrowed_app() {
        // SAFETY: This thread creates and destroys a hidden window with our window procedure.
        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: GetModuleHandleW(None).unwrap().into(),
                lpszClassName: w!("WinCaps.ReentryTest"),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&class), 0);
            APP.with_borrow_mut(|_| {
                let window = CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    class.lpszClassName,
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    100,
                    50,
                    None,
                    None,
                    Some(class.hInstance),
                    None,
                )
                .unwrap();
                SetWindowPos(window, Some(HWND_TOPMOST), 10, 10, 100, 50, SWP_NOACTIVATE).unwrap();
                DestroyWindow(window).unwrap();
            });
            UnregisterClassW(class.lpszClassName, Some(class.hInstance)).unwrap();
        }
    }
}
