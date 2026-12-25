# WinCaps

Tap CapsLock to switch input mode; hold to toggle Caps Lock.
Requires Windows 11 22H2 (Build 22621) or later, x64.

## Use

Run `WinCaps-0.1.2-Setup.exe` to install for your Windows account; no administrator
permission is needed. Launch WinCaps from the Start menu. You can also run
`wincaps.exe` directly without installing.

Exit other CapsLock remapping tools first.
WinCaps only remaps CapsLock when the foreground window uses a Chinese input
language. Other input languages keep normal CapsLock behavior. A Chinese input
method's internal English mode still counts as Chinese, so tapping can switch
back. Switching to a non-Chinese input language cancels a pending gesture.
Your input method must support **Ctrl+Space** for switching Chinese/English;
WinCaps sends this shortcut without changing your input method settings.

| Gesture | Action |
|---|---|
| Tap while Caps Lock is off | Send Ctrl+Space |
| Hold while Caps Lock is off (350 ms by default) | Enable Caps Lock |
| Tap while Caps Lock is on | Disable Caps Lock without switching input mode |
| Hold while Caps Lock is on | Disable Caps Lock without switching input mode |

A brief status card appears when Caps Lock changes, without taking focus.
Shortcuts that start with Ctrl, Shift, Alt, or Win held pass through normally.
Remapping may not work in applications running as administrator.

WinCaps automatically pauses when you connect to this Windows session over
Remote Desktop (RDP), including when WinCaps starts inside an RDP session.
CapsLock passes through normally, and the tray menu shows **Paused (RDP session)**.
Returning to the local console restores your previous Pause / Resume choice.
Opening an RDP client on this computer to connect elsewhere has no effect.

## Tray menu

Right-click the WinCaps icon in the notification area:

- **Pause / Resume** — temporarily restore normal CapsLock behavior.
- **Hold threshold** — choose 250, 350, or 500 ms.
- **Show notifications** — turn the status card on or off.
- **Start at login** — enable or disable automatic startup; off by default.
- **Exit** — close WinCaps and restore normal CapsLock behavior.

The threshold and notification preference are saved automatically.

## Startup and removal

Startup is enabled through the tray menu. If using the portable executable,
keep `wincaps.exe` in a permanent folder before enabling **Start at login**.
After moving it, turn this option off and on again to update the path.
WinCaps uses a per-user scheduled task with no additional logon delay and no
administrator privileges. Open `taskschd.msc`, then **Task Scheduler Library >
WinCaps**, to inspect `Autorun for <user SID>`. Enable or disable startup through
the tray menu. Battery power does not prevent startup or stop the application.

An existing disabled task remains disabled during upgrades.
The keyboard worker starts before the status window. If the taskbar is not ready,
WinCaps keeps handling keys and retries adding its tray icon every second.

To upgrade, exit WinCaps and run the new installer; your settings are preserved.
To uninstall, exit WinCaps and remove it from Windows **Settings > Apps >
Installed apps**. This also removes its shortcut, startup task, and preferences.

For the portable version, turn off **Start at login**, choose **Exit**, and delete
the executable. To also clear saved preferences, delete the registry key
`HKEY_CURRENT_USER\Software\WinCaps`.
