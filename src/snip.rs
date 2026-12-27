use crate::{
    config::data_path,
    i18n::{t as tr, tf},
    image::{self, Img},
    pii::{self, Word},
    ui::{color, copy_text, rect_f, to_front, Ink},
};
use std::cell::RefCell;
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dwm::*,
            Dxgi::Common::*,
            Gdi::*,
        },
        System::{Com::*, DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*, SystemInformation::GetLocalTime},
        UI::{Controls::Dialogs::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
};
use windows_numerics::Vector2;
const M_OCR: u32 = WM_APP + 1;
const M_PII: u32 = WM_APP + 2;

/// Icon, text shown on the button, text shown as a hint, keyboard shortcut.
const BUTTONS: [(&str, &str, &str, &str); 15] = [
    ("\u{E8D2}", "copy_text", "", ""),
    ("\u{E792}", "", "save_as", ""),
    ("\u{E74E}", "save", "", ""),
    ("\u{E72A}", "", "arrow", "A"),
    ("\u{E739}", "", "box", "B"),
    ("\u{E7E6}", "", "highlight", "H"),
    ("\u{E70F}", "", "type", "T"),
    ("\u{F146}", "", "steps", "N"),
    ("\u{ED1A}", "", "cover", "X"),
    ("\u{E72E}", "", "redact", "D"),
    ("", "", "color", "1-5"),
    ("\u{E7A7}", "", "undo", "Ctrl+Z"),
    ("\u{E718}", "", "pin", "P"),
    ("\u{E711}", "", "close", "Esc"),
    ("\u{E8BD}", "ask", "", ""),
];
/// Set while the "save as" dialog is open, so losing focus to it does not close the snip.
static MODAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const ARROW: usize = 4;
const BOX: usize = 5;
const HIGHLIGHT: usize = 6;
const TYPE: usize = 7;
const STEP: usize = 8;
const REDACT: usize = 9;
const PALETTE: [u32; 5] = [0xFFFF3B30, 0xFFFFCC00, 0xFF34C759, 0xFF0A84FF, 0xFFFFFFFF];
struct Undo {
    r: RECT,
    v: Vec<u8>,
    step: u32,
}
struct Snip {
    h: HWND,
    bar: HWND,
    loupe: HWND,
    ink: Ink,
    dpi: f32,
    x: i32,
    y: i32,
    w: i32,
    a: i32,
    bright: HDC,
    dim: HDC,
    pix: *mut u8,
    dark: *const u8,
    windows_at: Vec<RECT>,
    press: Option<(i32, i32)>,
    drag: Option<(u8, i32, i32, RECT)>,
    sel: RECT,
    ready: bool,
    hover: usize,
    status: String,
    zones: Vec<f32>,
    tool: usize,
    tone: usize,
    step: u32,
    stroke: Option<(i32, i32)>,
    typing: Option<(i32, i32, String)>,
    undo: Vec<Undo>,
    mouse: (i32, i32),
    closing: bool,
    /// Name of the assistant, when the person turned it on.
    assistant: Option<&'static str>,
}
thread_local! { static R: RefCell<Option<Snip>> = const { RefCell::new(None) }; }
fn with_state<T>(f: impl FnOnce(&mut Snip) -> T) -> Option<T> {
    R.with(|e| e.try_borrow_mut().ok().and_then(|mut e| e.as_mut().map(f)))
}
unsafe fn canvas(w: i32, h: i32) -> Result<(HDC, *mut u8)> {
    let d = CreateCompatibleDC(None);
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
        ..Default::default()
    };
    let mut p = std::ptr::null_mut();
    let b = CreateDIBSection(Some(d), &bi, DIB_RGB_COLORS, &mut p, None, 0)?;
    SelectObject(d, b.into());
    Ok((d, p as _))
}
/// File name for a new screenshot.
unsafe fn stamp() -> String {
    let n = GetLocalTime();
    format!("Snipeek {:04}-{:02}-{:02} {:02}.{:02}.{:02}", n.wYear, n.wMonth, n.wDay, n.wHour, n.wMinute, n.wSecond)
}
unsafe extern "system" fn enum_window(h: HWND, l: LPARAM) -> BOOL {
    let v = &mut *(l.0 as *mut Vec<RECT>);
    let mut cloaked = 0u32;
    let mut r = RECT::default();
    let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
    if IsWindowVisible(h).as_bool()
        && !IsIconic(h).as_bool()
        && cloaked == 0
        && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 == 0
        && DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, 16).is_ok()
        && r.right - r.left > 40
        && r.bottom - r.top > 30
    {
        v.push(r)
    }
    TRUE
}
fn contains_pt(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}
fn clip_rect(a: RECT, w: i32, h: i32) -> RECT {
    RECT { left: a.left.clamp(0, w), top: a.top.clamp(0, h), right: a.right.clamp(0, w), bottom: a.bottom.clamp(0, h) }
}

fn grip(r: &RECT, x: i32, y: i32, m: i32) -> u8 {
    if x < r.left - m || x > r.right + m || y < r.top - m || y > r.bottom + m {
        return 0;
    }
    let near = |a: i32, b: i32| (a - b).abs() <= m;
    let mut k = 0;
    if near(x, r.left) {
        k |= 1
    } else if near(x, r.right) {
        k |= 2
    }
    if near(y, r.top) {
        k |= 4
    } else if near(y, r.bottom) {
        k |= 8
    }
    if k == 0 {
        16
    } else {
        k
    }
}
fn resize(k: u8, r: &RECT, dx: i32, dy: i32, w: i32, h: i32) -> RECT {
    if k == 16 {
        let dx = dx.clamp(-r.left, w - r.right);
        let dy = dy.clamp(-r.top, h - r.bottom);
        return RECT { left: r.left + dx, top: r.top + dy, right: r.right + dx, bottom: r.bottom + dy };
    }
    let mut n = *r;
    if k & 1 > 0 {
        n.left += dx
    }
    if k & 2 > 0 {
        n.right += dx
    }
    if k & 4 > 0 {
        n.top += dy
    }
    if k & 8 > 0 {
        n.bottom += dy
    }
    if n.left > n.right {
        std::mem::swap(&mut n.left, &mut n.right)
    }
    if n.top > n.bottom {
        std::mem::swap(&mut n.top, &mut n.bottom)
    }
    if n.right - n.left < 6 {
        n.right = n.left + 6
    }
    if n.bottom - n.top < 6 {
        n.bottom = n.top + 6
    }
    clip_rect(n, w, h)
}

pub fn cover(v: &mut [u8], w: i32, r: &RECT) {
    for y in r.top..r.bottom {
        for x in r.left..r.right {
            let o = ((y * w + x) * 4) as usize;
            v[o..o + 4].copy_from_slice(&[0x36, 0x2C, 0x2A, 255])
        }
    }
}

pub fn marker(v: &mut [u8], w: i32, r: &RECT, c: u32) {
    let t = [c & 255, c >> 8 & 255, c >> 16 & 255];
    let (mut lum, mut n) = (0u64, 0u64);
    for y in r.top..r.bottom {
        for x in r.left..r.right {
            let o = ((y * w + x) * 4) as usize;
            lum += (v[o] as u64 + v[o + 1] as u64 * 5 + v[o + 2] as u64 * 2) / 8;
            n += 1
        }
    }
    let dark = n > 0 && lum / n < 110;
    for y in r.top..r.bottom {
        for x in r.left..r.right {
            let o = ((y * w + x) * 4) as usize;
            for k in 0..3 {
                let p = v[o + k] as u32;
                v[o + k] = if dark { (p * 65 + t[k] * 35) / 100 } else { p * (t[k] + 40).min(255) / 255 } as u8
            }
        }
    }
}
pub fn crop(v: &[u8], w: i32, r: &RECT) -> Img {
    let (rw, rh) = ((r.right - r.left) as usize, (r.bottom - r.top) as usize);
    let mut o = Vec::with_capacity(rw * rh * 4);
    for y in 0..rh {
        let i = ((r.top as usize + y) * w as usize + r.left as usize) * 4;
        o.extend_from_slice(&v[i..i + rw * 4])
    }
    o.chunks_exact_mut(4).for_each(|c| c[3] = 255);
    Img { w: rw as u32, h: rh as u32, v: o }
}
pub unsafe fn image_to_clipboard(h: HWND, i: &Img) -> bool {
    let n = 40 + i.v.len();
    let Ok(m) = GlobalAlloc(GMEM_MOVEABLE, n) else { return false };
    let p = GlobalLock(m) as *mut u8;
    if p.is_null() {
        return false;
    }
    *(p as *mut BITMAPINFOHEADER) = BITMAPINFOHEADER {
        biSize: 40,
        biWidth: i.w as i32,
        biHeight: i.h as i32,
        biPlanes: 1,
        biBitCount: 32,
        biSizeImage: i.v.len() as u32,
        ..Default::default()
    };
    let f = i.w as usize * 4;
    for (k, l) in i.v.chunks_exact(f).rev().enumerate() {
        std::ptr::copy_nonoverlapping(l.as_ptr(), p.add(40 + k * f), f)
    }
    let _ = GlobalUnlock(m);
    for _ in 0..20 {
        if OpenClipboard(Some(h)).is_ok() {
            let _ = EmptyClipboard();
            let ok = SetClipboardData(8, Some(HANDLE(m.0))).is_ok();
            let _ = CloseClipboard();
            return ok;
        }
        std::thread::sleep(std::time::Duration::from_millis(15))
    }
    false
}
impl Snip {
    unsafe fn pixels(&mut self) -> &mut [u8] {
        std::slice::from_raw_parts_mut(self.pix, (self.w * self.a * 4) as usize)
    }
    unsafe fn img(&mut self) -> Img {
        let (w, s) = (self.w, self.sel);
        crop(self.pixels(), w, &s)
    }
    /// The selection without drawings on top, which could make its text unreadable. It comes from the darkened copy.
    unsafe fn original(&self) -> Img {
        let v = std::slice::from_raw_parts(self.dark, (self.w * self.a * 4) as usize);
        let mut i = crop(v, self.w, &self.sel);
        i.v.chunks_exact_mut(4).for_each(|c| {
            for k in &mut c[..3] {
                *k = (*k as u32 * 255 / 115).min(255) as u8
            }
        });
        i
    }
    unsafe fn push_undo(&mut self) {
        if self.undo.len() > 25 {
            self.undo.remove(0);
        }
        let a = Undo { r: self.sel, v: self.img().v, step: self.step };
        self.undo.push(a)
    }
    unsafe fn restore(&mut self, a: &Undo) {
        let s = a.r;
        let f = ((s.right - s.left) * 4) as usize;
        for (k, l) in a.v.chunks_exact(f).enumerate() {
            std::ptr::copy_nonoverlapping(l.as_ptr(), self.pix.add((((s.top + k as i32) * self.w + s.left) * 4) as usize), f)
        }
        let _ = InvalidateRect(Some(self.h), Some(&s), false);
    }
    unsafe fn unescape(&mut self) {
        if let Some(a) = self.undo.pop() {
            self.restore(&a);
            self.undo.push(a)
        }
    }
    unsafe fn copy(&mut self) {
        let i = self.img();
        self.status = if image_to_clipboard(self.h, &i) { tr("copied") } else { tr("copy_failed") }.into();
        self.toolbar()
    }
    unsafe fn undo_last(&mut self) {
        self.typing = None;
        if let Some(a) = self.undo.pop() {
            self.restore(&a);
            self.step = a.step;
            self.copy()
        }
    }
    unsafe fn with_canvas(&mut self, f: impl FnOnce(&Ink, &ID2D1DCRenderTarget, &ID2D1SolidColorBrush) -> Result<()>) {
        let (s, c) = (self.sel, PALETTE[self.tone]);
        let _ = (|| -> Result<()> {
            let t = self.ink.factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            })?;
            t.BindDC(self.bright, &s)?;
            t.BeginDraw();
            t.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            t.SetTransform(&windows_numerics::Matrix3x2::translation(-s.left as f32, -s.top as f32));
            let q = t.CreateSolidColorBrush(&color(c), None)?;
            f(&self.ink, &t, &q)?;
            t.EndDraw(None, None)
        })();
        let _ = GdiFlush();
        let _ = InvalidateRect(Some(self.h), Some(&s), false);
    }
    unsafe fn draw_shape(&mut self, a: (i32, i32), b: (i32, i32)) {
        self.unescape();
        let s = self.sel;
        let b = (b.0.clamp(s.left, s.right - 1), b.1.clamp(s.top, s.bottom - 1));
        let r = RECT { left: a.0.min(b.0), top: a.1.min(b.1), right: a.0.max(b.0) + 1, bottom: a.1.max(b.1) + 1 };
        let (w, e, c) = (self.w, self.dpi, PALETTE[self.tone]);
        match self.tool {
            REDACT => cover(self.pixels(), w, &r),
            HIGHLIGHT => marker(self.pixels(), w, &r, if c == PALETTE[0] { PALETTE[1] } else { c }),
            BOX => self.with_canvas(|_, t, q| {
                t.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rect_f(r.left as f32 + 2., r.top as f32 + 2., (r.right - r.left - 4).max(1) as f32, (r.bottom - r.top - 4).max(1) as f32),
                        radiusX: 5. * e,
                        radiusY: 5. * e,
                    },
                    q,
                    3. * e,
                    None,
                );
                Ok(())
            }),
            _ => self.with_canvas(|_, t, q| {
                let p = |x: f32, y: f32| Vector2 { X: x, Y: y };
                let (x, y, dx, dy) = (b.0 as f32, b.1 as f32, (b.0 - a.0) as f32, (b.1 - a.1) as f32);
                let l = dx.hypot(dy).max(1.);
                let (ux, uy) = (dx / l, dy / l);
                let k = (l * 0.35).min(20. * e);
                t.DrawLine(p(a.0 as f32, a.1 as f32), p(x - ux * 2., y - uy * 2.), q, 4. * e, None);
                for g in [0.6f32, -0.6] {
                    let (c, n) = (g.cos(), g.sin());
                    t.DrawLine(p(x, y), p(x - k * (ux * c - uy * n), y - k * (uy * c + ux * n)), q, 4. * e, None)
                }
                Ok(())
            }),
        }
        let _ = InvalidateRect(Some(self.h), Some(&s), false);
    }
    unsafe fn draw_step(&mut self, x: i32, y: i32) {
        self.push_undo();
        self.step += 1;
        let (n, e, light) = (self.step.to_string(), self.dpi, matches!(self.tone, 1 | 4));
        self.with_canvas(|t, g, q| {
            let c = Vector2 { X: x as f32, Y: y as f32 };
            let o = g.CreateSolidColorBrush(&color(if light { 0xFF15161D } else { 0xFFFFFFFF }), None)?;
            g.FillEllipse(&D2D1_ELLIPSE { point: c, radiusX: 17. * e, radiusY: 17. * e }, &o);
            g.FillEllipse(&D2D1_ELLIPSE { point: c, radiusX: 14.5 * e, radiusY: 14.5 * e }, q);
            let l = t.layout(&n, 16. * e, 700, 40. * e, 24. * e, false)?;
            l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            g.DrawTextLayout(Vector2 { X: c.X - 20. * e, Y: c.Y - 12.5 * e }, &l, &o, D2D1_DRAW_TEXT_OPTIONS_NONE);
            Ok(())
        });
        self.copy()
    }

    unsafe fn draw_typing(&mut self, cursor: bool) {
        let Some((x, y, s)) = self.typing.clone() else { return };
        self.unescape();
        let (e, light, w) = (self.dpi, matches!(self.tone, 1 | 2 | 4), (self.sel.right - x).max(40) as f32);
        let s = if cursor { s + "|" } else { s };
        self.with_canvas(|t, g, q| {
            let l = t.layout(&s, 20. * e, 700, w, 2000., true)?;
            let o = g.CreateSolidColorBrush(&color(if light { 0xFF15161D } else { 0xFFFFFFFF }), None)?;
            let (x, y, d) = (x as f32, y as f32 - 14. * e, 1.5 * e);
            for (a, b) in [(-1., -1.), (0., -1.), (1., -1.), (-1., 0.), (1., 0.), (-1., 1.), (0., 1.), (1., 1.)] {
                g.DrawTextLayout(Vector2 { X: x + a * d, Y: y + b * d }, &l, &o, D2D1_DRAW_TEXT_OPTIONS_NONE)
            }
            g.DrawTextLayout(Vector2 { X: x, Y: y }, &l, q, D2D1_DRAW_TEXT_OPTIONS_NONE);
            Ok(())
        })
    }
    unsafe fn commit_typing(&mut self) {
        if self.typing.is_none() {
            return;
        }
        if self.typing.as_ref().is_some_and(|t| t.2.trim().is_empty()) {
            self.typing = None;
            if let Some(a) = self.undo.pop() {
                self.restore(&a)
            }
        } else {
            self.draw_typing(false);
            self.typing = None;
            self.copy()
        }
    }
    unsafe fn invalidate_frame(&self, r: &RECT) {
        let m = (9. * self.dpi) as i32;
        let _ = InvalidateRect(Some(self.h), Some(&RECT { left: r.left - m, top: r.top - m, right: r.right + m, bottom: r.bottom + m }), false);
    }
    unsafe fn set_sel(&mut self, r: RECT) {
        let r = clip_rect(r, self.w, self.a);
        if r == self.sel {
            return;
        }
        let v = self.sel;
        self.sel = r;
        self.invalidate_frame(&v);
        self.invalidate_frame(&r)
    }
    unsafe fn draw_loupe(&mut self, say: Option<&str>) {
        let (x, y) = self.mouse;
        if x < 0 || y < 0 || x >= self.w || y >= self.a {
            return;
        }
        const N: i32 = 13;
        let (e, w) = (self.dpi, self.w);
        let mut v = vec![0u8; (N * N * 4) as usize];
        let a = self.a;
        let t = self.pixels();
        for j in 0..N {
            for i in 0..N {
                let (px, py) = (x + i - N / 2, y + j - N / 2);
                let o = ((j * N + i) * 4) as usize;
                if px >= 0 && py >= 0 && px < w && py < a {
                    let p = ((py * w + px) * 4) as usize;
                    v[o..o + 3].copy_from_slice(&t[p..p + 3])
                }
                v[o + 3] = 255
            }
        }
        let k = ((y * w + x) * 4) as usize;
        let hexa = format!("#{:02X}{:02X}{:02X}", t[k + 2], t[k + 1], t[k]);
        let c = 0xFF000000 | (t[k + 2] as u32) << 16 | (t[k + 1] as u32) << 8 | t[k] as u32;
        let say = say.map(String::from).unwrap_or(format!("{hexa} · {}", tr("c_copies")));
        let s = self.sel;
        let size = format!("{} × {}", s.right - s.left, s.bottom - s.top);
        let (lw, lh) = (166., 190.);
        let (pw, ph) = ((lw * e) as i32, (lh * e) as i32);
        let d = (22. * e) as i32;
        let sx = self.x + if x + d + pw < self.w { x + d } else { x - d - pw };
        let sy = self.y + if y + d + ph < self.a { y + d } else { y - d - ph };
        let _ = self.ink.paint(self.loupe, sx, sy, lw, lh, e, |g| {
            let b = g.CreateSolidColorBrush(&color(0xF8171820), None)?;
            let r = D2D1_ROUNDED_RECT { rect: rect_f(1., 1., lw - 2., lh - 2.), radiusX: 12., radiusY: 12. };
            g.FillRoundedRectangle(&r, &b);
            let m = g.CreateBitmap(
                D2D_SIZE_U { width: N as u32, height: N as u32 },
                Some(v.as_ptr() as _),
                N as u32 * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.,
                    dpiY: 96.,
                },
            )?;
            g.DrawBitmap(&m, Some(&rect_f(18., 10., 130., 130.)), 1., D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None);
            b.SetColor(&color(0xFFFF5A50));
            g.DrawRectangle(&rect_f(78., 70., 10., 10.), &b, 1.5, None);
            b.SetColor(&color(c));
            g.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: 23., Y: 154. }, radiusX: 5., radiusY: 5. }, &b);
            b.SetColor(&color(0xFF6A6E82));
            g.DrawEllipse(&D2D1_ELLIPSE { point: Vector2 { X: 23., Y: 154. }, radiusX: 5.5, radiusY: 5.5 }, &b, 1., None);
            b.SetColor(&color(0xFFF4F5FA));
            let l = self.ink.layout(&say, 11.5, 600, 130., 18., false)?;
            g.DrawTextLayout(Vector2 { X: 34., Y: 146. }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_NONE);
            b.SetColor(&color(0xFF9CA0B2));
            let l = self.ink.layout(&size, 11.5, 400, 140., 18., false)?;
            g.DrawTextLayout(Vector2 { X: 18., Y: 165. }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_NONE);
            b.SetColor(&color(0xFF34374A));
            g.DrawRoundedRectangle(&r, &b, 1.2, None);
            Ok(())
        });
        let _ = SetWindowPos(self.loupe, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
    unsafe fn toolbar(&mut self) {
        let e = self.dpi;
        let mut zones = vec![0.];
        let mut labels = vec![];
        let say = match self.hover {
            0 => self.status.clone(),
            i if !BUTTONS[i - 1].2.is_empty() => format!("{} ({})", tr(BUTTONS[i - 1].2), BUTTONS[i - 1].3).replace(" ()", ""),
            _ => self.status.clone(),
        };
        let av = self.ink.layout(&say, 13., 600, 400., 20., false);
        let mut m = DWRITE_TEXT_METRICS::default();
        let aw = av.as_ref().map_or(0., |l| {
            let _ = l.GetMetrics(&mut m);
            m.width
        });
        let mut x = 18. + aw.max(138.) + 10.;
        zones[0] = x;
        for b in BUTTONS {
            let text = match (b.1, self.assistant) {
                ("ask", None) => break,
                ("ask", Some(a)) => tf("ask", a),
                ("", _) => String::new(),
                _ => tr(b.1).into(),
            };
            let l = self.ink.layout(&text, 13., 600, 300., 20., false).ok();
            let w = l.as_ref().map_or(0., |l| {
                let mut m = DWRITE_TEXT_METRICS::default();
                let _ = l.GetMetrics(&mut m);
                m.width
            });
            labels.push(l);
            x += if w > 0. { w + 46. } else { 38. };
            zones.push(x)
        }
        let (w, h) = (x + 8., 48.);
        let (pw, ph) = ((w * e) as i32, (h * e) as i32);
        let s = self.sel;
        let g = (14. * e) as i32;
        let bx = ((s.left + s.right - pw) / 2).clamp(8, (self.w - pw - 8).max(8));
        let by = if s.bottom + ph + g + 8 < self.a {
            s.bottom + g
        } else if s.top > ph + g + 8 {
            s.top - ph - g
        } else {
            s.bottom - ph - g
        };
        let (hov, tone) = (self.hover, PALETTE[self.tone]);
        let _ = self.ink.paint(self.bar, self.x + bx, self.y + by, w, h, e, |g| {
            let b = g.CreateSolidColorBrush(&color(0xFC171820), None)?;
            let r = D2D1_ROUNDED_RECT { rect: rect_f(1., 1., w - 2., h - 2.), radiusX: 23., radiusY: 23. };
            g.FillRoundedRectangle(&r, &b);
            b.SetColor(&color(0xFF34374A));
            g.DrawRoundedRectangle(&r, &b, 1.2, None);
            b.SetColor(&color(if self.hover == 0 { 0xFF5FD18B } else { 0xFFC8CAD6 }));
            if let Ok(l) = &av {
                g.DrawTextLayout(Vector2 { X: 18., Y: 15. }, l, &b, D2D1_DRAW_TEXT_OPTIONS_NONE)
            }
            for (i, c) in BUTTONS.iter().enumerate().take(labels.len()) {
                let r = rect_f(zones[i], 7., zones[i + 1] - zones[i] - 4., 34.);
                if hov == i + 1 || self.tool == i + 1 {
                    b.SetColor(&color(if self.tool == i + 1 { 0xFFB8443C } else { 0x26FFFFFF }));
                    g.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 17., radiusY: 17. }, &b)
                }
                if i == 10 {
                    let p = Vector2 { X: zones[i] + 17., Y: 24. };
                    b.SetColor(&color(tone));
                    g.FillEllipse(&D2D1_ELLIPSE { point: p, radiusX: 8., radiusY: 8. }, &b);
                    b.SetColor(&color(0xFFFFFFFF));
                    g.DrawEllipse(&D2D1_ELLIPSE { point: p, radiusX: 9.5, radiusY: 9.5 }, &b, 1.4, None)
                } else {
                    self.ink.draw_label(g, c.0, &self.ink.icon, rect_f(zones[i] + 5., 7., 24., 34.), 0xFFFFFFFF)?
                }
                if let Some(l) = &labels[i] {
                    b.SetColor(&color(0xFFFFFFFF));
                    g.DrawTextLayout(Vector2 { X: zones[i] + 33., Y: 15. }, l, &b, D2D1_DRAW_TEXT_OPTIONS_NONE)
                }
            }
            Ok(())
        });
        self.zones = zones;
        let _ = SetWindowPos(self.bar, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
    fn button_at(&self, l: LPARAM) -> usize {
        let x = (l.0 & 0xffff) as i16 as f32 / self.dpi;
        (1..self.zones.len()).find(|i| x >= self.zones[i - 1] && x < self.zones[*i]).unwrap_or(0)
    }
    unsafe fn finish_select(&mut self) {
        self.ready = true;
        let _ = ShowWindow(self.loupe, SW_HIDE);
        self.copy();
        let s = self.sel;
        self.invalidate_frame(&s)
    }
    unsafe fn finish(&mut self, s: &str, ms: u32) {
        self.status = s.into();
        self.hover = 0;
        self.closing = true;
        self.toolbar();
        SetTimer(Some(self.h), 1, ms, None);
    }
    unsafe fn say(&mut self, s: &str) {
        self.status = s.into();
        self.hover = 0;
        self.toolbar()
    }
    unsafe fn redact_all(&mut self, p: Vec<Word>) {
        if self.closing {
            return;
        }
        if p.is_empty() {
            self.say(tr("no_text_found"));
            return;
        }
        let g = pii::find_pii(&p);
        if g.is_empty() {
            self.say(tr("no_pii"));
            return;
        }
        self.push_undo();
        let (w, s) = (self.w, self.sel);
        let a = self.undo.last().map_or(s, |a| a.r);
        for (d, f) in &g {
            let q = &p[*d..*f];
            let m = q.iter().map(|x| x.h).fold(0., f32::max) * 0.22 + 2.;
            let r = RECT {
                left: a.left + (q.iter().map(|x| x.x).fold(f32::MAX, f32::min) - m) as i32,
                top: a.top + (q.iter().map(|x| x.y).fold(f32::MAX, f32::min) - m) as i32,
                right: a.left + (q.iter().map(|x| x.x + x.w).fold(0., f32::max) + m) as i32,
                bottom: a.top + (q.iter().map(|x| x.y + x.h).fold(0., f32::max) + m) as i32,
            };
            let r = RECT { left: r.left.max(s.left), top: r.top.max(s.top), right: r.right.min(s.right), bottom: r.bottom.min(s.bottom) };
            if r.right > r.left && r.bottom > r.top {
                cover(self.pixels(), w, &r)
            }
        }
        let _ = InvalidateRect(Some(self.h), Some(&s), false);
        let i = self.img();
        let ok = image_to_clipboard(self.h, &i);
        self.say(&if ok { tf("redacted", g.len()) } else { tr("copy_failed").into() })
    }
    unsafe fn action(&mut self, i: usize) {
        if self.closing {
            return;
        }
        self.commit_typing();
        match i {
            1 => {
                self.say(tr("reading"));
                let m = self.img();
                let h = self.h.0 as isize;
                std::thread::spawn(move || {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    let t = image::text(&m).unwrap_or_default();
                    let _ = PostMessageW(Some(HWND(h as _)), M_OCR, WPARAM(0), LPARAM(Box::into_raw(Box::new(t)) as _));
                });
            }
            2 => {
                MODAL.store(true, std::sync::atomic::Ordering::Relaxed);
                let mut b = [0u16; 1024];
                for (d, c) in b.iter_mut().zip(format!("{}.png", stamp()).encode_utf16()) {
                    *d = c
                }
                let mut o = OPENFILENAMEW {
                    lStructSize: size_of::<OPENFILENAMEW>() as u32,
                    hwndOwner: self.h,
                    lpstrFilter: w!("PNG\0*.png\0JPG\0*.jpg\0\0"),
                    lpstrFile: PWSTR(b.as_mut_ptr()),
                    nMaxFile: 1024,
                    lpstrDefExt: w!("png"),
                    Flags: OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR,
                    ..Default::default()
                };
                let ok = GetSaveFileNameW(&mut o).as_bool();
                let p = String::from_utf16_lossy(&b);
                let p = p.split('\0').next().unwrap_or("");
                if ok && image::save(&self.img(), p).is_ok() {
                    PostQuitMessage(0)
                } else {
                    to_front(self.h);
                    MODAL.store(false, std::sync::atomic::Ordering::Relaxed);
                    self.say(tr(if ok { "save_failed" } else { "copied" }))
                }
            }
            3 => {
                let c = SHGetKnownFolderPath(&FOLDERID_Screenshots, KF_FLAG_CREATE, None).ok().map(|p| {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as _));
                    s
                });
                let ok = c.is_some_and(|c| image::save(&self.img(), &format!("{c}\\{}.png", stamp())).is_ok());
                if ok {
                    self.finish(tr("saved"), 1300)
                } else {
                    self.say(tr("save_failed"))
                }
            }
            ARROW..=REDACT => {
                self.tool = if self.tool == i { 0 } else { i };
                self.toolbar();
                let s = self.sel;
                self.invalidate_frame(&s)
            }
            10 => {
                self.say(tr("searching"));
                let m = self.original();
                let h = self.h.0 as isize;
                let r = self.sel;
                std::thread::spawn(move || {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    let p = image::words(&m).unwrap_or_default();
                    let _ = PostMessageW(Some(HWND(h as _)), M_PII, WPARAM(0), LPARAM(Box::into_raw(Box::new((r, p))) as _));
                });
            }
            11 => {
                self.tone = (self.tone + 1) % PALETTE.len();
                self.toolbar()
            }
            12 => self.undo_last(),
            13 => {
                let f = data_path(&format!("pin-{}.png", std::process::id()));
                let (x, y) = (self.x + self.sel.left, self.y + self.sel.top);
                let ok = image::save(&self.img(), &f.to_string_lossy()).is_ok()
                    && std::env::current_exe()
                        .is_ok_and(|e| std::process::Command::new(e).arg("pin").arg(&f).arg(x.to_string()).arg(y.to_string()).spawn().is_ok());
                if ok {
                    PostQuitMessage(0)
                } else {
                    self.say(tr("pin_failed"))
                }
            }
            14 => PostQuitMessage(0),
            15 => {
                let f = data_path(&format!("ask-{}.png", std::process::id()));
                let ok = image::save(&self.img(), &f.to_string_lossy()).is_ok()
                    && std::env::current_exe()
                        .is_ok_and(|e| std::process::Command::new(e).arg("ask").arg(&f).spawn().is_ok_and(|p| AllowSetForegroundWindow(p.id()).is_ok()));
                if ok {
                    PostQuitMessage(0)
                } else {
                    self.say(tr("save_failed"))
                }
            }
            _ => {}
        }
    }
    unsafe fn on_key(&mut self, k: usize) {
        let ctrl = GetKeyState(0x11) < 0;
        if self.closing {
            return;
        }
        if let Some((_, _, s)) = &mut self.typing {
            match k {
                27 => {
                    self.typing = None;
                    if let Some(a) = self.undo.pop() {
                        self.restore(&a)
                    }
                }
                13 if GetKeyState(0x10) < 0 => {
                    s.push('\n');
                    self.draw_typing(true)
                }
                13 => self.commit_typing(),
                8 => {
                    s.pop();
                    self.draw_typing(true)
                }
                _ => {}
            }
            return;
        }
        match (k, ctrl) {
            (27, _) => {
                if self.tool > 0 {
                    self.tool = 0;
                    self.toolbar();
                    let s = self.sel;
                    self.invalidate_frame(&s)
                } else {
                    PostQuitMessage(0)
                }
            }
            (13, _) if self.ready => PostQuitMessage(0),
            (0x41, _) if !self.ready || ctrl => {
                self.press = None;
                let _ = ReleaseCapture();
                self.set_sel(RECT { left: 0, top: 0, right: self.w, bottom: self.a });
                self.finish_select()
            }
            _ => {}
        }
        if !self.ready {
            match (k, ctrl) {
                (0x43, false) => {
                    let (x, y) = self.mouse;
                    if x >= 0 && y >= 0 && x < self.w && y < self.a {
                        let o = ((y * self.w + x) * 4) as usize;
                        let t = self.pixels();
                        let c = format!("#{:02X}{:02X}{:02X}", t[o + 2], t[o + 1], t[o]);
                        copy_text(&c);
                        self.draw_loupe(Some(&format!("{c} · {}", tr("copied"))));
                        self.closing = true;
                        SetTimer(Some(self.h), 1, 700, None);
                    }
                }
                (0x52, false) => {
                    let v: Vec<i32> =
                        std::fs::read_to_string(data_path("last-area.txt")).unwrap_or_default().split_whitespace().filter_map(|x| x.parse().ok()).collect();
                    if let [l, t, r, b] = v[..] {
                        let q = clip_rect(RECT { left: l, top: t, right: r, bottom: b }, self.w, self.a);
                        if q.right - q.left > 5 && q.bottom - q.top > 5 {
                            self.press = None;
                            self.set_sel(q);
                            self.finish_select()
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        match (k, ctrl) {
            (0x5A, true) => self.undo_last(),
            (0x53, true) => self.action(3),
            (0x43, true) => PostQuitMessage(0),
            (_, true) if !matches!(k, 0x25..=0x28) => {}
            (0x41, _) => self.action(ARROW),
            (0x42, _) => self.action(BOX),
            (0x48, _) => self.action(HIGHLIGHT),
            (0x54, _) => self.action(TYPE),
            (0x4E, _) => self.action(STEP),
            (0x58, _) => self.action(REDACT),
            (0x44, _) => self.action(10),
            (0x50, _) => self.action(13),
            (0x31..=0x35, _) => {
                self.tone = k - 0x31;
                self.toolbar()
            }
            (0x25..=0x28, _) => {
                let (dx, dy) = match k {
                    0x25 => (-1, 0),
                    0x26 => (0, -1),
                    0x27 => (1, 0),
                    _ => (0, 1),
                };
                let n = if ctrl { 10 } else { 1 };
                let mut r = self.sel;
                if GetKeyState(0x10) >= 0 {
                    r.left += dx * n;
                    r.top += dy * n
                }
                r.right += dx * n;
                r.bottom += dy * n;
                if r.right - r.left > 4 && r.bottom - r.top > 4 && r.left >= 0 && r.top >= 0 && r.right <= self.w && r.bottom <= self.a {
                    self.set_sel(r);
                    self.copy()
                }
            }
            _ => {}
        }
    }
    unsafe fn on_down(&mut self, x: i32, y: i32) {
        if self.closing {
            return;
        }
        if self.typing.is_some() {
            self.commit_typing();
            if self.tool == TYPE {
                return;
            }
        }
        if self.ready && self.tool > 0 && contains_pt(&self.sel, x, y) {
            match self.tool {
                STEP => self.draw_step(x, y),
                TYPE => {
                    self.push_undo();
                    self.typing = Some((x, y, String::new()));
                    self.draw_typing(true);
                    self.say(tr("type_enter"))
                }
                _ => {
                    self.push_undo();
                    self.stroke = Some((x, y));
                    SetCapture(self.h);
                }
            }
            return;
        }
        let k = if self.ready { grip(&self.sel, x, y, (8. * self.dpi) as i32) } else { 0 };
        SetCapture(self.h);
        let _ = ShowWindow(self.bar, SW_HIDE);
        if k > 0 {
            self.drag = Some((k, x, y, self.sel));
            return;
        }
        self.tool = 0;
        self.press = Some((x, y));
        self.ready = false;
        let s = self.sel;
        self.invalidate_frame(&s)
    }
    unsafe fn on_move(&mut self, x: i32, y: i32) {
        self.mouse = (x, y);
        if self.closing {
            return;
        }
        if let Some(a) = self.stroke {
            self.draw_shape(a, (x, y));
            return;
        }
        if let Some((k, a, b, r)) = self.drag {
            self.set_sel(resize(k, &r, x - a, y - b, self.w, self.a));
            return;
        }
        if let Some((a, b)) = self.press {
            if (x - a).abs() > 4 || (y - b).abs() > 4 {
                self.set_sel(RECT { left: a.min(x), top: b.min(y), right: a.max(x) + 1, bottom: b.max(y) + 1 })
            }
        } else if !self.ready {
            if let Some(r) = self.windows_at.iter().find(|r| contains_pt(r, x, y)).copied() {
                self.set_sel(r)
            }
        }
        if !self.ready {
            self.draw_loupe(None)
        }
    }
    unsafe fn on_up(&mut self, x: i32, y: i32) {
        if self.stroke.is_some() || self.drag.is_some() || self.press.is_some() {
            let _ = ReleaseCapture();
        }
        if let Some(a) = self.stroke.take() {
            if (x - a.0).abs() + (y - a.1).abs() < 4 {
                if let Some(v) = self.undo.pop() {
                    self.restore(&v)
                }
            } else {
                self.copy()
            }
        } else if self.drag.take().is_some() {
            self.copy()
        } else if self.press.take().is_some() {
            if self.sel.right - self.sel.left > 2 && self.sel.bottom - self.sel.top > 2 {
                self.finish_select()
            }
        }
    }
    unsafe fn cursor(&self) -> PCWSTR {
        if !self.ready || self.tool > 0 {
            return if self.tool == TYPE { IDC_IBEAM } else { IDC_CROSS };
        }
        match grip(&self.sel, self.mouse.0, self.mouse.1, (8. * self.dpi) as i32) {
            1 | 2 => IDC_SIZEWE,
            4 | 8 => IDC_SIZENS,
            5 | 10 => IDC_SIZENWSE,
            6 | 9 => IDC_SIZENESW,
            16 => IDC_SIZEALL,
            _ => IDC_CROSS,
        }
    }
    unsafe fn paint(&self, d: HDC, r: RECT) {
        let s = self.sel;
        let c = RECT { left: r.left.max(s.left), top: r.top.max(s.top), right: r.right.min(s.right), bottom: r.bottom.min(s.bottom) };
        let (w, a) = (r.right - r.left, r.bottom - r.top);
        let Ok((b, _)) = canvas(w.max(1), a.max(1)) else { return };
        let _ = BitBlt(b, 0, 0, w, a, Some(self.dim), r.left, r.top, SRCCOPY);
        if c.right > c.left && c.bottom > c.top {
            let _ = BitBlt(b, c.left - r.left, c.top - r.top, c.right - c.left, c.bottom - c.top, Some(self.bright), c.left, c.top, SRCCOPY);
        }
        let q = CreateSolidBrush(COLORREF(0x505AFF));
        for k in 1..3 {
            FrameRect(b, &RECT { left: s.left - k - r.left, top: s.top - k - r.top, right: s.right + k - r.left, bottom: s.bottom + k - r.top }, q);
        }
        if self.ready && self.tool == 0 {
            let n = (4. * self.dpi) as i32;
            let bl = CreateSolidBrush(COLORREF(0xFFFFFF));
            let (mx, my) = ((s.left + s.right) / 2, (s.top + s.bottom) / 2);
            for (x, y) in [(s.left, s.top), (mx, s.top), (s.right, s.top), (s.left, my), (s.right, my), (s.left, s.bottom), (mx, s.bottom), (s.right, s.bottom)]
            {
                let (x, y) = (x - r.left, y - r.top);
                FillRect(b, &RECT { left: x - n - 1, top: y - n - 1, right: x + n + 1, bottom: y + n + 1 }, q);
                FillRect(b, &RECT { left: x - n + 1, top: y - n + 1, right: x + n - 1, bottom: y + n - 1 }, bl);
            }
            let _ = DeleteObject(bl.into());
        }
        let _ = DeleteObject(q.into());
        let _ = BitBlt(d, r.left, r.top, w, a, Some(b), 0, 0, SRCCOPY);
        let o = GetCurrentObject(b, OBJ_BITMAP);
        let _ = DeleteDC(b);
        let _ = DeleteObject(o);
    }
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let (x, y) = ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16) as i16 as i32);
    let bar = with_state(|e| e.bar == h).unwrap_or(false);
    match m {
        WM_MOUSEMOVE if bar => {
            with_state(|e| {
                let i = e.button_at(l);
                if i != e.hover && !e.closing {
                    e.hover = i;
                    e.toolbar()
                }
            });
        }
        WM_LBUTTONUP if bar => {
            with_state(|e| {
                let i = e.button_at(l);
                e.action(i)
            });
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_LBUTTONDBLCLK if bar => {}
        WM_MOUSEACTIVATE if bar => return LRESULT(3),
        WM_SETCURSOR if bar => {
            let _ = SetCursor(LoadCursorW(None, IDC_HAND).ok());
            return LRESULT(1);
        }
        WM_LBUTTONDOWN => {
            with_state(|e| e.on_down(x, y));
        }
        WM_MOUSEMOVE => {
            with_state(|e| {
                if e.hover > 0 && !e.closing {
                    e.hover = 0;
                    e.toolbar()
                }
                e.on_move(x, y)
            });
        }
        WM_LBUTTONUP => {
            with_state(|e| e.on_up(x, y));
        }
        WM_MOUSEWHEEL => {
            with_state(|e| {
                if e.ready && e.tool > 0 && !e.closing {
                    e.tone = (e.tone + if (w.0 >> 16) as i16 > 0 { 1 } else { PALETTE.len() - 1 }) % PALETTE.len();
                    if e.typing.is_some() {
                        e.draw_typing(true)
                    }
                    e.toolbar()
                }
            });
        }
        WM_KEYDOWN => {
            with_state(|e| e.on_key(w.0));
        }
        WM_CHAR if w.0 >= 32 && w.0 != 127 => {
            with_state(|e| {
                if let Some((_, _, s)) = &mut e.typing {
                    if s.len() < 400 {
                        s.extend(char::from_u32(w.0 as u32));
                        e.draw_typing(true)
                    }
                }
            });
        }
        WM_RBUTTONUP => PostQuitMessage(0),
        WM_ACTIVATE if w.0 & 0xffff == 0 => {
            if !MODAL.load(std::sync::atomic::Ordering::Relaxed) {
                PostQuitMessage(0)
            }
        }
        WM_SETCURSOR => {
            let c = with_state(|e| e.cursor()).unwrap_or(IDC_CROSS);
            let _ = SetCursor(LoadCursorW(None, c).ok());
            return LRESULT(1);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_TIMER => PostQuitMessage(0),
        M_OCR => {
            let t = *Box::from_raw(l.0 as *mut String);
            with_state(|e| {
                if t.is_empty() {
                    e.say(tr("no_text_found"))
                } else {
                    copy_text(&t);
                    e.finish(tr("text_copied"), 900)
                }
            });
        }
        M_PII => {
            let (r, p) = *Box::from_raw(l.0 as *mut (RECT, Vec<Word>));
            with_state(|e| {
                if e.ready && r == e.sel {
                    e.redact_all(p)
                } else if e.ready {
                    e.say(tr("sel_changed"))
                }
            });
        }
        WM_PAINT => {
            let mut p = PAINTSTRUCT::default();
            let d = BeginPaint(h, &mut p);
            with_state(|e| e.paint(d, p.rcPaint));
            let _ = EndPaint(h, &p);
        }
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}
pub unsafe fn run() -> Result<()> {
    if FindWindowW(w!("SnipeekSnip"), None).is_ok() {
        return Ok(());
    }
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    let (x, y, w, a) =
        (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
    let (bright, p) = canvas(w, a)?;
    let (dim, q) = canvas(w, a)?;
    let s = GetDC(None);
    BitBlt(bright, 0, 0, w, a, Some(s), x, y, SRCCOPY)?;
    ReleaseDC(None, s);
    let _ = GdiFlush();
    let n = (w * a * 4) as usize;
    for (o, c) in std::slice::from_raw_parts_mut(q, n).iter_mut().zip(std::slice::from_raw_parts(p, n)) {
        *o = (*c as u32 * 115 / 255) as u8
    }
    let mut windows_at: Vec<RECT> = vec![];
    let _ = EnumWindows(Some(enum_window), LPARAM(&mut windows_at as *mut _ as _));
    windows_at.push(RECT { left: x, top: y, right: x + w, bottom: y + a });
    for r in &mut windows_at {
        r.left -= x;
        r.right -= x;
        r.top -= y;
        r.bottom -= y
    }
    let i: HINSTANCE = GetModuleHandleW(None)?.into();
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: i, lpszClassName: w!("SnipeekSnip"), ..Default::default() });
    let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("SnipeekSnip"), w!("Snipeek"), WS_POPUP, x, y, w, a, None, None, Some(i), None)?;
    let layout = |t: PCWSTR, x: WINDOW_EX_STYLE| {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE | x,
            w!("SnipeekSnip"),
            t,
            WS_POPUP,
            0,
            0,
            10,
            10,
            Some(h),
            None,
            Some(i),
            None,
        )
    };
    let bar = layout(w!("Snipeek toolbar"), Default::default())?;
    let loupe = layout(w!("Snipeek loupe"), WS_EX_TRANSPARENT)?;
    let mut c = POINT::default();
    let _ = GetCursorPos(&mut c);
    let mut ink = Ink::new()?;
    ink.keep = true;
    R.with(|e| {
        *e.borrow_mut() = Some(Snip {
            h,
            bar,
            loupe,
            ink,
            dpi: GetDpiForSystem() as f32 / 96.,
            x,
            y,
            w,
            a,
            bright,
            dim,
            pix: p,
            dark: q,
            windows_at,
            press: None,
            drag: None,
            sel: RECT::default(),
            ready: false,
            hover: 0,
            status: String::new(),
            zones: vec![],
            tool: 0,
            tone: 0,
            step: 0,
            stroke: None,
            typing: None,
            undo: vec![],
            mouse: (c.x - x, c.y - y),
            closing: false,
            assistant: crate::ask::chosen().map(|a| a.1),
        })
    });
    with_state(|e| {
        let (x, y) = e.mouse;
        e.on_move(x, y)
    });
    let _ = ShowWindow(h, SW_SHOW);
    to_front(h);
    let mut m = MSG::default();
    while GetMessageW(&mut m, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    let mut e = R.with(|e| e.borrow_mut().take());
    if let Some(e) = &mut e {
        // Text still being typed also belongs in the clipboard.
        e.commit_typing();
        if e.ready {
            let s = e.sel;
            let _ = std::fs::write(data_path("last-area.txt"), format!("{} {} {} {}", s.left, s.top, s.right, s.bottom));
        }
    }
    drop(e);
    std::process::exit(0)
}
#[cfg(test)]
mod t {
    use super::*;
    #[test]
    fn covers() {
        let (w, h) = (40i32, 30i32);
        let mut v: Vec<u8> = (0..w * h * 4).map(|x| (x * 37 % 251) as u8).collect();
        let o = v.clone();
        let r = RECT { left: 5, top: 5, right: 33, bottom: 19 };
        cover(&mut v, w, &r);
        let p = |v: &[u8], x: i32, y: i32| v[((y * w + x) * 4) as usize];
        assert_eq!((p(&v, 5, 5), p(&v, 32, 18)), (0x36, 0x36));
        assert_eq!((p(&v, 4, 5), p(&v, 33, 5), p(&v, 5, 19)), (p(&o, 4, 5), p(&o, 33, 5), p(&o, 5, 19)));
    }
    #[test]
    fn crops() {
        let v: Vec<u8> = (0..4 * 3 * 4).map(|x| x as u8).collect();
        let i = crop(&v, 4, &RECT { left: 1, top: 1, right: 3, bottom: 3 });
        assert_eq!((i.w, i.h, i.v[0], i.v[3], i.v[8]), (2, 2, 20, 255, 36));
        let d = image::upscale2(&i);
        assert_eq!((d.w, d.v.len(), d.v[0], d.v[4]), (4, 64, 20, 22));
    }
    #[test]
    fn marker_keeps_text() {
        let r = RECT { left: 0, top: 0, right: 2, bottom: 1 };
        let mut v = vec![255, 255, 255, 255, 0, 0, 0, 255];
        marker(&mut v, 2, &r, 0xFFFFCC00);
        assert_eq!(&v[4..7], [0, 0, 0]);
        assert!(v[0] < 60 && v[2] == 255);
        let mut n = vec![20, 20, 20, 255, 90, 90, 90, 255];
        marker(&mut n, 2, &r, 0xFFFFCC00);
        assert!(n[2] > 90 && n[6] > n[2]);
    }
    #[test]
    fn grips() {
        let r = RECT { left: 100, top: 100, right: 300, bottom: 200 };
        assert_eq!((grip(&r, 100, 150, 8), grip(&r, 300, 200, 8), grip(&r, 200, 150, 8), grip(&r, 50, 50, 8)), (1, 10, 16, 0));
        let e = |k, x, y| {
            let q = resize(k, &r, x, y, 400, 300);
            (q.left, q.top, q.right, q.bottom)
        };
        assert_eq!(e(16, 500, -500), (200, 0, 400, 100));
        assert_eq!(e(10, 50, 50), (100, 100, 350, 250));
        assert_eq!(e(1, 250, 0), (300, 100, 350, 200));
        assert_eq!(e(2, 900, 0), (100, 100, 400, 200));
    }
}
