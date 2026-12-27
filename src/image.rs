use windows::{
    core::*,
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::{
        Foundation::GENERIC_READ,
        Graphics::Imaging::*,
        System::Com::{StructuredStorage::PROPVARIANT, *},
    },
};
#[derive(Clone)]
pub struct Img {
    pub w: u32,
    pub h: u32,
    pub v: Vec<u8>,
}
pub unsafe fn wic() -> Result<IWICImagingFactory> {
    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
}
pub unsafe fn open_file(path: &str, mw: u32, mh: u32) -> Result<(Img, u32, u32)> {
    let f = wic()?;
    decode(&f, &f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?, mw, mh)
}
/// Decodes a picture that is already in memory.
pub unsafe fn from_bytes(b: &[u8], mw: u32, mh: u32) -> Result<(Img, u32, u32)> {
    let f = wic()?;
    let s = windows::Win32::UI::Shell::SHCreateMemStream(Some(b)).ok_or_else(Error::empty)?;
    decode(&f, &f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?, mw, mh)
}
/// Makes an image fit, averaging the pixels that fall together.
pub fn shrink(i: Img, mw: u32, mh: u32) -> Img {
    let z = (mw as f64 / i.w as f64).min(mh as f64 / i.h as f64);
    if z >= 1. {
        return i;
    }
    let (w, h) = (((i.w as f64 * z) as usize).max(1), ((i.h as f64 * z) as usize).max(1));
    let (iw, ih) = (i.w as usize, i.h as usize);
    let mut v = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let (a, b) = (y * ih / h, ((y + 1) * ih / h).max(y * ih / h + 1));
        for x in 0..w {
            let (c, d) = (x * iw / w, ((x + 1) * iw / w).max(x * iw / w + 1));
            let mut s = [0u32; 4];
            for r in a..b {
                for p in i.v[(r * iw + c) * 4..(r * iw + d) * 4].chunks_exact(4) {
                    for k in 0..4 {
                        s[k] += p[k] as u32
                    }
                }
            }
            let n = ((b - a) * (d - c)) as u32;
            v.extend(s.map(|c| (c / n) as u8))
        }
    }
    Img { w: w as u32, h: h as u32, v }
}
/// Old Windows drawings, on white paper.
pub unsafe fn metafile(d: &[u8], mw: u32, mh: u32) -> Option<Img> {
    use windows::Win32::{
        Foundation::RECT,
        Graphics::Gdi::*,
        System::DataExchange::{SetWinMetaFileBits, METAFILEPICT},
    };
    let (f, w, h) = if d.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) {
        let n = |i: usize| d.get(i..i + 2).map(|b| i16::from_le_bytes([b[0], b[1]]) as i32);
        let (w, h) = ((n(10)? - n(6)?).abs(), (n(12)? - n(8)?).abs());
        // Without a mapping mode the drawing would only use a corner
        let m = METAFILEPICT { mm: 8, xExt: w * 2540 / n(14)?.max(1), yExt: h * 2540 / n(14)?.max(1), hMF: HMETAFILE::default() };
        (SetWinMetaFileBits(&d[22..], None, Some(&m)), w, h)
    } else {
        let f = SetEnhMetaFileBits(d);
        let mut e = ENHMETAHEADER::default();
        GetEnhMetaFileHeader(f, size_of::<ENHMETAHEADER>() as u32, Some(&mut e));
        (f, e.rclFrame.right - e.rclFrame.left, e.rclFrame.bottom - e.rclFrame.top)
    };
    if f.is_invalid() || w <= 0 || h <= 0 {
        return None;
    }
    let z = (mw as f32 / w as f32).min(mh as f32 / h as f32);
    let (pw, ph) = (((w as f32 * z) as i32).max(1), ((h as f32 * z) as i32).max(1));
    let dc = CreateCompatibleDC(None);
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: pw, biHeight: -ph, biPlanes: 1, biBitCount: 32, ..Default::default() },
        ..Default::default()
    };
    let mut p = std::ptr::null_mut();
    let b = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut p, None, 0).ok()?;
    let old = SelectObject(dc, b.into());
    let px = std::slice::from_raw_parts_mut(p as *mut u8, (pw * ph * 4) as usize);
    px.fill(255);
    let _ = PlayEnhMetaFile(dc, f, &RECT { left: 0, top: 0, right: pw, bottom: ph });
    let _ = GdiFlush();
    let mut v = px.to_vec();
    v.chunks_exact_mut(4).for_each(|c| c[3] = 255);
    SelectObject(dc, old);
    let _ = DeleteObject(b.into());
    let _ = DeleteDC(dc);
    let _ = DeleteEnhMetaFile(Some(f));
    Some(Img { w: pw as u32, h: ph as u32, v })
}
pub unsafe fn decode(f: &IWICImagingFactory, d: &IWICBitmapDecoder, mw: u32, mh: u32) -> Result<(Img, u32, u32)> {
    let c = d.GetFrame(0)?;
    let orient = c
        .GetMetadataQueryReader()
        .and_then(|m| {
            let mut p = PROPVARIANT::default();
            m.GetMetadataByName(w!("System.Photo.Orientation"), &mut p)?;
            u16::try_from(&p).map_err(|_| Error::empty())
        })
        .unwrap_or(1);
    let (mut w, mut h) = (0, 0);
    c.GetSize(&mut w, &mut h)?;
    if w == 0 || h == 0 {
        return Err(Error::empty());
    }
    let sideways = matches!(orient, 5..=8);
    let (ow, oh) = if sideways { (h, w) } else { (w, h) };
    let z = (mw as f64 / ow as f64).min(mh as f64 / oh as f64).min(1.);
    let (nw, nh) = (((w as f64 * z).round() as u32).max(1), ((h as f64 * z).round() as u32).max(1));
    let mut s: IWICBitmapSource = c.cast()?;
    if z < 1. {
        let e = f.CreateBitmapScaler()?;
        e.Initialize(&s, nw, nh, WICBitmapInterpolationModeFant)?;
        s = e.cast()?
    }
    let k = f.CreateFormatConverter()?;
    k.Initialize(&s, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0., WICBitmapPaletteTypeCustom)?;
    let mut s: IWICBitmapSource = k.cast()?;
    let t = match orient {
        2 => WICBitmapTransformFlipHorizontal,
        3 => WICBitmapTransformRotate180,
        4 => WICBitmapTransformFlipVertical,
        5 => WICBitmapTransformOptions(WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0),
        6 => WICBitmapTransformRotate90,
        7 => WICBitmapTransformOptions(WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0),
        8 => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    };
    if t != WICBitmapTransformRotate0 {
        let m = f.CreateBitmapFromSource(&s, WICBitmapCacheOnLoad)?;
        let r = f.CreateBitmapFlipRotator()?;
        r.Initialize(&m, t)?;
        s = r.cast()?
    }
    let (mut w, mut h) = (0, 0);
    s.GetSize(&mut w, &mut h)?;
    let mut v = vec![0u8; (w * h * 4) as usize];
    s.CopyPixels(std::ptr::null(), w * 4, &mut v)?;
    Ok((Img { w, h, v }, ow, oh))
}
/// Saves as PNG, or as JPG when the file name says so.
pub unsafe fn save(i: &Img, path: &str) -> Result<()> {
    let jpg = [".jpg", ".jpeg"].iter().any(|e| path.to_lowercase().ends_with(e));
    let f = wic()?;
    let s = f.CreateStream()?;
    s.InitializeFromFilename(&HSTRING::from(path), 0x40000000)?;
    let e = f.CreateEncoder(if jpg { &GUID_ContainerFormatJpeg } else { &GUID_ContainerFormatPng }, std::ptr::null())?;
    e.Initialize(&s, WICBitmapEncoderNoCache)?;
    let mut c = None;
    e.CreateNewFrame(&mut c, std::ptr::null_mut())?;
    let c = c.ok_or_else(Error::empty)?;
    c.Initialize(None)?;
    c.SetSize(i.w, i.h)?;
    let mut p = GUID_WICPixelFormat24bppBGR;
    c.SetPixelFormat(&mut p)?;
    let stride = (i.w * 3).next_multiple_of(4);
    let mut v = Vec::with_capacity((stride * i.h) as usize);
    for row in i.v.chunks_exact(i.w as usize * 4) {
        v.extend(row.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]));
        v.resize(v.len().next_multiple_of(4), 0);
    }
    c.WritePixels(i.h, stride, &v)?;
    c.Commit()?;
    e.Commit()
}

/// Icon of any file, as shown by File Explorer.
pub fn shell_icon(path: &str, side: i32) -> Option<Vec<u8>> {
    use windows::Win32::{Foundation::SIZE, Graphics::Gdi::*, UI::Shell::*};
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let h = f.GetImage(SIZE { cx: side, cy: side }, SIIGBF_ICONONLY).ok()?;
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: side, biHeight: -side, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut v = vec![0u8; (side * side * 4) as usize];
        let d = GetDC(None);
        let n = GetDIBits(d, h, 0, side as u32, Some(v.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, d);
        let _ = DeleteObject(h.into());
        if n == 0 {
            return None;
        }
        if v.chunks(4).all(|c| c[3] == 0) {
            v.chunks_mut(4).for_each(|c| c[3] = 255)
        }
        Some(v)
    }
}

pub fn upscale2(i: &Img) -> Img {
    let (w, h) = (i.w as usize, i.h as usize);
    let mut v = vec![0u8; w * h * 16];
    for y in 0..h * 2 {
        let (a, b) = (y / 2, (y / 2 + y % 2).min(h - 1));
        for x in 0..w * 2 {
            let (c, d) = (x / 2, (x / 2 + x % 2).min(w - 1));
            for k in 0..4 {
                let p = |y: usize, x: usize| i.v[(y * w + x) * 4 + k] as u32;
                v[(y * w * 2 + x) * 4 + k] = ((p(a, c) + p(a, d) + p(b, c) + p(b, d) + 2) / 4) as u8
            }
        }
    }
    Img { w: i.w * 2, h: i.h * 2, v }
}

pub fn paper(i: &mut Img) {
    let (mut lum, mut a, mut holes) = (0u64, 0u64, 0usize);
    for c in i.v.chunks_exact(4) {
        a += c[3] as u64;
        lum += (c[0] as u64 + c[1] as u64 * 5 + c[2] as u64 * 2) / 8;
        if c[3] < 128 {
            holes += 1
        }
    }
    if a == 0 || holes * 50 < i.v.len() / 4 || lum * 255 / a > 105 {
        return;
    }
    for c in i.v.chunks_exact_mut(4) {
        let q = 255 - c[3] as u32;
        for (k, p) in [0xF7u32, 0xF5, 0xF4].iter().enumerate() {
            c[k] = (c[k] as u32 + p * q / 255).min(255) as u8
        }
        c[3] = 255
    }
}
fn svg_size(t: &str) -> Option<(f32, f32)> {
    let a = t.find("<svg")?;
    let c = &t[a..a + t[a..].find('>')?];
    let at = |n: &str| {
        c.split_once(&format!(" {n}=")).or_else(|| c.split_once(&format!("\n{n}="))).and_then(|x| {
            let q = x.1.chars().next()?;
            x.1[1..].split(q).next().map(String::from)
        })
    };
    let n = |s: String| if s.ends_with('%') { None } else { s.trim_end_matches(|c: char| c.is_alphabetic()).trim().parse::<f32>().ok() };
    if let (Some(w), Some(h)) = (at("width").and_then(n), at("height").and_then(n)) {
        if w > 0. && h > 0. {
            return Some((w, h));
        }
    }
    let v: Vec<f32> = at("viewBox")?.split([' ', ',']).filter_map(|x| x.parse().ok()).collect();
    (v.len() == 4 && v[2] > 0. && v[3] > 0.).then(|| (v[2], v[3]))
}

pub unsafe fn svg(b: &[u8], mw: u32, mh: u32) -> Option<(Img, f32, f32)> {
    use windows::Win32::Graphics::{
        Direct2D::{Common::*, *},
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        Gdi::*,
    };
    let t = std::str::from_utf8(b).ok()?;
    if t.contains("<style") || t.contains("<text") || t.contains("<foreignObject") {
        return None;
    }
    let (w, h) = svg_size(t)?;
    let z = (mw as f32 / w).min(mh as f32 / h).min(if w.max(h) < 200. { 480. / w.max(h) } else { 4. });
    let (pw, ph) = (((w * z) as u32).max(1), ((h * z) as u32).max(1));
    let dc = CreateCompatibleDC(None);
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: pw as i32, biHeight: -(ph as i32), biPlanes: 1, biBitCount: 32, ..Default::default() },
        ..Default::default()
    };
    let mut p = std::ptr::null_mut();
    let m = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut p, None, 0).ok()?;
    SelectObject(dc, m.into());
    let r = (|| -> Result<Vec<u8>> {
        let f: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let g = f.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.,
            dpiY: 96.,
            ..Default::default()
        })?;
        g.BindDC(dc, &windows::Win32::Foundation::RECT { left: 0, top: 0, right: pw as i32, bottom: ph as i32 })?;
        let c: ID2D1DeviceContext5 = g.cast()?;
        let s = windows::Win32::UI::Shell::SHCreateMemStream(Some(b)).ok_or_else(Error::empty)?;
        let d = c.CreateSvgDocument(&s, D2D_SIZE_F { width: w, height: h })?;
        c.BeginDraw();
        c.Clear(Some(&Default::default()));
        c.SetTransform(&windows_numerics::Matrix3x2::scale(z, z));
        c.DrawSvgDocument(&d);
        c.EndDraw(None, None)?;
        let _ = GdiFlush();
        Ok(std::slice::from_raw_parts(p as *const u8, (pw * ph * 4) as usize).to_vec())
    })();
    let _ = DeleteDC(dc);
    let _ = DeleteObject(m.into());
    let v = r.ok()?;
    if v.iter().all(|x| *x == 0) {
        return None;
    }
    Some((Img { w: pw, h: ph, v }, w, h))
}

pub unsafe fn thumbnail(path: &str) -> Option<Img> {
    use windows::Win32::{Foundation::SIZE, Graphics::Gdi::*, UI::Shell::*};
    let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
    let b = f.GetImage(SIZE { cx: 1024, cy: 1024 }, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK).ok()?;
    let mut i = BITMAP::default();
    GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut i as *mut _ as _));
    let (w, h) = (i.bmWidth, i.bmHeight.abs());
    let r = (w > 32 && h > 32).then(|| {
        let mut v = vec![0u8; (w * h * 4) as usize];
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let d = CreateCompatibleDC(None);
        GetDIBits(d, b, 0, h as u32, Some(v.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        let _ = DeleteDC(d);
        if v.chunks_exact(4).all(|c| c[3] == 0) {
            v.chunks_exact_mut(4).for_each(|c| c[3] = 255)
        }
        Img { w: w as u32, h: h as u32, v }
    });
    let _ = DeleteObject(b.into());
    r
}
fn recognize(i: &Img) -> Result<(windows::Media::Ocr::OcrResult, f32)> {
    let m = OcrEngine::MaxImageDimension()?;
    let g;
    let (i, z) = if i.w.max(i.h) * 2 <= m && i.w.max(i.h) < 1600 {
        g = upscale2(i);
        (&g, 2.)
    } else {
        (i, 1.)
    };
    let d = DataWriter::new()?;
    d.WriteBytes(&i.v)?;
    let b = SoftwareBitmap::CreateCopyFromBuffer(&d.DetachBuffer()?, BitmapPixelFormat::Bgra8, i.w as i32, i.h as i32)?;
    let e = OcrEngine::TryCreateFromUserProfileLanguages().or_else(|_| OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(h!("en-US"))?))?;
    Ok((e.RecognizeAsync(&b)?.join()?, z))
}
pub fn text(i: &Img) -> Result<String> {
    let r = recognize(i)?.0;
    let mut s = String::new();
    for l in r.Lines()? {
        s += &l.Text()?.to_string();
        s += "\r\n"
    }
    Ok(s.trim_end().into())
}
pub fn words(i: &Img) -> Result<Vec<crate::pii::Word>> {
    let (r, z) = recognize(i)?;
    let mut v = vec![];
    for (n, l) in r.Lines()?.into_iter().enumerate() {
        for p in l.Words()? {
            let c = p.BoundingRect()?;
            v.push(crate::pii::Word { t: p.Text()?.to_string(), x: c.X / z, y: c.Y / z, w: c.Width / z, h: c.Height / z, line: n })
        }
    }
    Ok(v)
}
#[cfg(test)]
mod t {
    use super::*;
    #[test]
    fn svg_sizes() {
        assert_eq!(svg_size("<svg xmlns=\"x\" viewBox=\"0 0 24 12\">"), Some((24., 12.)));
        assert_eq!(svg_size("<svg width='30px' height='10' >"), Some((30., 10.)));
        assert_eq!(svg_size("<svg width=\"100%\" height=\"100%\" viewBox=\"0,0,5,6\">"), Some((5., 6.)));
        unsafe {
            let (i, w, _) =
                svg(b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><rect width=\"5\" height=\"10\" fill=\"#ff0000\"/></svg>", 1000, 1000)
                    .unwrap();
            assert_eq!((w, i.w, &i.v[..4], i.v[(i.w as usize - 1) * 4 + 3]), (10., 480, &[0u8, 0, 255, 255][..], 0));
        }
    }
    #[test]
    fn light_paper() {
        let mut n = Img { w: 2, h: 1, v: vec![0, 0, 0, 255, 0, 0, 0, 0] };
        paper(&mut n);
        assert_eq!(n.v[..], [0, 0, 0, 255, 0xF7, 0xF5, 0xF4, 255]);
        let mut b = Img { w: 2, h: 1, v: vec![255, 255, 255, 255, 0, 0, 0, 0] };
        paper(&mut b);
        assert_eq!(b.v[7], 0);
    }
    #[test]
    fn ocr_sample() {
        let Ok(f) = std::env::var("FOTO_TEXTO") else { return };
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let i = open_file(&f, 4000, 4000).unwrap().0;
            let t = std::time::Instant::now();
            let s = text(&i).unwrap();
            println!("LEIDO en {:?}: {s}", t.elapsed());
            assert!(s.contains("Año"));
        }
    }
}

pub unsafe fn gif(path: &str) -> Result<Vec<(Img, u32)>> {
    let f = wic()?;
    let d = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
    let number = |m: &IWICMetadataQueryReader, n: PCWSTR| {
        let mut p = PROPVARIANT::default();
        m.GetMetadataByName(n, &mut p).ok().and_then(|_| u32::try_from(&p).ok()).unwrap_or(0)
    };
    let g = d.GetMetadataQueryReader()?;
    let (w, h, n) = (number(&g, w!("/logscrdesc/Width")), number(&g, w!("/logscrdesc/Height")), d.GetFrameCount()?);
    if n < 2 || w == 0 || h == 0 || w as u64 * h as u64 * 4 * n as u64 > 160_000_000 {
        return Err(Error::empty());
    }
    let mut l = vec![0u8; (w * h * 4) as usize];
    let mut v = vec![];
    for i in 0..n {
        let c = d.GetFrame(i)?;
        let m = c.GetMetadataQueryReader()?;
        let (x, y, t, q) =
            (number(&m, w!("/imgdesc/Left")), number(&m, w!("/imgdesc/Top")), number(&m, w!("/grctlext/Delay")), number(&m, w!("/grctlext/Disposal")));
        let k = f.CreateFormatConverter()?;
        k.Initialize(&c, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0., WICBitmapPaletteTypeCustom)?;
        let (mut a, mut b) = (0, 0);
        k.GetSize(&mut a, &mut b)?;
        let mut z = vec![0u8; (a * b * 4) as usize];
        k.CopyPixels(std::ptr::null(), a * 4, &mut z)?;
        let prev = (q == 3).then(|| l.clone());
        let draw = |l: &mut Vec<u8>, erase: bool| {
            for r in 0..b.min(h.saturating_sub(y)) {
                for s in 0..a.min(w.saturating_sub(x)) {
                    let (o, p) = (((r * a + s) * 4) as usize, (((r + y) * w + s + x) * 4) as usize);
                    if erase {
                        l[p..p + 4].fill(0)
                    } else if z[o + 3] > 0 {
                        l[p..p + 4].copy_from_slice(&z[o..o + 4])
                    }
                }
            }
        };
        draw(&mut l, false);
        v.push((Img { w, h, v: l.clone() }, if t < 2 { 100 } else { t * 10 }));
        if q == 2 {
            draw(&mut l, true)
        }
        if let Some(a) = prev {
            l = a
        }
    }
    Ok(v)
}
