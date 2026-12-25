use crate::state::{Action, Press};
use std::{cell::RefCell, mem::size_of, sync::mpsc, thread};
use windows::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetTickCount},
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::*,
};

pub const CAPS_CHANGED: u32 = WM_APP + 1;
const PAUSE: u32 = WM_APP + 2;
const EXECUTE: u32 = WM_APP + 3;
const SET_HOLD: u32 = WM_APP + 5;
const RESET: u32 = WM_APP + 6;
const INJECTED: usize = 0x57434150;
const HOLD_TIMER: usize = 1;
const CONFIRM_TIMER: usize = 2;

thread_local! { static STATE: RefCell<Option<Keyboard>> = const { RefCell::new(None) }; }

struct Keyboard {
    window: HWND,
    ui: HWND,
    press: Option<Press>,
    foreground: HWND,
    paused: bool,
    passthrough: bool,
    confirming: Option<bool>,
    hold_ms: u32,
}

impl Keyboard {
    fn new(window: HWND, ui: HWND, hold_ms: u32, paused: bool) -> Self {
        Self {
            window,
            ui,
            press: None,
            foreground: HWND::default(),
            paused,
            passthrough: false,
            confirming: None,
            hold_ms,
        }
    }

    fn reset(&mut self, paused: bool) {
        *self = Self::new(self.window, self.ui, self.hold_ms, paused);
    }
}

pub struct Worker {
    window: HWND,
    thread: Option<thread::JoinHandle<()>>,
}

impl Worker {
    pub fn start(ui: HWND, hold_ms: u32, paused: bool) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel(1);
        let ui = ui.0 as usize;
        let thread = thread::spawn(move || {
            // SAFETY: This thread owns the hook, window, and message loop until cleanup.
            unsafe {
                let setup = (|| -> Result<(HWND, HHOOK)> {
                    let instance = GetModuleHandleW(None)?;
                    let class = WNDCLASSW {
                        lpfnWndProc: Some(window_proc),
                        hInstance: instance.into(),
                        lpszClassName: w!("WinCaps.Keyboard"),
                        ..Default::default()
                    };
                    if RegisterClassW(&class) == 0 {
                        return Err(Error::from_thread());
                    }
                    let window = CreateWindowExW(
                        WINDOW_EX_STYLE::default(),
                        class.lpszClassName,
                        w!(""),
                        WINDOW_STYLE::default(),
                        0,
                        0,
                        0,
                        0,
                        Some(HWND_MESSAGE),
                        None,
                        Some(instance.into()),
                        None,
                    )?;
                    STATE.with_borrow_mut(|state| {
                        *state = Some(Keyboard::new(window, HWND(ui as _), hold_ms, paused));
                    });
                    match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), Some(instance.into()), 0) {
                        Ok(hook) => Ok((window, hook)),
                        Err(error) => {
                            let _ = DestroyWindow(window);
                            Err(error)
                        }
                    }
                })();
                match setup {
                    Ok((window, hook)) => {
                        let _ = tx.send(Ok(window.0 as usize));
                        let mut msg = MSG::default();
                        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                            DispatchMessageW(&msg);
                        }
                        let _ = UnhookWindowsHookEx(hook);
                        let _ = DestroyWindow(window);
                        STATE.with_borrow_mut(|state| *state = None);
                    }
                    Err(error) => {
                        let _ = tx.send(Err(error));
                    }
                }
            }
        });
        let window = rx
            .recv()
            .map_err(|_| Error::new(E_FAIL, "Keyboard thread did not start"))??;
        Ok(Self {
            window: HWND(window as _),
            thread: Some(thread),
        })
    }

    pub fn pause(&self, paused: bool) {
        // SAFETY: The worker window remains alive until this owner is dropped.
        unsafe {
            let _ = PostMessageW(Some(self.window), PAUSE, WPARAM(paused as usize), LPARAM(0));
        }
    }

    pub fn set_hold(&self, hold_ms: u32) {
        // SAFETY: The worker window owns the receiving message loop.
        unsafe {
            let _ = PostMessageW(
                Some(self.window),
                SET_HOLD,
                WPARAM(hold_ms as usize),
                LPARAM(0),
            );
        }
    }

    pub fn reset(&self, paused: bool) {
        // SAFETY: The worker applies the new pause state and discards stale gestures together.
        unsafe {
            let _ = PostMessageW(Some(self.window), RESET, WPARAM(paused as usize), LPARAM(0));
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // SAFETY: The worker owns the receiving window and destroys it after its loop exits.
        unsafe {
            let _ = PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn modifiers_down() -> bool {
    // SAFETY: These are valid virtual-key codes; only the current down bit is used.
    unsafe {
        [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
            .iter()
            .any(|key| GetAsyncKeyState(key.0 as i32) < 0)
    }
}

fn caps_on() -> bool {
    // SAFETY: VK_CAPITAL is a valid toggle-key code.
    unsafe { GetKeyState(VK_CAPITAL.0 as i32) & 1 != 0 }
}

fn chinese_input(window: HWND) -> bool {
    // SAFETY: Query the foreground window's thread, not this hook thread's input language.
    unsafe {
        let thread = GetWindowThreadProcessId(window, None);
        thread != 0 && is_chinese_layout(GetKeyboardLayout(thread))
    }
}

fn is_chinese_layout(layout: HKL) -> bool {
    // PRIMARYLANGID: all Chinese sublanguages share primary language 0x04.
    layout.0 as usize & 0x03ff == 0x04
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: Windows supplies a KBDLLHOOKSTRUCT for HC_ACTION, valid during this callback.
    unsafe {
        if code != HC_ACTION as i32 {
            return CallNextHookEx(None, code, wparam, lparam);
        }
        let event = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        if event.dwExtraInfo == INJECTED {
            return CallNextHookEx(None, code, wparam, lparam);
        }
        let down = wparam.0 as u32 == WM_KEYDOWN || wparam.0 as u32 == WM_SYSKEYDOWN;
        let swallowed = STATE.with_borrow_mut(|state| {
            let state = state.as_mut().unwrap();
            if event.vkCode != VK_CAPITAL.0 as u32 {
                if down
                    && [
                        VK_LCONTROL,
                        VK_RCONTROL,
                        VK_LSHIFT,
                        VK_RSHIFT,
                        VK_LMENU,
                        VK_RMENU,
                        VK_LWIN,
                        VK_RWIN,
                    ]
                    .iter()
                    .any(|key| key.0 as u32 == event.vkCode)
                    && let Some(press) = &mut state.press
                {
                    press.cancel();
                }
                return false;
            }
            if down {
                if state.passthrough {
                    return false;
                }
                if state.press.is_some() {
                    return true;
                }
                let foreground = GetForegroundWindow();
                if state.paused || modifiers_down() || !chinese_input(foreground) {
                    state.passthrough = true;
                    return false;
                }
                state.press = Some(Press::new(event.time, caps_on(), state.hold_ms));
                state.foreground = foreground;
                if SetTimer(Some(state.window), HOLD_TIMER, state.hold_ms, None) == 0 {
                    state.press = None;
                    state.passthrough = true;
                    return false;
                }
            } else {
                state.passthrough = false;
                let Some(mut press) = state.press.take() else {
                    return false;
                };
                let _ = KillTimer(Some(state.window), HOLD_TIMER);
                if GetForegroundWindow() != state.foreground
                    || modifiers_down()
                    || !chinese_input(state.foreground)
                {
                    press.cancel();
                }
                if let Some(action) = press.release(event.time) {
                    queue(state.window, state.foreground, action);
                }
            }
            true
        });
        if swallowed {
            LRESULT(1)
        } else {
            CallNextHookEx(None, code, wparam, lparam)
        }
    }
}

fn queue(window: HWND, foreground: HWND, action: Action) {
    let value = match action {
        Action::CtrlSpace => 0,
        Action::Caps(false) => 1,
        Action::Caps(true) => 2,
    };
    // SAFETY: Only an integer action is posted; no borrowed data crosses callbacks.
    unsafe {
        let _ = PostMessageW(
            Some(window),
            EXECUTE,
            WPARAM(value),
            LPARAM(foreground.0 as isize),
        );
    }
}

fn send(keys: &[(VIRTUAL_KEY, bool)]) -> bool {
    let inputs: Vec<INPUT> = keys
        .iter()
        .map(|&(key, up)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: key,
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS::default()
                    },
                    dwExtraInfo: INJECTED,
                    ..Default::default()
                },
            },
        })
        .collect();
    // SAFETY: Each INPUT contains the keyboard variant and the correct structure size.
    unsafe {
        let sent = SendInput(&inputs, size_of::<INPUT>() as i32) as usize;
        sent == inputs.len()
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Windows invokes this on the worker thread; no references are held across injection.
    unsafe {
        match message {
            WM_TIMER if wparam.0 == HOLD_TIMER => {
                STATE.with_borrow_mut(|state| {
                    let state = state.as_mut().unwrap();
                    if let Some(press) = &mut state.press {
                        if GetForegroundWindow() != state.foreground
                            || modifiers_down()
                            || !chinese_input(state.foreground)
                        {
                            press.cancel();
                        }
                        if let Some(action) = press.hold(GetTickCount()) {
                            queue(window, state.foreground, action);
                        }
                        if press.finished() {
                            let _ = KillTimer(Some(window), HOLD_TIMER);
                        }
                    }
                });
            }
            EXECUTE => {
                let allowed = STATE.with_borrow(|state| {
                    let state = state.as_ref().unwrap();
                    let foreground = HWND(lparam.0 as _);
                    !state.paused
                        && foreground == GetForegroundWindow()
                        && chinese_input(foreground)
                });
                if allowed && !modifiers_down() {
                    if wparam.0 == 0 {
                        if !send(&[
                            (VK_CONTROL, false),
                            (VK_SPACE, false),
                            (VK_SPACE, true),
                            (VK_CONTROL, true),
                        ]) {
                            // Finish owned keys without replaying the shortcut.
                            send(&[(VK_SPACE, true), (VK_CONTROL, true)]);
                        }
                    } else {
                        let desired = wparam.0 == 2;
                        if caps_on() != desired && send(&[(VK_CAPITAL, false), (VK_CAPITAL, true)])
                        {
                            STATE.with_borrow_mut(|state| {
                                state.as_mut().unwrap().confirming = Some(desired)
                            });
                            SetTimer(Some(window), CONFIRM_TIMER, 20, None);
                        }
                    }
                }
            }
            WM_TIMER if wparam.0 == CONFIRM_TIMER => {
                let _ = KillTimer(Some(window), CONFIRM_TIMER);
                STATE.with_borrow_mut(|state| {
                    let state = state.as_mut().unwrap();
                    if state
                        .confirming
                        .take()
                        .is_some_and(|desired| desired == caps_on())
                    {
                        let _ = PostMessageW(
                            Some(state.ui),
                            CAPS_CHANGED,
                            WPARAM(caps_on() as usize),
                            LPARAM(0),
                        );
                    }
                });
            }
            PAUSE => STATE.with_borrow_mut(|state| {
                let state = state.as_mut().unwrap();
                state.paused = wparam.0 != 0;
                if let Some(press) = &mut state.press {
                    press.cancel();
                }
                let _ = KillTimer(Some(window), HOLD_TIMER);
            }),
            SET_HOLD => STATE.with_borrow_mut(|state| {
                state.as_mut().unwrap().hold_ms = wparam.0 as u32;
            }),
            RESET => STATE.with_borrow_mut(|state| {
                state.as_mut().unwrap().reset(wparam.0 != 0);
                let _ = KillTimer(Some(window), HOLD_TIMER);
                let _ = KillTimer(Some(window), CONFIRM_TIMER);
            }),
            WM_CLOSE => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, wparam, lparam),
        }
        LRESULT(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_switch_discards_pending_input_and_keeps_the_threshold() {
        let mut keyboard = Keyboard::new(HWND::default(), HWND::default(), 500, false);
        keyboard.press = Some(Press::new(0, false, keyboard.hold_ms));
        keyboard.confirming = Some(true);
        keyboard.reset(true);
        assert!(keyboard.paused);
        assert!(keyboard.press.is_none());
        assert!(keyboard.confirming.is_none());

        keyboard.passthrough = true;
        keyboard.reset(false);
        assert!(!keyboard.paused);
        assert!(!keyboard.passthrough);
        assert_eq!(keyboard.hold_ms, 500);
    }

    #[test]
    fn chinese_input_languages() {
        for layout in [0x0804usize, 0x0404, 0x0c04, 0x1004, 0x1404, 0xe0200804] {
            assert!(is_chinese_layout(HKL(layout as _)));
        }
        for layout in [0usize, 0x0409, 0x0809, 0x0419, 0x0411, 0x0412] {
            assert!(!is_chinese_layout(HKL(layout as _)));
        }
    }
}
