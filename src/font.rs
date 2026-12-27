//! Font files: a sheet with the alphabet at several sizes, without installing the font.
use crate::{i18n::t, image::Img};
use windows::{
    core::*,
    Win32::{Foundation::*, Graphics::Gdi::*},
};

fn be(d: &[u8], i: usize, n: usize) -> Option<usize> {
    Some(d.get(i..i.checked_add(n)?)?.iter().fold(0, |a, c| a << 8 | *c as usize))
}
/// WOFF is a TrueType font whose tables are compressed one by one.
fn unpack_woff(d: &[u8]) -> Option<Vec<u8>> {
    let n = be(d, 12, 2)?;
    let mut o = d.get(4..8)?.to_vec();
    o.extend((n as u16).to_be_bytes());
    o.extend([0; 6]);
    let mut at = 12 + n * 16;
    let mut body = vec![];
    for k in 0..n {
        let e = 44 + k * 20;
        let (from, packed, len) = (be(d, e + 4, 4)?, be(d, e + 8, 4)?, be(d, e + 12, 4)?);
        let b = d.get(from..from.checked_add(packed)?)?;
        let b = if packed < len { miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(b, 40_000_000).ok()? } else { b.to_vec() };
        o.extend(&d[e..e + 4]);
        o.extend(&d[e + 16..e + 20]);
        o.extend((at as u32).to_be_bytes());
        o.extend((b.len() as u32).to_be_bytes());
        at += b.len().next_multiple_of(4);
        body.extend(&b);
        body.resize(body.len().next_multiple_of(4), 0)
    }
    o.extend(body);
    Some(o)
}
/// Offset of a table inside the font.
fn table(d: &[u8], tag: &[u8; 4]) -> Option<usize> {
    let base = if d.starts_with(b"ttcf") { be(d, 12, 4)? } else { 0 };
    (0..be(d, base + 4, 2)?).map(|k| base + 12 + k * 16).find(|e| d.get(*e..e + 4) == Some(tag)).and_then(|e| be(d, e + 8, 4))
}
/// Family name, full name, weight and whether it is italic.
fn names(d: &[u8]) -> Option<(String, String, i32, bool)> {
    let n = table(d, b"name")?;
    let texts = n + be(d, n + 4, 2)?;
    let find = |id: usize| {
        let mut v: Vec<(bool, String)> = (0..be(d, n + 2, 2)?)
            .filter_map(|k| {
                let e = n + 6 + k * 12;
                if be(d, e, 2)? != 3 || be(d, e + 6, 2)? != id {
                    return None;
                }
                let a = texts + be(d, e + 10, 2)?;
                let b = d.get(a..a + be(d, e + 8, 2)?)?;
                Some((be(d, e + 4, 2)? != 0x409, String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>())))
            })
            .collect();
        v.sort_by_key(|x| x.0);
        v.into_iter().next().map(|x| x.1)
    };
    let family = find(1)?;
    let os2 = table(d, b"OS/2");
    let weight = os2.and_then(|o| be(d, o + 4, 2)).unwrap_or(400) as i32;
    let italic = os2.and_then(|o| be(d, o + 62, 2)).is_some_and(|f| f & 1 == 1);
    Some((family.clone(), find(4).unwrap_or(family), weight, italic))
}

/// The sheet and the full name of the font.
pub unsafe fn sheet(d: &[u8]) -> Option<(Img, String)> {
    let woff = if d.starts_with(b"wOFF") { Some(unpack_woff(d)?) } else { None };
    let d = woff.as_deref().unwrap_or(d);
    let (family, full, weight, italic) = names(d)?;
    let mut n = 0;
    let loaded = AddFontMemResourceEx(d.as_ptr() as _, d.len() as u32, None, &mut n);
    if loaded.is_invalid() {
        return None;
    }
    let (w, h) = (1500, 1060);
    let dc = CreateCompatibleDC(None);
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
        ..Default::default()
    };
    let mut p = std::ptr::null_mut();
    let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut p, None, 0).ok()?;
    let old = SelectObject(dc, bmp.into());
    let px = std::slice::from_raw_parts_mut(p as *mut u8, (w * h * 4) as usize);
    px.chunks_exact_mut(4).for_each(|c| c.copy_from_slice(&[0xF7, 0xF5, 0xF4, 255]));
    SetBkMode(dc, TRANSPARENT);
    let pangram = t("pangram");
    let lines = [
        (110, full.as_str()),
        (58, "ABCDEFGHIJKLMNÑOPQRSTUVWXYZ"),
        (58, "abcdefghijklmnñopqrstuvwxyz"),
        (58, "0123456789  $€ & @ # % ¿?¡! ( ) { }"),
        (66, pangram),
        (54, pangram),
        (36, pangram),
        (26, pangram),
        (20, pangram),
    ];
    let mut y = 40;
    for (size, s) in lines {
        let f = CreateFontW(
            -size,
            0,
            0,
            0,
            weight,
            italic as u32,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            &HSTRING::from(family.as_str()),
        );
        let before = SelectObject(dc, f.into());
        SetTextColor(dc, COLORREF(0x2A1C1A));
        let mut r = RECT { left: 60, top: y, right: w - 40, bottom: h };
        let mut v: Vec<u16> = s.encode_utf16().collect();
        DrawTextW(dc, &mut v, &mut r, DT_NOPREFIX | DT_SINGLELINE | DT_END_ELLIPSIS);
        SelectObject(dc, before);
        let _ = DeleteObject(f.into());
        y += size * 13 / 10 + 14
    }
    let _ = GdiFlush();
    // Only the part that was used
    let h = (y + 20).min(h);
    let mut v = px[..(w * h * 4) as usize].to_vec();
    v.chunks_exact_mut(4).for_each(|c| c[3] = 255);
    SelectObject(dc, old);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(dc);
    let _ = RemoveFontMemResourceEx(loaded);
    Some((Img { w: w as u32, h: h as u32, v }, full))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_fonts() {
        for (f, name) in [("arial.ttf", "Arial"), ("consolai.ttf", "Consolas Italic")] {
            let Ok(d) = std::fs::read(format!("C:\\Windows\\Fonts\\{f}")) else { continue };
            assert_eq!(names(&d).unwrap().1, name);
            let (i, _) = unsafe { sheet(&d) }.unwrap();
            assert!(i.v.chunks_exact(4).filter(|c| c[0] < 100).count() > 5000);
        }
        assert!(names(b"nothing here").is_none());
    }
}
