//! Thin wrappers around the Win32 calls the overlay needs: global cursor state,
//! screen capture and a single-instance guard.

use std::ffi::c_void;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, POINT};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId, HWND_TOPMOST, IsWindow, SM_CXSMICON,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetLayeredWindowAttributes, SetWindowPos,
};

/// Cursor position in physical virtual-desktop pixels.
pub fn cursor_pos() -> Option<(i32, i32)> {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: `p` is a valid, writable POINT for the duration of the call.
    let ok = unsafe { GetCursorPos(&mut p) };
    (ok != 0).then_some((p.x, p.y))
}

/// Whether the primary mouse button is currently held, system-wide.
pub fn left_button_down() -> bool {
    // SAFETY: GetAsyncKeyState has no preconditions.
    let state = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) };
    (state as u16 & 0x8000) != 0
}

/// Capture a rectangle of the desktop (physical virtual-desktop pixels) as
/// tightly packed, opaque RGBA rows. Includes layered windows such as our own
/// overlay, so the ink is part of the picture.
pub fn capture_screen(x: i32, y: i32, width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("empty capture area".into());
    }
    let (w, h) = (width as i32, height as i32);
    let mut pixels = vec![0u8; width as usize * height as usize * 4];

    // SAFETY: every handle is checked before use and released on all paths
    // below; `pixels` is exactly `width * height * 4` bytes, which is what
    // GetDIBits writes for a 32-bit top-down bitmap of this size.
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return Err("could not access the screen".into());
        }
        let mem = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let mut result = Err("screen capture failed".to_string());
        if !mem.is_null() && !bitmap.is_null() {
            let previous = SelectObject(mem, bitmap);
            let copied = BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT);
            // The bitmap must not be selected into a DC while GetDIBits reads it.
            SelectObject(mem, previous);
            if copied != 0 {
                let mut info: BITMAPINFO = std::mem::zeroed();
                info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                info.bmiHeader.biWidth = w;
                info.bmiHeader.biHeight = -h; // negative: top-down rows
                info.bmiHeader.biPlanes = 1;
                info.bmiHeader.biBitCount = 32;
                info.bmiHeader.biCompression = BI_RGB;
                let lines =
                    GetDIBits(mem, bitmap, 0, height, pixels.as_mut_ptr() as *mut c_void, &mut info, DIB_RGB_COLORS);
                if lines == h {
                    result = Ok(());
                }
            }
        }
        if !bitmap.is_null() {
            DeleteObject(bitmap);
        }
        if !mem.is_null() {
            DeleteDC(mem);
        }
        ReleaseDC(std::ptr::null_mut(), screen);
        result?;
    }

    // GDI hands back BGRX; convert to opaque RGBA.
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
        px[3] = 255;
    }
    Ok(pixels)
}

/// Holds a named mutex for as long as this process should be the only instance.
pub struct SingleInstance(HANDLE);

impl SingleInstance {
    /// Returns `None` if another instance already holds the lock.
    pub fn acquire(name: &str) -> Option<Self> {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is a valid NUL-terminated UTF-16 string that outlives the call.
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
        if handle.is_null() {
            // Could not create the mutex at all; do not block startup over it.
            return Some(Self(handle));
        }
        // SAFETY: GetLastError has no preconditions.
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            // SAFETY: `handle` is a valid handle we own.
            unsafe { CloseHandle(handle) };
            return None;
        }
        Some(Self(handle))
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the handle was returned by CreateMutexW and is closed exactly once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// Windows 11 rounds a window's corners and outlines it. On a full-display
/// overlay that shows up as a faint frame around the screen, so switch both off.
/// Older Windows versions ignore these attributes.
pub fn square_borderless(hwnd: isize) {
    let set = |attribute: u32, value: u32| unsafe {
        DwmSetWindowAttribute(hwnd as _, attribute, (&raw const value).cast(), size_of::<u32>() as u32);
    };
    set(DWMWA_WINDOW_CORNER_PREFERENCE as u32, DWMWCP_DONOTROUND as u32);
    set(DWMWA_BORDER_COLOR as u32, DWMWA_COLOR_NONE);
}

/// A window that has just become click-through is a "layered" window, and
/// Windows does not draw one until its layer attributes have been set. Setting
/// them to nothing keeps the per-pixel transparency of the rendered frame.
pub fn show_layered(hwnd: isize) {
    unsafe {
        SetLayeredWindowAttributes(hwnd as _, 0, 0, 0);
    }
}

/// The edge length, in pixels, of the icons Windows shows in the notification area.
pub fn small_icon_size() -> u32 {
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
    if size > 0 { size as u32 } else { 16 }
}

/// Keep the overlay above every other window, including other always-on-top
/// ones, until it is destroyed.
///
/// Always-on-top windows are stacked among themselves in the order they were
/// last raised. A borderless game, a replay client or a video player that
/// raises itself would end up covering an overlay that never takes focus, so
/// the overlay goes back to the top whenever another app comes to the front,
/// and every couple of seconds for apps that raise themselves later.
pub fn keep_on_top(hwnd: isize) {
    const TICK: std::time::Duration = std::time::Duration::from_millis(250);
    const TICKS_BETWEEN_CHECKS: u32 = 8;
    let watcher = move || {
        let own_process = unsafe { GetCurrentProcessId() };
        let mut last_foreground = 0isize;
        let mut ticks = 0u32;
        while unsafe { IsWindow(hwnd as _) } != 0 {
            std::thread::sleep(TICK);
            ticks = ticks.wrapping_add(1);
            let foreground = unsafe { GetForegroundWindow() };
            let changed = foreground as isize != last_foreground;
            last_foreground = foreground as isize;
            let mut process = 0;
            unsafe { GetWindowThreadProcessId(foreground, &mut process) };
            if process == own_process {
                // The overlay itself or its tray menu is in front; a menu must stay above the overlay.
                continue;
            }
            if changed || ticks.is_multiple_of(TICKS_BETWEEN_CHECKS) {
                raise_to_top(hwnd);
            }
        }
    };
    // Without the thread the overlay is still always-on-top, just not self-healing.
    let _ = std::thread::Builder::new().name("exopen-topmost".into()).spawn(watcher);
}

/// Put the window at the top of the always-on-top stack without activating it.
fn raise_to_top(hwnd: isize) {
    unsafe {
        SetWindowPos(hwnd as _, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}
