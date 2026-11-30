//! Self-test target: the probe's own window on a dedicated thread with its own message loop.

use std::cell::RefCell;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateFontW, DEFAULT_CHARSET, DEFAULT_QUALITY, DeleteDC, DeleteObject, EndPaint, FF_DONTCARE,
    FIXED_PITCH, FW_NORMAL, FillRect, GetStockObject, HBRUSH, HFONT, HGDIOBJ, InvalidateRect,
    OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY, SelectObject, SetBkMode, TRANSPARENT, TextOutW,
    WHITE_BRUSH,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DispatchMessageW,
    GetClientRect, GetMessageW, IDC_ARROW, LoadCursorW, MSG, PostMessageW, PostQuitMessage,
    RegisterClassW, SW_SHOW, SetForegroundWindow, ShowWindow, TranslateMessage, WM_CHAR, WM_CLOSE,
    WM_DESTROY, WM_ERASEBKGND, WM_PAINT, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::w;

thread_local! {
    static TEXT: RefCell<String> = const { RefCell::new(String::new()) };
    static FONT: RefCell<Option<HFONT>> = const { RefCell::new(None) };
}

/// Handle to the running self-test window.
pub struct Window {
    /// Window handle (valid until [`Window::close`]).
    pub hwnd: HWND,
    thread: JoinHandle<()>,
}

/// Raw handle moved across the channel; the receiving side only uses it for queries and
/// `PostMessageW`, both of which are thread-safe.
struct SendHwnd(HWND);
// SAFETY: an HWND is an opaque identifier; cross-thread use is limited to thread-safe calls.
unsafe impl Send for SendHwnd {}

/// Creates, shows and tries to foreground the window; returns once it exists.
pub fn open() -> Result<Window, String> {
    let (tx, rx) = mpsc::channel::<Result<SendHwnd, String>>();
    let thread = thread::spawn(move || run_window(tx));
    match rx.recv() {
        Ok(Ok(h)) => Ok(Window { hwnd: h.0, thread }),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(e)
        }
        Err(_) => Err("self-test window thread ended unexpectedly".into()),
    }
}

impl Window {
    /// Asks the window to close and waits for its thread.
    pub fn close(self) {
        // SAFETY: posting a message to a window handle is thread-safe; failure only means the
        // window is already gone.
        let _ = unsafe { PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        let _ = self.thread.join();
    }
}

fn run_window(tx: mpsc::Sender<Result<SendHwnd, String>>) {
    // SAFETY: standard window-class registration, creation and message loop on one thread; all
    // pointers passed are valid for the duration of each call.
    unsafe {
        let hinst = match GetModuleHandleW(None) {
            Ok(h) => h,
            Err(e) => {
                let _ = tx.send(Err(format!("GetModuleHandleW failed: {e}")));
                return;
            }
        };
        let class = w!("MenelLatencySelfTest");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = match CreateWindowExW(
            Default::default(),
            class,
            w!("menel-latency self-test"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            640,
            240,
            None,
            None,
            Some(hinst.into()),
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                let _ = tx.send(Err(format!("CreateWindowExW failed: {e}")));
                return;
            }
        };
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        let _ = tx.send(Ok(SendHwnd(hwnd)));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn paint(hwnd: HWND) {
    // SAFETY: BeginPaint/EndPaint pair on a valid window; all GDI objects created here are
    // deleted before returning (the font is owned by the thread-local until WM_DESTROY).
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        // Double-buffered so the screen never shows an intermediate erased frame.
        let mem = CreateCompatibleDC(Some(hdc));
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old = SelectObject(mem, bmp.into());
        FillRect(mem, &rc, HBRUSH(GetStockObject(WHITE_BRUSH).0));
        let font = FONT.with(|f| {
            *f.borrow_mut().get_or_insert_with(|| {
                CreateFontW(
                    96,
                    0,
                    0,
                    0,
                    FW_NORMAL.0 as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    DEFAULT_QUALITY,
                    (FIXED_PITCH.0 | FF_DONTCARE.0) as u32,
                    w!("Consolas"),
                )
            })
        });
        let old_font = SelectObject(mem, HGDIOBJ(font.0));
        SetBkMode(mem, TRANSPARENT);
        TEXT.with(|t| {
            let wide: Vec<u16> = t.borrow().encode_utf16().collect();
            let _ = TextOutW(mem, 20, 20, &wide);
        });
        SelectObject(mem, old_font);
        let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        let _ = EndPaint(hwnd, &ps);
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CHAR => {
            TEXT.with(|t| {
                let mut t = t.borrow_mut();
                match char::from_u32(wparam.0 as u32) {
                    Some('\u{8}') => {
                        t.pop();
                    }
                    Some(c) if !c.is_control() => t.push(c),
                    _ => {}
                }
            });
            // SAFETY: valid window handle on its own thread.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            FONT.with(|f| {
                if let Some(font) = f.borrow_mut().take() {
                    // SAFETY: the font was created by this thread and is no longer selected.
                    let _ = unsafe { DeleteObject(HGDIOBJ(font.0)) };
                }
            });
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: forwards unhandled messages with the original arguments.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
