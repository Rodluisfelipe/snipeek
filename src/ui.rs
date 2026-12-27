//! Shared drawing helpers: everything is painted by the CPU into a transparent layered window, so no graphics memory is kept.
use std::{cell::RefCell, collections::HashMap};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::*,
            Gdi::*,
        },
        System::{DataExchange::*, Memory::*, Threading::*},
        UI::{Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
    },
};

type Canvas = (HDC, HBITMAP, HGDIOBJ, ID2D1DCRenderTarget, i32, i32);
pub struct Ink {
    /// Keep the canvas between frames. Used by windows that repaint often and close soon.
    pub keep: bool,
    canvases: RefCell<HashMap<isize, Canvas>>,
    pub factory: ID2D1Factory,
    pub write: IDWriteFactory,
    pub icon: IDWriteTextFormat,
}

pub fn color(argb: u32) -> D2D1_COLOR_F {
    let c = |s: u32| ((argb >> s) & 255) as f32 / 255.;
    D2D1_COLOR_F { a: c(24), r: c(16), g: c(8), b: c(0) }
}

pub fn rect_f(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}

unsafe fn discard(c: Canvas) {
    drop(c.3);
    SelectObject(c.0, c.2);
    let _ = DeleteObject(c.1.into());
    let _ = DeleteDC(c.0);
}

impl Ink {
    pub unsafe fn new() -> Result<Self> {
        let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        // Windows 11 has Segoe Fluent Icons; Windows 10 has the same glyphs in Segoe MDL2 Assets
        let mut fonts = None;
        write.GetSystemFontCollection(&mut fonts, false)?;
        let (mut i, mut fluent) = (0, BOOL(0));
        if let Some(f) = &fonts {
            f.FindFamilyName(w!("Segoe Fluent Icons"), &mut i, &mut fluent)?;
        }
        let family = if fluent.as_bool() { w!("Segoe Fluent Icons") } else { w!("Segoe MDL2 Assets") };
        let icon = write.CreateTextFormat(family, None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 18., w!("en-US"))?;
        icon.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        icon.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        icon.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        Ok(Self { keep: false, canvases: Default::default(), factory: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?, write, icon })
    }

    unsafe fn canvas(&self, pw: i32, ph: i32, dpi: f32) -> Result<Canvas> {
        let dc = CreateCompatibleDC(None);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: pw, biHeight: -ph, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut p = std::ptr::null_mut();
        let b = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut p, None, 0)?;
        let old = SelectObject(dc, b.into());
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96. * dpi,
            dpiY: 96. * dpi,
            ..Default::default()
        };
        let t = self.factory.CreateDCRenderTarget(&props)?;
        t.BindDC(dc, &RECT { left: 0, top: 0, right: pw, bottom: ph })?;
        Ok((dc, b, old, t, pw, ph))
    }

    /// Paints a whole window at `x`, `y` (pixels) with size `w`, `h` (device independent units).
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn paint(&self, wnd: HWND, x: i32, y: i32, w: f32, h: f32, dpi: f32, draw: impl FnOnce(&ID2D1DCRenderTarget) -> Result<()>) -> Result<()> {
        let (pw, ph) = ((w * dpi).round() as i32, (h * dpi).round() as i32);
        let key = wnd.0 as isize;
        let kept = self.canvases.borrow_mut().remove(&key);
        let c = match kept {
            Some(c) if c.4 == pw && c.5 == ph => c,
            other => {
                if let Some(o) = other {
                    discard(o)
                }
                self.canvas(pw, ph, dpi)?
            }
        };
        let r: Result<()> = (|| {
            let t = &c.3;
            t.BeginDraw();
            t.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            t.Clear(Some(&color(0)));
            draw(t)?;
            t.EndDraw(None, None)?;
            let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
            UpdateLayeredWindow(
                wnd,
                None,
                Some(&POINT { x, y }),
                Some(&SIZE { cx: pw, cy: ph }),
                Some(c.0),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        })();
        if self.keep && r.is_ok() {
            self.canvases.borrow_mut().insert(key, c);
        } else {
            discard(c)
        }
        r
    }

    pub unsafe fn layout(&self, s: &str, size: f32, weight: i32, w: f32, h: f32, wrap: bool) -> Result<IDWriteTextLayout> {
        let f = self.write.CreateTextFormat(
            w!("Segoe UI Variable Text"),
            None,
            DWRITE_FONT_WEIGHT(weight),
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            &HSTRING::from(crate::i18n::language()),
        )?;
        if !wrap {
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?
        }
        let dots = self.write.CreateEllipsisTrimmingSign(&f)?;
        f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots)?;
        self.write.CreateTextLayout(&s.encode_utf16().collect::<Vec<_>>(), &f, w, h)
    }

    pub unsafe fn width(&self, s: &str, size: f32, weight: i32) -> f32 {
        let mut m = DWRITE_TEXT_METRICS::default();
        if let Ok(l) = self.layout(s, size, weight, 1000., 40., false) {
            let _ = l.GetMetrics(&mut m);
        }
        m.width
    }

    pub unsafe fn draw_label(&self, t: &ID2D1DCRenderTarget, s: &str, f: &IDWriteTextFormat, r: D2D_RECT_F, c: u32) -> Result<()> {
        let b = t.CreateSolidColorBrush(&color(c), None)?;
        t.DrawText(
            &s.encode_utf16().collect::<Vec<_>>(),
            f,
            &r,
            &b,
            D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        Ok(())
    }
}

pub unsafe fn to_front(h: HWND) {
    if !SetForegroundWindow(h).as_bool() {
        let other = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let me = GetCurrentThreadId();
        let _ = AttachThreadInput(me, other, true);
        let _ = SetForegroundWindow(h);
        let _ = AttachThreadInput(me, other, false);
    }
    let _ = SetFocus(Some(h));
}

pub unsafe fn copy_text(s: &str) {
    let v: Vec<u16> = s.encode_utf16().chain([0]).collect();
    if OpenClipboard(None).is_err() {
        return;
    }
    let _ = EmptyClipboard();
    if let Ok(m) = GlobalAlloc(GMEM_MOVEABLE, v.len() * 2) {
        let p = GlobalLock(m) as *mut u16;
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
            let _ = GlobalUnlock(m);
            let _ = SetClipboardData(13, Some(HANDLE(m.0)));
        }
    }
    let _ = CloseClipboard();
}
