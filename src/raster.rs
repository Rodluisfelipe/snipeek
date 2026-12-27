//! Image formats Windows has no decoder for. Every function takes the whole file and returns premultiplied BGRA.
use crate::image::Img;

struct Reader<'a>(&'a [u8], usize);
impl Reader<'_> {
    fn u8(&mut self) -> Option<u8> {
        self.1 += 1;
        self.0.get(self.1 - 1).copied()
    }
    fn be16(&mut self) -> Option<usize> {
        Some((self.u8()? as usize) << 8 | self.u8()? as usize)
    }
    fn be32(&mut self) -> Option<usize> {
        Some(self.be16()? << 16 | self.be16()?)
    }
}
fn le16(d: &[u8], i: usize) -> Option<usize> {
    Some(*d.get(i)? as usize | (*d.get(i + 1)? as usize) << 8)
}

/// Builds an image from a function that gives red, green, blue and alpha.
fn build(w: usize, h: usize, mut f: impl FnMut(usize, usize) -> [u8; 4]) -> Option<Img> {
    if w == 0 || h == 0 || w.checked_mul(h)? > 120_000_000 {
        return None;
    }
    let mut v = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let [r, g, b, a] = f(x, y);
            let m = |c: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
            v.extend([m(b), m(g), m(r), a]);
        }
    }
    Some(Img { w: w as u32, h: h as u32, v })
}

pub fn decode(ext: &str, d: &[u8]) -> Option<Img> {
    match ext {
        "tga" | "icb" | "vda" | "vst" => tga(d),
        "ppm" | "pgm" | "pbm" | "pnm" => pnm(d),
        "qoi" => qoi(d),
        "pcx" => pcx(d),
        "hdr" | "rgbe" => hdr(d),
        "psd" | "psb" => psd(d),
        "ff" => farbfeld(d),
        "dds" => dds(d),
        _ => None,
    }
}

fn tga(d: &[u8]) -> Option<Img> {
    let (kind, w, h, bits, flags) = (*d.get(2)?, le16(d, 12)?, le16(d, 14)?, *d.get(16)? as usize, *d.get(17)?);
    let (first, colors, depth) = (le16(d, 3)?, le16(d, 5)?, *d.get(7)? as usize);
    let map = 18 + d[0] as usize;
    let mut i = map + if d[1] == 1 { colors * depth.div_ceil(8) } else { 0 };
    let size = bits.div_ceil(8);
    let total = w.checked_mul(h)?;
    if !matches!(kind & 7, 1..=3) || !(1..=4).contains(&size) || total > 120_000_000 {
        return None;
    }
    let pixel = |p: &[u8], n: usize| match n {
        1 => [p[0], p[0], p[0], 255],
        2 => {
            let v = p[0] as u16 | (p[1] as u16) << 8;
            let c = |s: u16| ((v >> s & 31) * 255 / 31) as u8;
            [c(10), c(5), c(0), 255]
        }
        3 => [p[2], p[1], p[0], 255],
        _ => [p[2], p[1], p[0], if flags & 15 == 0 { 255 } else { p[3] }],
    };
    let color = |p: &[u8]| {
        if kind & 7 == 1 {
            let n = depth.div_ceil(8);
            let k = map + (p[0] as usize).saturating_sub(first) * n;
            d.get(k..k + n).filter(|_| (1..=4).contains(&n)).map_or([0, 0, 0, 255], |p| pixel(p, n))
        } else {
            pixel(p, size)
        }
    };
    let mut v = Vec::with_capacity(total);
    while v.len() < total {
        if kind & 8 == 0 {
            v.push(color(d.get(i..i + size)?));
            i += size;
            continue;
        }
        let c = *d.get(i)? as usize;
        let n = (c & 127) + 1;
        i += 1;
        if c > 127 {
            let p = color(d.get(i..i + size)?);
            v.extend(std::iter::repeat_n(p, n));
            i += size
        } else {
            for _ in 0..n {
                v.push(color(d.get(i..i + size)?));
                i += size
            }
        }
    }
    build(w, h, |x, y| {
        let y = if flags & 32 == 0 { h - 1 - y } else { y };
        v[y * w + if flags & 16 == 0 { x } else { w - 1 - x }]
    })
}

fn pnm(d: &[u8]) -> Option<Img> {
    let kind = (*d.get(1)?).checked_sub(b'0')?;
    if d[0] != b'P' || !(1..=6).contains(&kind) {
        return None;
    }
    let mut i = 2;
    // `packed` reads one character at a time, because plain bitmaps may leave out the spaces
    let next = |i: &mut usize, packed: bool| -> Option<usize> {
        loop {
            match d.get(*i)? {
                b'#' => {
                    while *d.get(*i)? != b'\n' {
                        *i += 1
                    }
                }
                c if c.is_ascii_whitespace() => *i += 1,
                _ => break,
            }
        }
        let a = *i;
        while d.get(*i).is_some_and(|c| c.is_ascii_digit()) && (!packed || *i == a) {
            *i += 1
        }
        std::str::from_utf8(&d[a..*i]).ok()?.parse().ok()
    };
    let (w, h) = (next(&mut i, false)?, next(&mut i, false)?);
    let max = if kind % 3 == 1 { 1 } else { next(&mut i, false)?.clamp(1, 65535) };
    let n = if kind % 3 == 0 { 3 } else { 1 };
    let total = w.checked_mul(h)?;
    if total > 120_000_000 {
        return None;
    }
    let mut v = vec![];
    if kind <= 3 {
        for _ in 0..total * n {
            v.push((next(&mut i, kind == 1)? * 255 / max) as u8)
        }
    } else {
        i += 1;
        if kind == 4 {
            let row = w.div_ceil(8);
            for k in 0..total {
                v.push(if d.get(i + k / w * row + k % w / 8)? >> (7 - k % w % 8) & 1 == 1 { 255 } else { 0 })
            }
        } else if max > 255 {
            v.extend(d.get(i..i + total * n * 2)?.chunks_exact(2).map(|c| ((c[0] as usize * 256 + c[1] as usize) * 255 / max) as u8))
        } else {
            v.extend(d.get(i..i + total * n)?.iter().map(|c| (*c as usize * 255 / max).min(255) as u8))
        }
    }
    build(w, h, |x, y| {
        let k = (y * w + x) * n;
        if n == 3 {
            [v[k], v[k + 1], v[k + 2], 255]
        } else {
            let c = if kind % 3 == 1 { 255 - v[k] } else { v[k] };
            [c, c, c, 255]
        }
    })
}

fn qoi(d: &[u8]) -> Option<Img> {
    if !d.starts_with(b"qoif") {
        return None;
    }
    let mut r = Reader(d, 4);
    let (w, h) = (r.be32()?, r.be32()?);
    r.1 = 14;
    let total = w.checked_mul(h).filter(|n| *n <= 120_000_000)?;
    let (mut p, mut seen, mut v) = ([0u8, 0, 0, 255], [[0u8; 4]; 64], Vec::with_capacity(total));
    while v.len() < total {
        let b = r.u8()?;
        let mut run = 1;
        match b {
            0xFE => p = [r.u8()?, r.u8()?, r.u8()?, p[3]],
            0xFF => p = [r.u8()?, r.u8()?, r.u8()?, r.u8()?],
            0..=63 => p = seen[b as usize],
            64..=127 => {
                for (k, s) in [4, 2, 0].into_iter().enumerate() {
                    p[k] = p[k].wrapping_add(b >> s & 3).wrapping_sub(2)
                }
            }
            128..=191 => {
                let (g, c) = ((b & 63).wrapping_sub(32), r.u8()?);
                p[0] = p[0].wrapping_add(g).wrapping_add(c >> 4).wrapping_sub(8);
                p[1] = p[1].wrapping_add(g);
                p[2] = p[2].wrapping_add(g).wrapping_add(c & 15).wrapping_sub(8)
            }
            _ => run = (b & 63) as usize + 1,
        }
        seen[(p[0] as usize * 3 + p[1] as usize * 5 + p[2] as usize * 7 + p[3] as usize * 11) % 64] = p;
        v.extend(std::iter::repeat_n(p, run));
    }
    build(w, h, |x, y| v[y * w + x])
}

fn pcx(d: &[u8]) -> Option<Img> {
    if *d.first()? != 10 {
        return None;
    }
    let (bits, planes, row) = (*d.get(3)? as usize, *d.get(65)? as usize, le16(d, 66)?);
    let (w, h) = ((le16(d, 8)? + 1).checked_sub(le16(d, 4)?)?, (le16(d, 10)? + 1).checked_sub(le16(d, 6)?)?);
    let total = row.checked_mul(planes)?.checked_mul(h).filter(|n| *n < 400_000_000)?;
    if !matches!((bits, planes), (8, 1) | (8, 3) | (8, 4) | (1, 1..=4)) || row * 8 < w * bits {
        return None;
    }
    let (mut v, mut i) = (Vec::with_capacity(total), 128);
    while v.len() < total {
        let c = *d.get(i)?;
        i += 1;
        if c >= 0xC0 && d[2] == 1 {
            v.extend(std::iter::repeat_n(*d.get(i)?, (c & 63) as usize));
            i += 1
        } else {
            v.push(c)
        }
    }
    let palette = if bits == 8 { d.get(d.len().checked_sub(768)?..)? } else { d.get(16..64)? };
    build(w, h, |x, y| {
        let at = |p: usize| v[(y * planes + p) * row + if bits == 8 { x } else { x / 8 }];
        if bits == 8 && planes >= 3 {
            return [at(0), at(1), at(2), 255];
        }
        let k = if bits == 8 { at(0) as usize } else { (0..planes).map(|p| ((at(p) >> (7 - x % 8) & 1) as usize) << p).sum() };
        if bits == 1 && planes == 1 {
            let c = if k == 1 { 255 } else { 0 };
            return [c, c, c, 255];
        }
        [palette[k * 3], palette[k * 3 + 1], palette[k * 3 + 2], 255]
    })
}

fn hdr(d: &[u8]) -> Option<Img> {
    if !d.starts_with(b"#?") {
        return None;
    }
    let mut i = d.windows(2).position(|x| x == b"\n\n")? + 2;
    let end = i + d[i..].iter().position(|c| *c == b'\n')?;
    let line: Vec<&str> = std::str::from_utf8(&d[i..end]).ok()?.split(' ').collect();
    let ["-Y", h, "+X", w] = line[..] else { return None };
    let (w, h): (usize, usize) = (w.parse().ok()?, h.parse().ok()?);
    if w.checked_mul(h)? > 60_000_000 {
        return None;
    }
    i = end + 1;
    let mut v = Vec::with_capacity(w * h);
    for _ in 0..h {
        let p = d.get(i..i + 4)?;
        if p[0] != 2 || p[1] != 2 || (p[2] as usize) << 8 | p[3] as usize != w {
            for _ in 0..w {
                v.push(<[u8; 4]>::try_from(d.get(i..i + 4)?).ok()?);
                i += 4
            }
            continue;
        }
        i += 4;
        let start = v.len();
        v.resize(start + w, [0; 4]);
        for c in 0..4 {
            let mut x = 0;
            while x < w {
                let n = *d.get(i)? as usize;
                i += 1;
                let same = n > 128;
                for _ in 0..if same { n - 128 } else { n } {
                    v.get_mut(start + x)?[c] = *d.get(i)?;
                    x += 1;
                    i += !same as usize
                }
                i += same as usize;
                if n == 0 {
                    return None;
                }
            }
        }
    }
    build(w, h, |x, y| {
        let p = v[y * w + x];
        let f = 2f32.powi(p[3] as i32 - 136);
        // Reinhard tone mapping and the usual 2.2 gamma
        let c = |c: u8| {
            let l = c as f32 * f * 1.4;
            ((l / (1. + l) * 1.25).min(1.).powf(1. / 2.2) * 255.) as u8
        };
        [c(p[0]), c(p[1]), c(p[2]), 255]
    })
}

/// Textures without compression. Windows itself opens the compressed ones.
fn dds(d: &[u8]) -> Option<Img> {
    let n = |i: usize| Some(le16(d, i)? | le16(d, i + 2)? << 16);
    let (h, w, bits, alpha) = (n(12)?, n(16)?, n(88)?, n(104)?);
    if !d.starts_with(b"DDS ") || n(80)? & 0x40 == 0 || !matches!(bits, 24 | 32) {
        return None;
    }
    let size = bits / 8;
    let shift = |i: usize| n(i).map(|m| m.trailing_zeros() as usize / 8 % 4);
    let (r, g, b) = (shift(92)?, shift(96)?, shift(100)?);
    let v = d.get(128..128 + w.checked_mul(h)?.checked_mul(size)?)?;
    build(w, h, |x, y| {
        let p = &v[(y * w + x) * size..];
        [p[r], p[g], p[b], if alpha != 0 && size == 4 { p[alpha.trailing_zeros() as usize / 8 % 4] } else { 255 }]
    })
}

fn farbfeld(d: &[u8]) -> Option<Img> {
    if !d.starts_with(b"farbfeld") {
        return None;
    }
    let mut r = Reader(d, 8);
    let (w, h) = (r.be32()?, r.be32()?);
    let v = d.get(16..16 + w.checked_mul(h)?.checked_mul(8)?)?;
    build(w, h, |x, y| std::array::from_fn(|k| v[(y * w + x) * 8 + k * 2]))
}

/// The flattened picture Photoshop keeps at the end of the file.
fn psd(d: &[u8]) -> Option<Img> {
    if !d.starts_with(b"8BPS") {
        return None;
    }
    let mut r = Reader(d, 4);
    let big = r.be16()? == 2;
    r.1 = 12;
    let (channels, h, w, depth, mode) = (r.be16()?, r.be32()?, r.be32()?, r.be16()?, r.be16()?);
    let colors = r.be32()?;
    let palette = r.1;
    r.1 += colors;
    let n = r.be32()?;
    r.1 += n;
    let layers = if big { r.be32()? << 32 | r.be32()? } else { r.be32()? };
    // A negative layer count means the first extra channel holds the transparency
    let clear = layers > 8 && d.get(r.1 + if big { 8 } else { 4 }).is_some_and(|b| b & 0x80 != 0);
    r.1 = r.1.checked_add(layers)?;
    let packed = r.be16()?;
    let bytes = depth / 8;
    let base = match mode {
        1 | 2 | 8 => 1,
        3 | 9 => 3,
        4 => 4,
        _ => return None,
    };
    let used = channels.min(base + clear as usize);
    if !matches!(depth, 8 | 16) || channels < base || w.checked_mul(h)? > 120_000_000 || packed > 1 {
        return None;
    }
    let mut v = vec![0u8; w * h * used];
    if packed == 0 {
        for k in 0..w * h * used {
            v[k] = *d.get(r.1 + k * bytes)?
        }
    } else {
        let rows = channels * h;
        let mut i = r.1 + rows * if big { 4 } else { 2 };
        for row in 0..used * h {
            let len = if big { r.be32()? } else { r.be16()? };
            let src = d.get(i..i + len)?;
            i += len;
            let (mut p, mut x) = (0, 0);
            while p < len && x < w * bytes {
                let c = src[p] as i8;
                p += 1;
                let n = if c >= 0 { c as usize + 1 } else { 1 - c as isize as usize };
                if c == -128 {
                    continue;
                }
                for _ in 0..n {
                    if x < w * bytes && x % bytes == 0 {
                        v[row * w + x / bytes] = *src.get(p)?
                    }
                    x += 1;
                    p += (c >= 0) as usize
                }
                p += (c < 0) as usize
            }
        }
    }
    let plane = w * h;
    build(w, h, |x, y| {
        let at = |c: usize| v[c * plane + y * w + x];
        let a = if used > base { at(base) } else { 255 };
        // The picture is stored over white, so the white has to be removed again
        let u = |c: u8| if a == 0 { 0 } else { ((c as i32 - 255 + a as i32) * 255 / a as i32).clamp(0, 255) as u8 };
        match mode {
            2 if colors >= 768 => {
                let k = palette + at(0) as usize;
                [d[k], d[k + 256], d[k + 512], 255]
            }
            1 | 2 | 8 => [u(at(0)), u(at(0)), u(at(0)), a],
            3 => [u(at(0)), u(at(1)), u(at(2)), a],
            4 => {
                let k = at(3) as u32;
                let m = |c: u8| (c as u32 * k / 255) as u8;
                [m(at(0)), m(at(1)), m(at(2)), 255]
            }
            _ => lab(at(0), at(1), at(2)),
        }
    })
}
fn lab(l: u8, a: u8, b: u8) -> [u8; 4] {
    let y = (l as f32 / 2.55 + 16.) / 116.;
    let f = |t: f32| if t > 0.2069 { t * t * t } else { (t - 0.1379) / 7.787 };
    let (x, y, z) = (0.9642 * f(y + (a as f32 - 128.) / 500.), f(y), 0.8249 * f(y - (b as f32 - 128.) / 200.));
    let g = |c: f32| (if c <= 0.0031 { 12.92 * c } else { 1.055 * c.powf(1. / 2.4) - 0.055 } * 255.).clamp(0., 255.) as u8;
    [g(3.1339 * x - 1.6169 * y - 0.4906 * z), g(-0.9788 * x + 1.9161 * y + 0.0335 * z), g(0.0719 * x - 0.229 * y + 1.4052 * z), 255]
}

/// Largest JPEG stored inside a camera RAW file, which is the picture the camera itself showed.
pub fn largest_jpeg(d: &[u8]) -> Option<&[u8]> {
    let mut best: Option<(usize, usize, usize)> = None;
    let mut i = 0;
    while let Some(k) = d.get(i..)?.windows(4).position(|x| x[..3] == [0xFF, 0xD8, 0xFF] && x[3] >= 0xC0) {
        let a = i + k;
        i = a + 3;
        if let Some((pixels, end)) = jpeg_extent(d, a) {
            if best.is_none_or(|b| pixels > b.2) {
                best = Some((a, end, pixels))
            }
            i = end
        }
    }
    best.filter(|b| b.2 > 60_000).map(|b| &d[b.0..b.1])
}
fn jpeg_extent(d: &[u8], a: usize) -> Option<(usize, usize)> {
    let (mut i, mut pixels) = (a + 2, 0);
    loop {
        while *d.get(i)? != 0xFF || *d.get(i + 1)? == 0xFF {
            i += 1;
            if i > a + 2 + (1 << 27) {
                return None;
            }
        }
        let m = d[i + 1];
        if m == 0xD9 {
            return Some((pixels, i + 2));
        }
        let len = (*d.get(i + 2)? as usize) << 8 | *d.get(i + 3)? as usize;
        match m {
            0xC0..=0xC2 => pixels = le_be(d, i + 5)? * le_be(d, i + 7)?,
            // Lossless JPEG is the raw sensor data, not a picture
            0xC3 => return None,
            0xDA => {
                i += 2 + len;
                i += d.get(i..)?.windows(2).position(|x| x[0] == 0xFF && x[1] != 0 && !(0xD0..=0xD7).contains(&x[1]))?;
                continue;
            }
            0xD0..=0xD8 | 0x01 | 0x00 => {
                i += 2;
                continue;
            }
            _ => {}
        }
        i += 2 + len
    }
}
fn le_be(d: &[u8], i: usize) -> Option<usize> {
    Some((*d.get(i)? as usize) << 8 | *d.get(i + 1)? as usize)
}

/// Biggest PNG or JPEG 2000 inside a macOS icon.
pub fn icns(d: &[u8]) -> Option<&[u8]> {
    let mut r = Reader(d, 8);
    let mut best: Option<&[u8]> = None;
    if !d.starts_with(b"icns") {
        return None;
    }
    while r.1 + 8 <= d.len() {
        r.1 += 4;
        let n = r.be32()?.checked_sub(8)?;
        let Some(b) = d.get(r.1..r.1 + n) else { break };
        if b.starts_with(b"\x89PNG") && best.is_none_or(|x| b.len() > x.len()) {
            best = Some(b)
        }
        r.1 += n
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    fn px(i: &Img, x: usize, y: usize) -> [u8; 4] {
        i.v[(y * i.w as usize + x) * 4..][..4].try_into().unwrap()
    }
    #[test]
    fn netpbm() {
        let i = pnm(b"P6 # comment\n2 1\n255\n\xff\x00\x00\x00\x00\xff").unwrap();
        assert_eq!((px(&i, 0, 0), px(&i, 1, 0)), ([0, 0, 255, 255], [255, 0, 0, 255]));
        let i = pnm(b"P1\n3 1\n101").unwrap();
        assert_eq!((px(&i, 0, 0)[0], px(&i, 1, 0)[0]), (0, 255));
        assert!(pnm(b"P6 9 9 255\nxx").is_none());
        assert_eq!(px(&pnm(b"P4 2 1\n\x40").unwrap(), 1, 0)[0], 0);
    }
    #[test]
    fn targa() {
        let mut d = vec![0u8; 18];
        (d[2], d[12], d[14], d[16]) = (10, 3, 1, 24);
        d.extend([0x81, 1, 2, 3, 0x00, 4, 5, 6]);
        let i = tga(&d).unwrap();
        assert_eq!((px(&i, 1, 0), px(&i, 2, 0)), ([1, 2, 3, 255], [4, 5, 6, 255]));
        assert!(tga(&d[..20]).is_none());
    }
    #[test]
    fn qoi_ops() {
        let mut d = b"qoif\0\0\0\x03\0\0\0\x01\x04\0".to_vec();
        d.extend([0xFE, 10, 20, 30, 0x40 | 0b111010, 0xC0]);
        let i = qoi(&d).unwrap();
        assert_eq!((px(&i, 0, 0), px(&i, 1, 0), px(&i, 2, 0)), ([30, 20, 10, 255], [30, 20, 11, 255], [30, 20, 11, 255]));
    }
    #[test]
    fn photoshop() {
        let mut d = b"8BPS\0\x01\0\0\0\0\0\0\0\x03\0\0\0\x01\0\0\0\x02\0\x08\0\x03".to_vec();
        d.extend([0; 12]);
        d.extend([0, 0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(px(&psd(&d).unwrap(), 1, 0), [6, 4, 2, 255]);
        d.truncate(38);
        d.extend([0, 1, 0, 2, 0, 3, 0, 2, 255, 9, 1, 3, 4, 255, 5]);
        assert_eq!(px(&psd(&d).unwrap(), 1, 0), [5, 4, 9, 255]);
    }
    #[test]
    fn raw_jpeg() {
        let j = |w: u8| [&[0xFF, 0xD8, 0xFF, 0xC0, 0, 7, 8, 4, 0, w, 0][..], &[0xFF, 0xDA, 0, 2, 1, 0xFF, 0, 2, 0xFF, 0xD9]].concat();
        let d = [b"II*\0".to_vec(), j(1), vec![7; 9], j(4), vec![1]].concat();
        assert_eq!(largest_jpeg(&d).unwrap(), j(4));
    }
}
