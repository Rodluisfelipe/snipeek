//! Text of old Office files (.doc, .xls, .ppt, .msg), OpenDocument, RTF, e-mail, e-books and web pages.
use crate::{
    docs::{attr, entry, format_number, is_tag, parse_format, tags, unescape, Mark, NumFmt},
    i18n::tf,
    preview::decode_text,
};
use std::collections::HashMap;

fn u16_at(d: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(i..i.checked_add(2)?)?.try_into().ok()?) as usize)
}
fn u32_at(d: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(i..i.checked_add(4)?)?.try_into().ok()?) as usize)
}
fn utf16(b: &[u8]) -> String {
    String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
}
/// Western Windows text, one byte per letter.
fn cp1252(b: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '€', ' ', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', ' ', 'Ž', ' ', ' ', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', ' ',
        'ž', 'Ÿ',
    ];
    b.iter().map(|c| if (128..160).contains(c) { HIGH[*c as usize - 128] } else { *c as char }).collect()
}
fn tidy(mut s: String) -> String {
    while s.contains("\n\n\n") {
        s = s.replace("\n\n\n", "\n\n")
    }
    s.trim().into()
}

// ---- OLE containers ----

/// Streams in the first level of an OLE file.
fn ole(d: &[u8]) -> Option<HashMap<String, Vec<u8>>> {
    if !d.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        return None;
    }
    let size = 1usize << u16_at(d, 30)?.clamp(7, 16);
    let sector = |n: usize| n.checked_add(1).and_then(|n| n.checked_mul(size)).and_then(|a| d.get(a..(a + size).min(d.len())));
    let mut tables: Vec<usize> = (0..109).filter_map(|k| u32_at(d, 76 + k * 4)).collect();
    let mut next = u32_at(d, 68)?;
    for _ in 0..u32_at(d, 72)?.min(10_000) {
        let Some(s) = sector(next) else { break };
        tables.extend((0..size / 4 - 1).filter_map(|k| u32_at(s, k * 4)));
        next = u32_at(s, size - 4)?
    }
    let words = |b: &[u8]| b.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as usize).collect::<Vec<_>>();
    let fat: Vec<usize> = tables.iter().filter(|t| **t < 0xFFFF_FFFA).filter_map(|t| sector(*t)).flat_map(words).collect();
    let chain = |mut n: usize| {
        let mut v = vec![];
        while let (Some(s), true) = (sector(n), v.len() <= d.len()) {
            v.extend_from_slice(s);
            n = fat.get(n).copied().unwrap_or(usize::MAX)
        }
        v
    };
    let dir = chain(u32_at(d, 48)?);
    let mini_fat = words(&chain(u32_at(d, 60)?));
    let item = |k: usize| dir.get(k.checked_mul(128)?..k * 128 + 128);
    let root = item(0)?;
    let mini = chain(u32_at(root, 116)?);
    let (mut out, mut stack, mut seen) = (HashMap::new(), vec![u32_at(root, 76)?], std::collections::HashSet::new());
    while let Some(k) = stack.pop() {
        let Some(e) = item(k).filter(|_| seen.insert(k)) else { continue };
        stack.extend([u32_at(e, 68)?, u32_at(e, 72)?]);
        if e[66] != 2 {
            continue;
        }
        let name = utf16(&e[..u16_at(e, 64)?.clamp(2, 64) - 2]);
        let (start, len) = (u32_at(e, 116)?, u32_at(e, 120)?);
        let mut v = if len >= u32_at(d, 56)? {
            chain(start)
        } else {
            let (mut v, mut n) = (vec![], start);
            while let (Some(s), true) = (mini.get(n.saturating_mul(64)..n.saturating_mul(64).saturating_add(64).min(mini.len())), v.len() < len) {
                v.extend_from_slice(s);
                n = mini_fat.get(n).copied().unwrap_or(usize::MAX)
            }
            v
        };
        v.truncate(len);
        out.insert(name, v);
    }
    Some(out)
}

pub fn doc(d: &[u8]) -> Option<String> {
    let f = ole(d)?;
    let w = f.get("WordDocument")?;
    let flags = u16_at(w, 10)?;
    // Password protected files, and files older than Word 97
    if flags & 0x100 != 0 || u16_at(w, 2)? < 0xC1 {
        return None;
    }
    let t = f.get(if flags & 0x200 != 0 { "1Table" } else { "0Table" })?;
    let clx = t.get(u32_at(w, 0x1A2)?..)?.get(..u32_at(w, 0x1A6)?)?;
    let mut i = 0;
    while *clx.get(i)? == 1 {
        i += 3 + u16_at(clx, i + 1)?
    }
    let pieces = clx.get(i + 5..)?.get(..u32_at(clx, i + 1)?)?;
    let n = (pieces.len() - 4) / 12;
    let main = u32_at(w, 0x4C)?;
    let mut s = String::new();
    for k in 0..n {
        let (a, b) = (u32_at(pieces, k * 4)?, u32_at(pieces, k * 4 + 4)?.min(main));
        if b <= a {
            continue;
        }
        let at = u32_at(pieces, (n + 1) * 4 + k * 8 + 2)?;
        let start = at & 0x3FFF_FFFF;
        s += &if at & 0x4000_0000 != 0 { cp1252(w.get(start / 2..start / 2 + b - a)?) } else { utf16(w.get(start..start + (b - a) * 2)?) }
    }
    // Fields look like: 0x13 instruction 0x14 shown text 0x15
    let (mut o, mut hidden) = (String::new(), vec![]);
    for c in s.chars() {
        match c {
            '\u{13}' => hidden.push(true),
            '\u{14}' => {
                if let Some(h) = hidden.last_mut() {
                    *h = false
                }
            }
            '\u{15}' => {
                hidden.pop();
            }
            _ if hidden.contains(&true) => {}
            '\u{7}' => o += "   |   ",
            '\r' => o += "\n\n",
            '\u{b}' | '\u{c}' => o.push('\n'),
            c if c >= ' ' || c == '\t' => o.push(c),
            _ => {}
        }
    }
    Some(tidy(o.replace("   |      |   ", "\n")))
}

pub fn ppt(d: &[u8]) -> Option<String> {
    let f = ole(d)?;
    let p = f.get("PowerPoint Document")?;
    let (mut o, mut seen) = (String::new(), std::collections::HashSet::new());
    fn walk(p: &[u8], depth: u32, f: &mut impl FnMut(usize, &[u8])) {
        let mut i = 0;
        while let (Some(v), Some(kind), Some(n)) = (u16_at(p, i), u16_at(p, i + 2), u32_at(p, i + 4)) {
            let Some(b) = p.get(i + 8..).map(|r| &r[..n.min(r.len())]) else { return };
            // 1016 is the design of the slides and 1008 their notes
            if v & 15 == 15 && depth < 40 && !matches!(kind, 1016 | 1008) {
                f(kind, &[]);
                walk(b, depth + 1, f)
            } else if v & 15 != 15 {
                f(kind, b)
            }
            i += 8 + n
        }
    }
    walk(p, 0, &mut |kind, b| {
        let s = match kind {
            1006 | 1011 => "\n".into(),
            4000 => utf16(b),
            4008 => cp1252(b),
            _ => return,
        };
        let s = s.replace(['\r', '\u{b}'], "\n");
        if s == "\n" || (!s.trim().is_empty() && s.trim() != "*" && seen.insert(s.clone())) {
            o += &s;
            o.push('\n')
        }
    });
    Some(tidy(o))
}

pub fn xls(d: &[u8], index: usize) -> Option<(Vec<Vec<String>>, Vec<String>)> {
    let f = ole(d)?;
    let b = f.get("Workbook")?;
    if u16_at(b, 0)? != 0x809 || u16_at(b, 4)? != 0x600 {
        return None;
    }
    let mut records = vec![];
    let mut i = 0;
    while let (Some(k), Some(n)) = (u16_at(b, i), u16_at(b, i + 2)) {
        let Some(r) = b.get(i + 4..i + 4 + n) else { break };
        records.push((i, k, r));
        i += 4 + n
    }
    let short = |r: &[u8], at: usize, n: usize| -> Option<String> {
        Some(if r.get(at)? & 1 == 1 { utf16(r.get(at + 1..at + 1 + n * 2)?) } else { r.get(at + 1..at + 1 + n)?.iter().map(|c| *c as char).collect() })
    };
    let (mut sheets, mut strings, mut own, mut formats, mut m1904) = (vec![], vec![], HashMap::new(), vec![], false);
    for (k, (_, kind, r)) in records.iter().enumerate() {
        match kind {
            0x2F => return None,
            0x22 => m1904 = r.first() == Some(&1),
            0x85 if r.get(5) == Some(&0) && r[4] & 3 == 0 => sheets.push((short(r, 7, *r.get(6)? as usize)?, u32_at(r, 0)?)),
            0x41E => {
                own.insert(u16_at(r, 0)?, parse_format(&short(r, 4, u16_at(r, 2)?)?));
            }
            0xE0 => {
                let n = u16_at(r, 2)?;
                formats.push(own.get(&n).copied().unwrap_or(NumFmt::built_in(n)))
            }
            0xFC => {
                let mut parts = vec![*r];
                parts.extend(records[k + 1..].iter().take_while(|x| x.1 == 0x3C).map(|x| x.2));
                strings = shared_strings(&parts)
            }
            _ => {}
        }
    }
    let start = sheets.get(index).or(sheets.first())?.1;
    let mut rows: Vec<Vec<String>> = vec![];
    let mut put = |r: usize, c: usize, s: String| {
        if r < 3000 && c < 200 {
            rows.resize(rows.len().max(r + 1), vec![]);
            let n = rows[r].len().max(c + 1);
            rows[r].resize(n, String::new());
            rows[r][c] = s
        }
    };
    let show = |n: f64, xf: usize| format_number(n, formats.get(xf).copied().unwrap_or(NumFmt::Normal), m1904);
    let rk = |v: usize| {
        let n = if v & 2 != 0 { (v as u32 as i32 >> 2) as f64 } else { f64::from_bits(((v & !3) as u64) << 32) };
        if v & 1 != 0 {
            n / 100.
        } else {
            n
        }
    };
    let double = |r: &[u8], i: usize| Some(f64::from_le_bytes(r.get(i..i + 8)?.try_into().ok()?));
    let mut waiting = None;
    for (_, kind, r) in records.iter().skip_while(|x| x.0 < start) {
        let (Some(row), Some(c), xf) = (u16_at(r, 0), u16_at(r, 2), u16_at(r, 4).unwrap_or(0)) else {
            if *kind == 0x0A {
                break;
            }
            continue;
        };
        match kind {
            0xFD => put(row, c, strings.get(u32_at(r, 6)?).cloned().unwrap_or_default()),
            0x27E => put(row, c, show(rk(u32_at(r, 6)?), xf)),
            0x203 => put(row, c, show(double(r, 6)?, xf)),
            0x204 => put(row, c, short(r, 8, u16_at(r, 6)?)?),
            0xBD => {
                for (k, x) in r.get(4..r.len() - 2)?.chunks_exact(6).enumerate() {
                    put(row, c + k, show(rk(u32_at(x, 2)?), u16_at(x, 0)?))
                }
            }
            0x06 => {
                if u16_at(r, 12)? != 0xFFFF {
                    put(row, c, show(double(r, 6)?, xf))
                } else if r[6] == 0 {
                    waiting = Some((row, c))
                } else if r[6] == 1 {
                    put(row, c, if r[8] == 1 { "TRUE" } else { "FALSE" }.into())
                }
            }
            0x207 => {
                if let Some((row, c)) = waiting.take() {
                    put(row, c, short(r, 2, u16_at(r, 0)?).unwrap_or_default())
                }
            }
            _ => {}
        }
    }
    Some((rows, sheets.into_iter().map(|s| s.0).collect()))
}
/// The text table of an .xls file. A text can continue in the next record, where a new flag says how wide its letters are.
fn shared_strings(parts: &[&[u8]]) -> Vec<String> {
    let (mut part, mut i, mut v) = (0, 8, vec![]);
    let total = parts.first().and_then(|p| u32_at(p, 4)).unwrap_or(0);
    let take = |n: usize, part: &mut usize, i: &mut usize| -> Option<Vec<u8>> {
        let mut o = vec![];
        while o.len() < n {
            let p = parts.get(*part)?;
            if *i >= p.len() {
                *part += 1;
                *i = 0;
                continue;
            }
            let k = (n - o.len()).min(p.len() - *i);
            o.extend(&p[*i..*i + k]);
            *i += k
        }
        Some(o)
    };
    while v.len() < total {
        let mut one = || -> Option<String> {
            let h = take(3, &mut part, &mut i)?;
            let (mut n, mut wide) = (u16_at(&h, 0)?, h[2] & 1 == 1);
            let runs = if h[2] & 8 != 0 { u16_at(&take(2, &mut part, &mut i)?, 0)? } else { 0 };
            let extra = if h[2] & 4 != 0 { u32_at(&take(4, &mut part, &mut i)?, 0)? } else { 0 };
            let mut s = String::new();
            while n > 0 {
                if i >= parts.get(part)?.len() {
                    part += 1;
                    wide = parts.get(part)?.first()? & 1 == 1;
                    i = 1
                }
                let size = if wide { 2 } else { 1 };
                let k = n.min((parts[part].len() - i) / size);
                if k == 0 {
                    return None;
                }
                let b = take(k * size, &mut part, &mut i)?;
                s += &if wide { utf16(&b) } else { b.iter().map(|c| *c as char).collect() };
                n -= k
            }
            take(runs * 4 + extra, &mut part, &mut i)?;
            Some(s)
        };
        let Some(s) = one() else { break };
        v.push(s)
    }
    v
}

pub fn msg(d: &[u8]) -> Option<(String, Vec<Mark>)> {
    let f = ole(d)?;
    let get = |id: &str| {
        f.get(&format!("__substg1.0_{id}001F"))
            .map(|b| utf16(b))
            .or_else(|| f.get(&format!("__substg1.0_{id}001E")).map(|b| cp1252(b)))
            .map(|s| s.trim_matches(['\0', ' ']).to_string())
    };
    let sender = [get("0C1A"), get("5D01").or(get("0C1F"))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let body = match get("1000").filter(|b| !b.trim().is_empty()) {
        Some(b) => (b.replace("\r\n", "\n"), vec![]),
        None => html(&f.get("__substg1.0_10130102").and_then(|b| decode_text(b))?),
    };
    Some(letter(get("0037").unwrap_or_default(), &[sender, get("0E04").unwrap_or_default()], body))
}

// ---- E-mail ----

/// Subject in bold, a few lines about the message and then its text.
fn letter(subject: String, lines: &[String], body: (String, Vec<Mark>)) -> (String, Vec<Mark>) {
    let mut s = format!("{subject}\n");
    let mut m = vec![(0, subject.encode_utf16().count() as u32, 1)];
    for l in lines.iter().filter(|l| !l.is_empty()) {
        s += &format!("{l}\n")
    }
    s.push('\n');
    let n = s.encode_utf16().count() as u32;
    m.extend(body.1.into_iter().map(|k| (k.0 + n, k.1, k.2)));
    (s + &body.0, m)
}
fn from_base64(b: &[u8]) -> Vec<u8> {
    let (mut v, mut n, mut bits) = (vec![], 0u32, 0);
    for c in b {
        let k = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        n = n << 6 | k as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            v.push((n >> bits) as u8)
        }
    }
    v
}
fn quoted_printable(b: &[u8], header: bool) -> Vec<u8> {
    let (mut v, mut i) = (vec![], 0);
    while i < b.len() {
        match b[i] {
            b'_' if header => v.push(b' '),
            b'=' => {
                let hex = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                if let Some(c) = hex {
                    v.push(c);
                    i += 2
                } else {
                    // A soft line break
                    i += if b.get(i + 1) == Some(&b'\r') { 2 } else { 1 }
                }
            }
            c => v.push(c),
        }
        i += 1
    }
    v
}
fn charset(b: &[u8], name: &str) -> String {
    let n = name.to_lowercase();
    if n.contains("8859") || n.contains("1252") {
        cp1252(b)
    } else {
        decode_text(b).unwrap_or_else(|| String::from_utf8_lossy(b).into_owned())
    }
}
/// Decodes header words such as `=?utf-8?B?SG9sYQ==?=`.
fn header_words(s: &str) -> String {
    let (mut o, mut r, mut last) = (String::new(), s, false);
    while let Some(a) = r.find("=?") {
        let p: Vec<&str> = r[a + 2..].splitn(4, '?').collect();
        let [set, how, text, rest] = p[..] else { break };
        let Some(rest) = rest.strip_prefix('=') else { break };
        if !(last && r[..a].trim().is_empty()) {
            o += &r[..a]
        }
        let b = if how.eq_ignore_ascii_case("b") { from_base64(text.as_bytes()) } else { quoted_printable(text.as_bytes(), true) };
        o += &charset(&b, set);
        r = rest;
        last = true
    }
    o + r
}
fn split_headers(d: &[u8]) -> (Vec<(String, String)>, &[u8]) {
    let two = d.windows(2).position(|x| x == b"\n\n").map(|i| (i, i + 2));
    let four = d.windows(4).position(|x| x == b"\r\n\r\n").map(|i| (i, i + 4));
    let (a, b) = [two, four].into_iter().flatten().min().unwrap_or((d.len(), d.len()));
    let mut v: Vec<(String, String)> = vec![];
    for l in String::from_utf8_lossy(&d[..a]).lines() {
        if l.starts_with([' ', '\t']) {
            if let Some(x) = v.last_mut() {
                x.1 += " ";
                x.1 += l.trim()
            }
        } else if let Some((k, x)) = l.split_once(':') {
            v.push((k.to_lowercase(), x.trim().into()))
        }
    }
    (v, &d[b..])
}
fn parameter(s: &str, name: &str) -> Option<String> {
    let i = s.to_ascii_lowercase().find(&format!("{name}="))? + name.len() + 1;
    let r = &s[i..];
    Some(r.strip_prefix('"').map_or_else(|| r.split([';', ' ']).next().unwrap_or(""), |q| q.split('"').next().unwrap_or("")).into())
}
/// Collects the plain text, the web version and the names of the attached files.
fn mime(d: &[u8], depth: u32, plain: &mut String, web: &mut String, files: &mut Vec<String>) {
    let (h, body) = split_headers(d);
    let get = |k: &str| h.iter().find(|x| x.0 == k).map(|x| x.1.as_str()).unwrap_or("");
    let kind = get("content-type").to_string();
    let lower = kind.to_ascii_lowercase();
    if let (Some(b), true) = (parameter(&kind, "boundary").filter(|b| !b.is_empty()), depth < 12) {
        let mark = format!("--{b}").into_bytes();
        let mut at: Vec<usize> = vec![];
        let mut i = 0;
        while let Some(k) = body[i..].windows(mark.len()).position(|x| x == mark) {
            at.push(i + k);
            i += k + mark.len()
        }
        for w in at.windows(2) {
            let p = &body[w[0] + mark.len()..w[1]];
            let p = p.iter().position(|c| *c == b'\n').map_or(p, |n| &p[n + 1..]);
            mime(p, depth + 1, plain, web, files)
        }
        return;
    }
    if let Some(n) = parameter(get("content-disposition"), "filename").or(parameter(&kind, "name")) {
        files.push(header_words(&n));
        return;
    }
    let out = match lower.split(';').next().unwrap_or("").trim() {
        "" | "text/plain" => plain,
        "text/html" => web,
        _ => return,
    };
    let b = match get("content-transfer-encoding").to_ascii_lowercase().trim() {
        "base64" => from_base64(body),
        "quoted-printable" => quoted_printable(body, false),
        _ => body.to_vec(),
    };
    *out += &charset(&b, &parameter(&kind, "charset").unwrap_or_default())
}
pub fn eml(d: &[u8]) -> Option<(String, Vec<Mark>)> {
    let (h, _) = split_headers(d);
    let get = |k: &str| h.iter().find(|x| x.0 == k).map(|x| header_words(&x.1)).unwrap_or_default();
    if h.is_empty() {
        return None;
    }
    let (mut plain, mut web, mut files) = (String::new(), String::new(), vec![]);
    mime(d, 0, &mut plain, &mut web, &mut files);
    let body = if plain.trim().is_empty() { html(&web) } else { (plain.replace("\r\n", "\n"), vec![]) };
    let files = if files.is_empty() { String::new() } else { format!("📎 {}", files.join(" · ")) };
    Some(letter(get("subject"), &[get("from"), get("to"), get("date"), files], body))
}

// ---- Web pages and books ----

/// Readable text of a web page: headings in bold, no scripts and no styles.
pub fn html(x: &str) -> (String, Vec<Mark>) {
    let (mut s, mut m, mut n) = (String::new(), vec![], 0u32);
    let (mut skip, mut bold, mut pre): (Option<String>, Option<u32>, bool) = (None, None, false);
    tags(x, |t, v| {
        let name = t.split([' ', '\n', '\t', '\r']).next().unwrap_or("").trim_end_matches('/').to_ascii_lowercase();
        if let Some(k) = &skip {
            if name.strip_prefix('/') != Some(k) {
                return;
            }
            skip = None
        } else if matches!(name.as_str(), "script" | "style" | "head" | "svg" | "binary" | "title") && !t.ends_with('/') {
            skip = Some(name);
            return;
        }
        let mut push = |x: &str| {
            s += x;
            n += x.encode_utf16().count() as u32;
            n
        };
        let block = name.trim_start_matches('/');
        let title = matches!(block, "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
        if title || matches!(block, "p" | "div" | "tr" | "ul" | "ol" | "table" | "section" | "article" | "blockquote" | "pre" | "empty-line" | "v" | "image") {
            if let (true, Some(a)) = (title && name.starts_with('/'), bold.take()) {
                m.push((a, push("") - a, 1))
            }
            push(if title || block == "p" { "\n\n" } else { "\n" });
        }
        match name.as_str() {
            "br" => {
                push("\n");
            }
            "li" => {
                push("\n• ");
            }
            "/td" | "/th" => {
                push(" | ");
            }
            "pre" => pre = true,
            "/pre" => pre = false,
            _ if title && !name.starts_with('/') => bold = Some(push("")),
            _ => {}
        }
        let v = unescape(v);
        if pre {
            push(&v);
        } else {
            let w = v.split_whitespace().collect::<Vec<_>>().join(" ");
            let (a, b) = (v.starts_with(char::is_whitespace), v.ends_with(char::is_whitespace) && !w.is_empty());
            push(&format!("{}{w}{}", if a { " " } else { "" }, if b { " " } else { "" }));
        }
    });
    squeeze(&s, &m)
}
/// Removes repeated blank lines and spaces, and moves the marks to match.
fn squeeze(s: &str, marks: &[Mark]) -> (String, Vec<Mark>) {
    let (mut o, mut map, mut n) = (String::new(), vec![], 0u32);
    for c in s.chars() {
        map.extend(std::iter::repeat_n(n, c.len_utf16()));
        let skip = match c {
            '\n' => o.is_empty() || o.ends_with("\n\n"),
            ' ' => o.is_empty() || o.ends_with(['\n', ' ']) && !o.ends_with("   "),
            _ => false,
        };
        if !skip {
            o.push(c);
            n += c.len_utf16() as u32
        }
    }
    map.push(n);
    let m = marks
        .iter()
        .filter_map(|k| Some((*map.get(k.0 as usize)?, map.get((k.0 + k.1) as usize)?.checked_sub(map[k.0 as usize])?, k.2)))
        .filter(|k| k.1 > 0)
        .collect();
    (o, m)
}

pub fn epub(d: &[u8], limit: usize) -> Option<(String, Vec<Mark>)> {
    let mut opf = None;
    tags(&entry(d, "META-INF/container.xml")?, |t, _| {
        if is_tag(t, "rootfile") && opf.is_none() {
            opf = attr(t, "full-path")
        }
    });
    let opf = opf?;
    let folder = opf.rfind('/').map_or("", |i| &opf[..i + 1]);
    let (mut files, mut order, mut title, mut author) = (HashMap::new(), vec![], String::new(), String::new());
    tags(&entry(d, &opf)?, |t, v| {
        let t = t.strip_prefix("opf:").unwrap_or(t);
        if t.starts_with("item ") {
            files.extend(attr(t, "id").zip(attr(t, "href")))
        } else if t.starts_with("itemref ") {
            order.extend(attr(t, "idref"))
        } else if is_tag(t, "dc:title") && title.is_empty() {
            title = unescape(v)
        } else if is_tag(t, "dc:creator") && author.is_empty() {
            author = unescape(v)
        }
    });
    let (mut s, mut marks, mut n) = (String::new(), vec![], 0u32);
    for f in order.iter().filter_map(|k| files.get(k)) {
        let Some(x) = entry(d, &format!("{folder}{}", percent(f))) else { continue };
        let (t, m) = html(&x);
        marks.extend(m.into_iter().map(|k| (k.0 + n, k.1, k.2)));
        n += t.encode_utf16().count() as u32 + 2;
        s += &t;
        s += "\n\n";
        if s.len() > limit {
            break;
        }
    }
    (!s.trim().is_empty()).then(|| letter(title, &[author], (s, marks)))
}
fn percent(s: &str) -> String {
    let b = s.as_bytes();
    let (mut v, mut i) = (vec![], 0);
    while i < b.len() {
        match (b[i], s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(c)) => {
                v.push(c);
                i += 2
            }
            (c, _) => v.push(c),
        }
        i += 1
    }
    String::from_utf8_lossy(&v).into_owned()
}

// ---- OpenDocument ----

pub fn open_document(d: &[u8]) -> Option<String> {
    let x = entry(d, "content.xml")?;
    let (mut s, mut slide, mut cell) = (String::new(), 0, false);
    tags(&x[x.find("<office:body").unwrap_or(0)..], |t, v| {
        if is_tag(t, "draw:page") {
            slide += 1;
            s += &format!("\n— {} —\n", tf("slide", slide))
        } else if is_tag(t, "table:table-cell") {
            cell = true
        } else if t == "/table:table-cell" {
            cell = false;
            s += "   |   "
        } else if t == "/table:table-row" {
            s.push('\n')
        } else if is_tag(t, "text:tab") {
            s += "    "
        } else if is_tag(t, "text:line-break") {
            s.push('\n')
        } else if is_tag(t, "text:s") {
            s.push(' ')
        } else if t == "/text:p" || t == "/text:h" {
            if !cell {
                s += if slide > 0 { "\n" } else { "\n\n" }
            }
        }
        if !v.trim().is_empty() || t.contains("text:span") || t.contains("text:a") {
            s += &unescape(v)
        }
    });
    Some(tidy(s.replace("   |   \n", "\n")))
}
pub fn ods(d: &[u8], index: usize) -> Option<(Vec<Vec<String>>, Vec<String>)> {
    let x = entry(d, "content.xml")?;
    let (mut names, mut rows, mut row, mut cell) = (vec![], vec![], vec![], String::new());
    let (mut columns, mut lines) = (1, 1);
    let repeat = |t: &str, k: &str| attr(t, k).and_then(|x| x.parse::<usize>().ok()).unwrap_or(1);
    tags(&x, |t, v| {
        if is_tag(t, "table:table") {
            names.push(unescape(&attr(t, "table:name").unwrap_or_default()))
        }
        if names.len() != index + 1 || rows.len() > 3000 {
            return;
        }
        if is_tag(t, "table:table-row") {
            lines = repeat(t, "table:number-rows-repeated");
            row.clear()
        } else if is_tag(t, "table:table-cell") || is_tag(t, "table:covered-table-cell") {
            columns = repeat(t, "table:number-columns-repeated");
            cell.clear();
            if t.ends_with('/') {
                row.extend(std::iter::repeat_n(String::new(), columns.min(200)))
            }
        } else if t == "/table:table-cell" {
            row.extend(std::iter::repeat_n(cell.clone(), columns.min(200)))
        } else if t == "/table:table-row" {
            while row.last().is_some_and(|c| c.is_empty()) {
                row.pop();
            }
            // Empty rows at the end of a sheet are stored as one row repeated a million times
            rows.extend(std::iter::repeat_n(row.clone(), if row.is_empty() { lines.min(3) } else { lines.min(1000) }))
        } else if is_tag(t, "text:p") || t.starts_with("text:") || t.starts_with("/text:span") {
            cell += &unescape(v)
        }
    });
    while rows.last().is_some_and(|r| r.is_empty()) {
        rows.pop();
    }
    Some((rows, names))
}

// ---- RTF ----

pub fn rtf(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"{\\rtf") {
        return None;
    }
    let (mut o, mut raw) = (String::new(), vec![]);
    // For each open group: whether it is hidden, and how many letters follow a \u code
    let mut stack = vec![(false, 1usize)];
    let (mut i, mut skip, mut units): (usize, usize, Vec<u16>) = (0, 0, vec![]);
    while i < d.len() {
        let (hidden, after) = *stack.last()?;
        let c = d[i];
        i += 1;
        if c != b'\\' || d.get(i).is_some_and(|c| *c != b'\'') {
            o += &cp1252(&std::mem::take(&mut raw));
        }
        match c {
            b'{' => stack.push((hidden, after)),
            b'}' => {
                stack.pop();
                if stack.is_empty() {
                    break;
                }
            }
            b'\r' | b'\n' => {}
            b'\\' => {
                let c = *d.get(i)?;
                if c == b'\'' {
                    let h = std::str::from_utf8(d.get(i + 1..i + 3)?).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                    i += 3;
                    if skip > 0 {
                        skip -= 1
                    } else if !hidden {
                        raw.extend(h)
                    }
                    continue;
                }
                if !c.is_ascii_alphabetic() {
                    i += 1;
                    match c {
                        b'*' => stack.last_mut()?.0 = true,
                        b'~' if !hidden => o.push('\u{a0}'),
                        b'\\' | b'{' | b'}' if !hidden => o.push(c as char),
                        _ => {}
                    }
                    continue;
                }
                let a = i;
                while d.get(i).is_some_and(|c| c.is_ascii_alphabetic()) {
                    i += 1
                }
                let word = std::str::from_utf8(&d[a..i]).ok()?;
                let b = i;
                while d.get(i).is_some_and(|c| c.is_ascii_digit() || *c == b'-' && i == b) {
                    i += 1
                }
                let n: i64 = std::str::from_utf8(&d[b..i]).ok()?.parse().unwrap_or(0);
                i += (d.get(i) == Some(&b' ')) as usize;
                match word {
                    "fonttbl" | "colortbl" | "stylesheet" | "info" | "pict" | "header" | "footer" | "themedata" | "listtable" | "object" => {
                        stack.last_mut()?.0 = true
                    }
                    "uc" => stack.last_mut()?.1 = n.max(0) as usize,
                    "bin" => i += n.max(0) as usize,
                    _ if hidden => {}
                    "u" => {
                        units.push(n as u16);
                        if !(0xD800..0xDC00).contains(&(n as u16)) {
                            o += &String::from_utf16_lossy(&std::mem::take(&mut units))
                        }
                        skip = after
                    }
                    "par" | "line" | "sect" | "page" => o.push('\n'),
                    "row" => o.push('\n'),
                    "cell" => o += "   |   ",
                    "tab" => o += "    ",
                    "emdash" => o.push('—'),
                    "endash" => o.push('–'),
                    "bullet" => o.push('•'),
                    "lquote" => o.push('‘'),
                    "rquote" => o.push('’'),
                    "ldblquote" => o.push('“'),
                    "rdblquote" => o.push('”'),
                    _ => {}
                }
            }
            _ if skip > 0 => skip -= 1,
            _ if hidden => {}
            c => raw.push(c),
        }
    }
    o += &cp1252(&raw);
    Some(tidy(o.replace("   |   \n", "\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rich_text() {
        let s = rtf(br"{\rtf1\ansi{\fonttbl{\f0 Arial;}}{\*\generator x;}Se\'f1or \b bold\b0  \u8364?5\par{\uc0\u-10179\u-8704}\{x\}}").unwrap();
        assert_eq!(s, "Señor bold €5\n😀{x}");
        assert!(rtf(b"hello").is_none() && rtf(b"{\\rtf1\\").is_none());
    }
    #[test]
    fn mail() {
        let m = b"Subject: =?utf-8?Q?Caf=C3=A9?= =?utf-8?B?IMOx?=\r\nFrom: Ana\r\nContent-Type: multipart/mixed;\r\n boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nHola se=C3=B1or=\r\n!\r\n--b1\r\nContent-Type: image/png; name=\"a.png\"\r\n\r\nxx\r\n--b1--\r\n";
        let (s, _) = eml(m).unwrap();
        assert!(s.starts_with("Café ñ\nAna\n📎 a.png\n\nHola señor!"), "{s:?}");
    }
    #[test]
    fn pages() {
        let (s, m) = html("<html><head><title>x</title><style>p{}</style></head><body><h1>Big  one</h1><p>A &amp; <b>b</b>\n c</p><ul><li>uno</li><li>dos</li></ul><script>if(a<b){}</script></body>");
        assert_eq!(s.trim_end(), "Big one\n\nA & b c\n\n• uno\n• dos");
        assert_eq!(m, [(0, 7, 1)]);
    }
    #[test]
    fn files() {
        // Real files made with Office, in the folder named by SNIPEEK_SAMPLES
        for (f, words) in [("sample.doc", "Hello"), ("sample.ppt", "Hello"), ("sample.odt", "Hello")] {
            let Ok(d) = std::fs::read(format!("{}/{f}", std::env::var("SNIPEEK_SAMPLES").unwrap_or_default())) else { continue };
            let t = match &f[7..] {
                "doc" => doc(&d),
                "ppt" => ppt(&d),
                _ => open_document(&d),
            };
            assert!(t.as_ref().is_some_and(|t| t.contains(words)), "{f}: {t:?}")
        }
        if let Ok(d) = std::fs::read(format!("{}/sample.xls", std::env::var("SNIPEEK_SAMPLES").unwrap_or_default())) {
            let (r, s) = xls(&d, 0).unwrap();
            println!("{}\n{s:?}", crate::docs::table(&r));
            assert!(!r.is_empty())
        }
    }
    #[test]
    fn damaged() {
        let mut d = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
        d.resize(4096, 0);
        assert!(doc(&d).is_none() && xls(&d, 0).is_none() && ppt(&d).is_none() && msg(&d).is_none());
        d.resize(4096, 0xFF);
        assert!(doc(&d).is_none());
    }
}
