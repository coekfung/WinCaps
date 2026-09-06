use std::mem::size_of;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dwm::*,
            Dxgi::Common::*,
            Gdi::*,
        },
        System::{LibraryLoader::GetModuleHandleW, Registry::*, SystemInformation::GetTickCount},
        UI::{Accessibility::*, Controls::MARGINS, HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
    core::*,
};

pub const REDRAW: u32 = WM_APP + 4;
const DISPLAY_MS: u32 = 800;
const CARD_SIZE: u32 = 120;

pub struct Osd {
    window: HWND,
    target: Option<ID2D1HwndRenderTarget>,
    formats: [IDWriteTextFormat; 3],
    caps: bool,
}

impl Osd {
    pub fn new(owner: HWND) -> Result<Self> {
        // SAFETY: The UI thread owns these windows and COM drawing resources.
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                lpszClassName: w!("WinCaps.OSD"),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(Error::from_thread());
            }
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOPMOST
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT,
                class.lpszClassName,
                w!("WinCaps status"),
                WS_POPUP,
                0,
                0,
                CARD_SIZE as i32,
                CARD_SIZE as i32,
                Some(owner),
                None,
                Some(instance.into()),
                None,
            )?;
            let result = (|| -> Result<Self> {
                SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)?;
                DwmSetWindowAttribute(
                    window,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    &DWMSBT_TRANSIENTWINDOW as *const _ as _,
                    size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
                )?;
                DwmSetWindowAttribute(
                    window,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    &DWMWCP_ROUND as *const _ as _,
                    size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
                )?;
                DwmExtendFrameIntoClientArea(
                    window,
                    &MARGINS {
                        cxLeftWidth: -1,
                        cxRightWidth: -1,
                        cyTopHeight: -1,
                        cyBottomHeight: -1,
                    },
                )?;
                let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
                let text_format = |size, weight| -> Result<IDWriteTextFormat> {
                    let format = write.CreateTextFormat(
                        w!("Segoe UI"),
                        None,
                        weight,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size,
                        w!("en-US"),
                    )?;
                    format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                    format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    Ok(format)
                };
                Ok(Self {
                    window,
                    target: None,
                    formats: [
                        text_format(40.0, DWRITE_FONT_WEIGHT_MEDIUM)?,
                        text_format(12.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                        text_format(11.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                    ],
                    caps: false,
                })
            })();
            if result.is_err() {
                let _ = DestroyWindow(window);
            }
            result
        }
    }

    pub fn show(&mut self, caps: bool) -> Result<()> {
        self.caps = caps;
        // SAFETY: The primary monitor info and the owned window remain valid during positioning.
        unsafe {
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(
                MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY),
                &mut monitor,
            )
            .ok()?;
            let work = monitor.rcWork;
            self.cloak(true)?;
            // Move to the primary monitor before reading its window DPI.
            SetWindowPos(
                self.window,
                None,
                work.left,
                work.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
            let dpi = GetDpiForWindow(self.window);
            let size = (CARD_SIZE * dpi / 96) as i32;
            SetWindowPos(
                self.window,
                Some(HWND_TOPMOST),
                work.left + (work.right - work.left - size) / 2,
                work.bottom - size - (24 * dpi / 96) as i32,
                size,
                size,
                SWP_NOACTIVATE,
            )?;
            let _ = ShowWindow(self.window, SW_SHOWNOACTIVATE);
            let _ = SendMessageW(
                self.window,
                WM_NCACTIVATE,
                Some(WPARAM(1)),
                Some(LPARAM(-1)),
            );
            // Prepare the composed frame before exposing the window.
            if let Err(error) = self.draw().and_then(|_| DwmFlush()) {
                self.hide();
                return Err(error);
            }
            self.cloak(false)?;
            SetWindowLongPtrW(self.window, GWLP_USERDATA, GetTickCount() as isize);
            if SetTimer(Some(self.window), 1, DISPLAY_MS, None) == 0 {
                self.hide();
            }
        }
        Ok(())
    }

    pub fn draw(&mut self) -> Result<()> {
        // SAFETY: The window is owned by this UI thread.
        if !unsafe { IsWindowVisible(self.window) }.as_bool() {
            return Ok(());
        }
        let mut retry = true;
        loop {
            let result = self.draw_once();
            if result
                .as_ref()
                .is_err_and(|error| error.code() == D2DERR_RECREATE_TARGET)
            {
                self.target = None;
                if retry {
                    retry = false;
                    continue;
                }
            }
            return result;
        }
    }

    fn draw_once(&mut self) -> Result<()> {
        // SAFETY: Drawing occurs only on the UI thread using this window's render target.
        unsafe {
            if self.target.is_none() {
                self.target = Some(create_target(self.window)?);
            }
            let target = self.target.as_ref().unwrap();
            let mut client = RECT::default();
            GetClientRect(self.window, &mut client)?;
            let size = D2D_SIZE_U {
                width: client.right as u32,
                height: client.bottom as u32,
            };
            let current = target.GetPixelSize();
            if current.width != size.width || current.height != size.height {
                target.Resize(&size)?;
            }
            let dpi = GetDpiForWindow(self.window) as f32;
            target.SetDpi(dpi, dpi);
            let mut light: u32 = 1;
            let mut bytes = size_of::<u32>() as u32;
            let _ = RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut light as *mut _ as _),
                Some(&mut bytes),
            );
            let dark = BOOL::from(light == 0);
            let _ = DwmSetWindowAttribute(
                self.window,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const _ as _,
                size_of::<BOOL>() as u32,
            );
            let color = if light == 0 { 0.95 } else { 0.12 };
            let mut contrast = HIGHCONTRASTW {
                cbSize: size_of::<HIGHCONTRASTW>() as u32,
                ..Default::default()
            };
            let _ = SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                Some(&mut contrast as *mut _ as _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
            );
            let high_contrast = contrast.dwFlags.contains(HCF_HIGHCONTRASTON);
            let brush = target.CreateSolidColorBrush(
                &if high_contrast {
                    system_color(COLOR_WINDOWTEXT)
                } else {
                    D2D1_COLOR_F {
                        r: color,
                        g: color,
                        b: color,
                        a: 1.0,
                    }
                },
                None,
            )?;
            target.BeginDraw();
            target.Clear(Some(&if high_contrast {
                system_color(COLOR_WINDOW)
            } else {
                D2D1_COLOR_F::default()
            }));
            let lines = [
                (if self.caps { w!("A") } else { w!("a") }, 8.0, 64.0),
                (w!("Caps Lock"), 66.0, 85.0),
                (if self.caps { w!("On") } else { w!("Off") }, 85.0, 103.0),
            ];
            for (index, (text, top, bottom)) in lines.into_iter().enumerate() {
                brush.SetOpacity(if index == 2 && !high_contrast {
                    0.65
                } else {
                    1.0
                });
                target.DrawText(
                    text.as_wide(),
                    &self.formats[index],
                    &D2D_RECT_F {
                        left: 12.0,
                        top,
                        right: CARD_SIZE as f32 - 12.0,
                        bottom,
                    },
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            target.EndDraw(None, None)
        }
    }

    fn cloak(&self, enabled: bool) -> Result<()> {
        let enabled = BOOL::from(enabled);
        // SAFETY: The attribute receives a BOOL for this owned window.
        unsafe {
            DwmSetWindowAttribute(
                self.window,
                DWMWA_CLOAK,
                &enabled as *const _ as _,
                size_of::<BOOL>() as u32,
            )
        }
    }

    pub fn hide(&self) {
        // SAFETY: The window is owned by this UI thread.
        unsafe {
            let _ = KillTimer(Some(self.window), 1);
            let _ = ShowWindow(self.window, SW_HIDE);
        }
    }
}

impl Drop for Osd {
    fn drop(&mut self) {
        // SAFETY: This owner destroys its window once, on the creating thread.
        unsafe {
            let _ = DestroyWindow(self.window);
        }
    }
}

fn system_color(index: SYS_COLOR_INDEX) -> D2D1_COLOR_F {
    // SAFETY: The caller supplies a system palette index.
    let color = unsafe { GetSysColor(index) };
    D2D1_COLOR_F {
        r: (color & 255) as f32 / 255.0,
        g: ((color >> 8) & 255) as f32 / 255.0,
        b: ((color >> 16) & 255) as f32 / 255.0,
        a: 1.0,
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Paint validation and timer handling use the window supplied by Windows.
    unsafe {
        match message {
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                BeginPaint(window, &mut paint);
                let _ = EndPaint(window, &paint);
                if let Ok(owner) = GetWindow(window, GW_OWNER) {
                    let _ = PostMessageW(Some(owner), REDRAW, WPARAM(0), LPARAM(0));
                }
                LRESULT(0)
            }
            WM_TIMER | WM_DPICHANGED | WM_DISPLAYCHANGE => {
                if message == WM_TIMER
                    && GetTickCount().wrapping_sub(GetWindowLongPtrW(window, GWLP_USERDATA) as u32)
                        < DISPLAY_MS
                {
                    return LRESULT(0);
                }
                let _ = KillTimer(Some(window), 1);
                let _ = ShowWindow(window, SW_HIDE);
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            // Keep Acrylic's active appearance without activating the input window.
            WM_NCACTIVATE => DefWindowProcW(window, message, WPARAM(1), LPARAM(-1)),
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}

fn create_target(window: HWND) -> Result<ID2D1HwndRenderTarget> {
    // SAFETY: The caller owns the window and uses the target on the UI thread.
    unsafe {
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        factory.CreateHwndRenderTarget(
            &D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                ..Default::default()
            },
            &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd: window,
                pixelSize: D2D_SIZE_U {
                    width: CARD_SIZE,
                    height: CARD_SIZE,
                },
                ..Default::default()
            },
        )
    }
}
