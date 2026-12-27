use crate::{
    image::{self, Img},
    ui::{color, rect_f, Ink},
};
use std::cell::RefCell;
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Dxgi::Common::*,
        },
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};
struct Pinned {
    h: HWND,
    ink: Ink,
    i: Img,
    z: f32,
    x: i32,
    y: i32,
}
thread_local! { static F: RefCell<Option<Pinned>> = const { RefCell::new(None) }; }
fn with_state<T>(f: impl FnOnce(&mut Pinned) -> T) -> Option<T> {
    F.with(|e| e.try_borrow_mut().ok().and_then(|mut e| e.as_mut().map(f)))
}
impl Pinned {
    unsafe fn paint(&self) {
        let (w, a) = (self.i.w as f32 * self.z + 4., self.i.h as f32 * self.z + 4.);
        let i = &self.i;
        let _ = self.ink.paint(self.h, self.x, self.y, w, a, 1., |g| {
            let m = g.CreateBitmap(
                D2D_SIZE_U { width: i.w, height: i.h },
                Some(i.v.as_ptr() as _),
                i.w * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.,
                    dpiY: 96.,
                },
            )?;
            g.DrawBitmap(&m, Some(&rect_f(2., 2., w - 4., a - 4.)), 1., D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            let b = g.CreateSolidColorBrush(&color(0xFFFF5A50), None)?;
            g.DrawRectangle(&rect_f(1., 1., w - 2., a - 2.), &b, 2., None);
            Ok(())
        });
    }
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_LBUTTONDOWN => {
            let _ = SetForegroundWindow(h);
            let _ = ReleaseCapture();
            SendMessageW(h, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(l));
        }
        WM_NCLBUTTONDBLCLK | WM_LBUTTONDBLCLK | WM_RBUTTONUP | WM_CLOSE => PostQuitMessage(0),
        WM_KEYDOWN if w.0 == 27 => PostQuitMessage(0),
        WM_KEYDOWN if w.0 == 0x43 && GetKeyState(0x11) < 0 => {
            with_state(|e| crate::snip::image_to_clipboard(h, &e.i));
        }
        WM_MOVE => {
            with_state(|e| {
                e.x = (l.0 & 0xffff) as i16 as i32;
                e.y = (l.0 >> 16) as i16 as i32;
            });
        }
        WM_MOUSEWHEEL => {
            with_state(|e| {
                let n = (e.z * if (w.0 >> 16) as i16 > 0 { 1.1 } else { 0.909 }).clamp(0.2, 4.);
                if e.i.w as f32 * n < 40. || e.i.w as f32 * n > 6000. || e.i.h as f32 * n > 6000. {
                    return;
                }
                let (px, py) = ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16) as i16 as i32);
                let k = n / e.z;
                e.x = px - ((px - e.x) as f32 * k) as i32;
                e.y = py - ((py - e.y) as f32 * k) as i32;
                e.z = n;
                e.paint()
            });
        }
        WM_SETCURSOR => {
            let _ = SetCursor(LoadCursorW(None, IDC_SIZEALL).ok());
            return LRESULT(1);
        }
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}
pub unsafe fn run() -> Result<()> {
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    let a: Vec<String> = std::env::args().skip(2).collect();
    let [path, x, y] = a.as_slice() else { return Ok(()) };
    let i = image::open_file(path, 20000, 20000)?.0;
    if std::path::Path::new(path).file_name().is_some_and(|n| n.to_string_lossy().starts_with("pin-")) {
        let _ = std::fs::remove_file(path);
    }
    let n: HINSTANCE = GetModuleHandleW(None)?.into();
    RegisterClassW(&WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(proc), hInstance: n, lpszClassName: w!("SnipeekPin"), ..Default::default() });
    let h = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
        w!("SnipeekPin"),
        w!("Snipeek pin"),
        WS_POPUP,
        0,
        0,
        10,
        10,
        None,
        None,
        Some(n),
        None,
    )?;
    F.with(|e| *e.borrow_mut() = Some(Pinned { h, ink: Ink::new().unwrap(), i, z: 1., x: x.parse().unwrap_or(100) - 2, y: y.parse().unwrap_or(100) - 2 }));
    with_state(|e| e.paint());
    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    let mut m = MSG::default();
    while GetMessageW(&mut m, None, 0, 0).as_bool() {
        DispatchMessageW(&m);
    }
    let e = F.with(|e| e.borrow_mut().take());
    drop(e);
    std::process::exit(0)
}
