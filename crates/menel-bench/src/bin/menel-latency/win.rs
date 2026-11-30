//! Thin Win32 wrappers: DPI, timing, window queries, key injection and GDI screen capture.

use std::ffi::c_void;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, ClientToScreen, CreateCompatibleDC,
    CreateDIBSection, DEVMODEW, DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplaySettingsW,
    GdiFlush, GetDC, GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MONITORINFOEXW, MonitorFromWindow, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY, VK_BACK,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetClientRect, GetForegroundWindow, GetWindowTextW,
};
use windows::core::PCWSTR;

/// Opts the process into per-monitor DPI awareness so rectangles and captures use physical
/// pixels.
pub fn init_dpi() -> Result<(), String> {
    // SAFETY: plain call with a constant context value; no pointers involved.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }
        .map_err(|e| format!("SetProcessDpiAwarenessContext failed: {e}"))
}

/// Current `QueryPerformanceCounter` value.
pub fn qpc() -> i64 {
    let mut v = 0i64;
    // SAFETY: `v` is a valid writable i64 for the duration of the call.
    let _ = unsafe { QueryPerformanceCounter(&mut v) };
    v
}

/// `QueryPerformanceCounter` ticks per second.
pub fn qpf() -> i64 {
    let mut v = 1i64;
    // SAFETY: `v` is a valid writable i64 for the duration of the call.
    let _ = unsafe { QueryPerformanceFrequency(&mut v) };
    v.max(1)
}

/// Milliseconds between two QPC readings.
pub fn ticks_to_ms(t0: i64, t1: i64, freq: i64) -> f64 {
    (t1 - t0) as f64 / freq as f64 * 1000.0
}

/// The current foreground window (null handle when none).
pub fn foreground() -> HWND {
    // SAFETY: no arguments; returns a handle value.
    unsafe { GetForegroundWindow() }
}

/// Window title text.
pub fn window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: `buf` is a valid writable slice; the API writes at most `buf.len()` units.
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..usize::try_from(n).unwrap_or(0)])
}

/// Window class name.
pub fn window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: `buf` is a valid writable slice; the API writes at most `buf.len()` units.
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..usize::try_from(n).unwrap_or(0)])
}

/// Client area in screen coordinates: `(x, y, width, height)`.
pub fn client_rect(hwnd: HWND) -> Result<(i32, i32, usize, usize), String> {
    let mut rc = RECT::default();
    let mut origin = POINT { x: 0, y: 0 };
    // SAFETY: `rc` and `origin` are valid writable structs; `hwnd` is a window handle.
    unsafe {
        GetClientRect(hwnd, &mut rc).map_err(|e| format!("GetClientRect failed: {e}"))?;
        if !ClientToScreen(hwnd, &mut origin).as_bool() {
            return Err("ClientToScreen failed".into());
        }
    }
    let w = usize::try_from(rc.right - rc.left).unwrap_or(0);
    let h = usize::try_from(rc.bottom - rc.top).unwrap_or(0);
    if w == 0 || h == 0 {
        return Err("target window has an empty client area (minimized?)".into());
    }
    Ok((origin.x, origin.y, w, h))
}

/// Refresh rate in Hz of the monitor holding `hwnd` (0 when unknown).
pub fn monitor_hz(hwnd: HWND) -> u32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `info` is a MONITORINFOEXW with cbSize set; the pointer cast to MONITORINFO is the
    // documented way to pass the extended structure.
    let ok = unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(mon, std::ptr::from_mut(&mut info).cast::<MONITORINFO>()).as_bool()
    };
    if !ok {
        return 0;
    }
    let mut mode = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: `szDevice` is a NUL-terminated device name; `mode` is a valid DEVMODEW with
    // dmSize set.
    let got = unsafe {
        EnumDisplaySettingsW(
            PCWSTR(info.szDevice.as_ptr()),
            windows::Win32::Graphics::Gdi::ENUM_CURRENT_SETTINGS,
            &mut mode,
        )
        .as_bool()
    };
    if got { mode.dmDisplayFrequency } else { 0 }
}

fn key_input(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send(inputs: &[INPUT]) -> Result<(), String> {
    // SAFETY: `inputs` is a valid slice of INPUT structs and the size argument matches.
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        Ok(())
    } else {
        Err(format!(
            "SendInput injected {sent} of {} events",
            inputs.len()
        ))
    }
}

/// Injects a Unicode character (key down + key up).
pub fn send_char(c: u16) -> Result<(), String> {
    send(&[
        key_input(VIRTUAL_KEY(0), c, KEYEVENTF_UNICODE),
        key_input(VIRTUAL_KEY(0), c, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
    ])
}

/// Injects Backspace (key down + key up).
pub fn send_backspace() -> Result<(), String> {
    send(&[
        key_input(VK_BACK, 0, KEYBD_EVENT_FLAGS(0)),
        key_input(VK_BACK, 0, KEYEVENTF_KEYUP),
    ])
}

/// Screen-rectangle grabber owning its DCs and DIB section; reused for every capture.
pub struct Capture {
    screen: HDC,
    mem: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *const u8,
    x: i32,
    y: i32,
    w: usize,
    h: usize,
}

impl Capture {
    /// Creates a grabber for the screen rectangle at `(x, y)` of `w` x `h` pixels.
    pub fn new(x: i32, y: i32, w: usize, h: usize) -> Result<Self, String> {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: standard GDI setup; every object created here is released on the error paths
        // below or in `Drop`. `bits` receives a pointer owned by the DIB section.
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err("GetDC failed".into());
            }
            let mem = CreateCompatibleDC(Some(screen));
            if mem.is_invalid() {
                ReleaseDC(None, screen);
                return Err("CreateCompatibleDC failed".into());
            }
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bmp = match CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) if !bits.is_null() => b,
                other => {
                    let _ = DeleteDC(mem);
                    ReleaseDC(None, screen);
                    return Err(format!("CreateDIBSection failed: {:?}", other.err()));
                }
            };
            let old = SelectObject(mem, bmp.into());
            Ok(Self {
                screen,
                mem,
                bmp,
                old,
                bits: bits.cast::<u8>(),
                x,
                y,
                w,
                h,
            })
        }
    }

    /// Row stride in bytes of [`Capture::pixels`].
    pub fn stride(&self) -> usize {
        self.w * 4
    }

    /// Copies the screen rectangle into the DIB section.
    pub fn grab(&mut self) -> Result<(), String> {
        // SAFETY: both DCs are valid and owned by `self`; the destination bitmap is selected
        // into `mem` and is `w` x `h`.
        unsafe {
            BitBlt(
                self.mem,
                0,
                0,
                self.w as i32,
                self.h as i32,
                Some(self.screen),
                self.x,
                self.y,
                SRCCOPY,
            )
            .map_err(|e| format!("BitBlt failed: {e}"))?;
            let _ = GdiFlush();
        }
        Ok(())
    }

    /// BGRA pixels of the last grab (top-down, `stride()` bytes per row).
    pub fn pixels(&self) -> &[u8] {
        // SAFETY: `bits` points to the `w * h * 4` byte DIB section memory that lives as long as
        // `self`; the returned slice borrows `self`, and `grab` needs `&mut self`.
        unsafe { std::slice::from_raw_parts(self.bits, self.w * self.h * 4) }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: releases exactly the objects created in `new`, restoring the original bitmap
        // before deleting ours.
        unsafe {
            SelectObject(self.mem, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.mem);
            ReleaseDC(None, self.screen);
        }
    }
}
