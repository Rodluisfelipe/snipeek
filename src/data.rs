//! Data formats: JSON, Jupyter notebooks, SQLite databases, torrents and program information.
use crate::{
    docs::{self, Mark},
    i18n::{number, t, tf},
    preview::human_size,
};

#[derive(Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}
impl Json {
    pub fn parse(s: &str) -> Option<Json> {
        let mut i = 0;
        let j = value(s, &mut i, 0)?;
        space(s, &mut i);
        (i == s.len()).then_some(j)
    }
    pub fn get(&self, k: &str) -> Option<&Json> {
        if let Json::Map(m) = self {
            m.iter().find(|x| x.0 == k).map(|x| &x.1)
        } else {
            None
        }
    }
    pub fn items(&self) -> &[Json] {
        if let Json::List(l) = self {
            l
        } else {
            &[]
        }
    }
    pub fn at(&self, i: usize) -> Option<&Json> {
        self.items().get(i)
    }
    pub fn num(&self) -> Option<f64> {
        if let Json::Num(n) = self {
            Some(*n)
        } else {
            None
        }
    }
    pub fn str(&self) -> Option<&str> {
        if let Json::Str(s) = self {
            Some(s)
        } else {
            None
        }
    }
}
fn space(s: &str, i: &mut usize) {
    while s.as_bytes().get(*i).is_some_and(|c| c.is_ascii_whitespace()) {
        *i += 1
    }
}
fn value(s: &str, i: &mut usize, depth: u32) -> Option<Json> {
    if depth > 200 {
        return None;
    }
    space(s, i);
    let b = s.as_bytes();
    match b.get(*i)? {
        b'"' => string(s, i).map(Json::Str),
        open @ (b'[' | b'{') => {
            let (mut l, mut m) = (vec![], vec![]);
            let end = open + 2;
            *i += 1;
            loop {
                space(s, i);
                if b.get(*i)? == &end {
                    break;
                }
                if *open == b'{' {
                    let k = string(s, i)?;
                    space(s, i);
                    if b.get(*i)? != &b':' {
                        return None;
                    }
                    *i += 1;
                    m.push((k, value(s, i, depth + 1)?))
                } else {
                    l.push(value(s, i, depth + 1)?)
                }
                space(s, i);
                match b.get(*i)? {
                    b',' => *i += 1,
                    c if *c == end => {}
                    _ => return None,
                }
            }
            *i += 1;
            Some(if *open == b'{' { Json::Map(m) } else { Json::List(l) })
        }
        _ => {
            let a = *i;
            while b.get(*i).is_some_and(|c| c.is_ascii_alphanumeric() || b"+-.".contains(c)) {
                *i += 1
            }
            match &s[a..*i] {
                "null" => Some(Json::Null),
                "true" => Some(Json::Bool(true)),
                "false" => Some(Json::Bool(false)),
                n => n.parse().ok().map(Json::Num),
            }
        }
    }
}
fn string(s: &str, i: &mut usize) -> Option<String> {
    if s.as_bytes().get(*i)? != &b'"' {
        return None;
    }
    *i += 1;
    let mut o = String::new();
    loop {
        let r = s.get(*i..)?;
        let k = r.find(['"', '\\'])?;
        o += &r[..k];
        *i += k + 1;
        if r.as_bytes()[k] == b'"' {
            return Some(o);
        }
        let c = s[*i..].chars().next()?;
        *i += c.len_utf8();
        match c {
            'n' => o.push('\n'),
            't' => o.push('\t'),
            'r' => o.push('\r'),
            'b' | 'f' => {}
            'u' => {
                let hex = |i: usize| u16::from_str_radix(s.get(i..i + 4)?, 16).ok();
                let mut v = vec![hex(*i)?];
                *i += 4;
                if (0xD800..0xDC00).contains(&v[0]) && s[*i..].starts_with("\\u") {
                    v.extend(hex(*i + 2));
                    *i += 6
                }
                o += &String::from_utf16_lossy(&v)
            }
            c => o.push(c),
        }
    }
}

/// Puts each value of a minified JSON on its own line, without changing any value.
pub fn indent(s: &str) -> String {
    let (mut o, mut level, mut quoted, mut escape) = (String::with_capacity(s.len() * 2), 0usize, false, false);
    let mut c = s.chars().filter(|_| true).peekable();
    while let Some(x) = c.next() {
        if quoted {
            o.push(x);
            quoted = escape || x != '"';
            escape = !escape && x == '\\';
            continue;
        }
        let line = |o: &mut String, n: usize| {
            o.push('\n');
            o.extend(std::iter::repeat_n("  ", n))
        };
        match x {
            '"' => {
                quoted = true;
                o.push(x)
            }
            '{' | '[' => {
                o.push(x);
                while c.peek().is_some_and(|c| c.is_whitespace()) {
                    c.next();
                }
                if c.peek().is_some_and(|c| *c == '}' || *c == ']') {
                    o.extend(c.next())
                } else {
                    level += 1;
                    line(&mut o, level)
                }
            }
            '}' | ']' => {
                level = level.saturating_sub(1);
                line(&mut o, level);
                o.push(x)
            }
            ',' => {
                o.push(x);
                line(&mut o, level)
            }
            ':' => o += ": ",
            x if x.is_whitespace() => {}
            x => o.push(x),
        }
    }
    o
}

pub fn notebook(s: &str) -> Option<(String, Vec<Mark>)> {
    let j = Json::parse(s)?;
    let text = |j: Option<&Json>| match j {
        Some(Json::Str(s)) => s.clone(),
        Some(l) => l.items().iter().filter_map(|x| x.str()).collect(),
        None => String::new(),
    };
    let lang = j.get("metadata").and_then(|m| m.get("kernelspec")).and_then(|k| k.get("language")).and_then(|x| x.str()).unwrap_or("python");
    let ext = match lang {
        "python" => "py",
        "julia" => "jl",
        "R" | "r" => "r",
        x => x,
    };
    let (mut o, mut marks, mut n) = (String::new(), vec![], 0u32);
    let mut push = |s: &str, m: Vec<Mark>| {
        marks.extend(m.into_iter().map(|k| (k.0 + n, k.1, k.2)));
        n += s.encode_utf16().count() as u32;
        o += s
    };
    for c in j.get("cells")?.items() {
        let src = text(c.get("source"));
        if c.get("cell_type").and_then(|x| x.str()) == Some("markdown") {
            let (s, m) = docs::markdown(&src);
            push(&s, m)
        } else {
            let len = src.encode_utf16().count() as u32;
            let mut m = vec![(0, len, 2)];
            m.extend(docs::highlight(&src, ext));
            push(&src, m);
            for x in c.get("outputs").map(|x| x.items()).unwrap_or_default() {
                let s = match x.get("text").or_else(|| x.get("data").and_then(|d| d.get("text/plain"))) {
                    Some(j) => text(Some(j)),
                    None => match x.get("ename").and_then(|x| x.str()) {
                        Some(e) => format!("{e}: {}", text(x.get("evalue"))),
                        None => continue,
                    },
                };
                let s: String = s.trim_end().lines().take(40).map(|l| format!("\n  │ {l}")).collect();
                let len = s.encode_utf16().count() as u32;
                push(&s, vec![(0, len, 2)])
            }
        }
        push("\n\n", vec![])
    }
    Some((o, marks))
}

// ---- SQLite ----

pub struct Sqlite<'a> {
    d: &'a [u8],
    page: usize,
    usable: usize,
    utf16: u8,
}
struct Table {
    name: String,
    root: usize,
    sql: String,
}
#[derive(Clone)]
enum Cell {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(usize),
}
fn varint(d: &[u8], i: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for k in 0..9 {
        let b = *d.get(*i)?;
        *i += 1;
        if k == 8 {
            return Some(v << 8 | b as u64);
        }
        v = v << 7 | (b & 127) as u64;
        if b < 128 {
            break;
        }
    }
    Some(v)
}
impl<'a> Sqlite<'a> {
    fn open(d: &'a [u8]) -> Option<Self> {
        if !d.starts_with(b"SQLite format 3\0") || d.len() < 100 {
            return None;
        }
        let p = (d[16] as usize) << 8 | d[17] as usize;
        let page = if p == 1 { 65536 } else { p };
        (page >= 512).then(|| Self { d, page, usable: page - d[20] as usize, utf16: d[59] })
    }
    /// Visits every row of a table until `f` returns false.
    fn rows(&self, page: usize, depth: u32, seen: &mut usize, f: &mut impl FnMut(Vec<Cell>, i64) -> bool) -> Option<bool> {
        *seen += 1;
        if depth > 30 || *seen > 200_000 {
            return Some(false);
        }
        let base = page.checked_sub(1)?.checked_mul(self.page)?;
        let p = self.d.get(base..base + self.page)?;
        let h = if page == 1 { 100 } else { 0 };
        let be = |i: usize, n: usize| p.get(i..i + n).map(|b| b.iter().fold(0usize, |a, c| a << 8 | *c as usize));
        let (kind, cells) = (p[h], be(h + 3, 2)?);
        let start = h + if kind == 5 { 12 } else { 8 };
        for k in 0..cells {
            let mut i = be(start + k * 2, 2)?;
            if kind == 5 {
                if !self.rows(be(i, 4)?, depth + 1, seen, f)? {
                    return Some(false);
                }
                continue;
            }
            if kind != 13 {
                return None;
            }
            let len = varint(p, &mut i)? as usize;
            let id = varint(p, &mut i)? as i64;
            let max = self.usable - 35;
            let data = if len <= max {
                p.get(i..i + len)?.to_vec()
            } else {
                let min = (self.usable - 12) * 32 / 255 - 23;
                let n = min + (len - min) % (self.usable - 4);
                let n = if n > max { min } else { n };
                let mut v = p.get(i..i + n)?.to_vec();
                let mut next = be(i + n, 4)?;
                // Long values are cut: a preview never shows more than this
                while next > 0 && v.len() < len.min(20_000) {
                    let q = self.d.get((next - 1) * self.page..next * self.page)?;
                    v.extend(&q[4..self.usable]);
                    next = u32::from_be_bytes(q[..4].try_into().ok()?) as usize
                }
                v.truncate(len);
                v
            };
            if !f(self.record(&data)?, id) {
                return Some(false);
            }
        }
        if kind == 5 {
            return self.rows(be(h + 8, 4)?, depth + 1, seen, f);
        }
        Some(true)
    }
    fn record(&self, d: &[u8]) -> Option<Vec<Cell>> {
        let mut i = 0;
        let head = varint(d, &mut i)? as usize;
        let (mut p, mut v) = (head, vec![]);
        while i < head {
            let k = varint(d, &mut i)? as usize;
            let n = match k {
                0 | 8 | 9 => 0,
                1..=4 => k,
                5 => 6,
                6 | 7 => 8,
                _ => k.checked_sub(12)? / 2,
            };
            let b = d.get(p.min(d.len())..p.saturating_add(n).min(d.len()))?;
            p = p.saturating_add(n);
            let int = || b.iter().fold(if b.first().is_some_and(|x| *x > 127) { -1i64 } else { 0 }, |a, c| a << 8 | *c as i64);
            v.push(match k {
                0 | 10 | 11 => Cell::Null,
                8 | 9 => Cell::Int(k as i64 - 8),
                7 => Cell::Real(f64::from_bits(int() as u64)),
                1..=6 => Cell::Int(int()),
                k if k % 2 == 0 => Cell::Blob(n),
                _ if self.utf16 == 2 => Cell::Text(String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())),
                _ if self.utf16 == 3 => Cell::Text(String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>())),
                _ => Cell::Text(String::from_utf8_lossy(b).into_owned()),
            })
        }
        Some(v)
    }
    fn tables(&self) -> Vec<Table> {
        let mut v = vec![];
        self.rows(1, 0, &mut 0, &mut |r, _| {
            if let [Cell::Text(kind), Cell::Text(name), _, Cell::Int(root), Cell::Text(sql)] = &r[..] {
                if kind == "table" && !name.starts_with("sqlite_") {
                    v.push(Table { name: name.clone(), root: *root as usize, sql: sql.clone() })
                }
            }
            v.len() < 200
        });
        v
    }
}
/// Column names of a CREATE TABLE statement, and the one that is another name for the row id.
fn columns(sql: &str) -> (Vec<String>, Option<usize>) {
    let (mut depth, mut quote, mut parts) = (0, None, vec![String::new()]);
    for c in sql[sql.find('(').unwrap_or(sql.len())..].chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'' | '`') => quote = Some(c),
            (None, '[') => quote = Some(']'),
            (None, '(') => depth += 1,
            (None, ')') => depth -= 1,
            _ => {}
        }
        if quote.is_none() && depth == 1 && c == ',' {
            parts.push(String::new())
        } else if depth > 0 && !(depth == 1 && c == '(' && parts == [""]) {
            parts.last_mut().unwrap().push(c)
        }
    }
    let (mut v, mut id) = (vec![], None);
    for p in parts {
        let p = p.trim();
        let up = p.to_uppercase();
        if p.is_empty()
            || ["PRIMARY KEY", "FOREIGN KEY", "UNIQUE", "CHECK", "CONSTRAINT"].iter().any(|k| up.strip_prefix(k).is_some_and(|r| r.starts_with([' ', '('])))
        {
            continue;
        }
        let name = match p.chars().next() {
            Some(q @ ('"' | '\'' | '`')) => p[1..].split(q).next(),
            Some('[') => p[1..].split(']').next(),
            _ => p.split(|c: char| c.is_whitespace()).next(),
        };
        if up.contains("INTEGER") && up.contains("PRIMARY KEY") {
            id = Some(v.len())
        }
        v.push(name.unwrap_or("").to_string())
    }
    (v, id)
}
/// Table names, rows of the chosen table as text and how many rows were counted.
pub fn sqlite(d: &[u8], index: usize) -> Option<(Vec<String>, String, usize)> {
    let s = Sqlite::open(d)?;
    let tables = s.tables();
    let Some(t) = tables.get(index).or(tables.first()) else { return Some((vec![], String::new(), 0)) };
    let (names, id) = columns(&t.sql);
    let (mut rows, mut n) = (vec![names], 0);
    s.rows(t.root, 0, &mut 0, &mut |r, row| {
        n += 1;
        if rows.len() <= 500 {
            rows.push(
                r.into_iter()
                    .enumerate()
                    .map(|(k, c)| match c {
                        Cell::Null if id == Some(k) => row.to_string(),
                        Cell::Null => String::new(),
                        Cell::Int(i) => i.to_string(),
                        Cell::Real(f) => f.to_string(),
                        Cell::Text(s) => s,
                        Cell::Blob(n) => format!("[{}]", human_size(n as u64)),
                    })
                    .collect(),
            )
        }
        true
    });
    let mut o = docs::table(&rows);
    if n == 0 {
        o = t.sql.clone()
    }
    Some((tables.into_iter().map(|t| t.name).collect(), o, n))
}

// ---- Torrents ----

fn bencode(d: &[u8], i: &mut usize, depth: u32) -> Option<Json> {
    if depth > 50 {
        return None;
    }
    match *d.get(*i)? {
        b'i' => {
            let e = *i + d[*i..].iter().position(|c| *c == b'e')?;
            let n = std::str::from_utf8(&d[*i + 1..e]).ok()?.parse().ok()?;
            *i = e + 1;
            Some(Json::Num(n))
        }
        c @ (b'l' | b'd') => {
            *i += 1;
            let (mut l, mut m) = (vec![], vec![]);
            while *d.get(*i)? != b'e' {
                let v = bencode(d, i, depth + 1)?;
                if c == b'l' {
                    l.push(v)
                } else {
                    m.push((v.str()?.to_string(), bencode(d, i, depth + 1)?))
                }
            }
            *i += 1;
            Some(if c == b'l' { Json::List(l) } else { Json::Map(m) })
        }
        _ => {
            let e = *i + d[*i..].iter().take(12).position(|c| *c == b':')?;
            let n: usize = std::str::from_utf8(&d[*i..e]).ok()?.parse().ok()?;
            let s = d.get(e + 1..(e + 1).checked_add(n)?)?;
            *i = e + 1 + n;
            Some(Json::Str(String::from_utf8_lossy(s).into_owned()))
        }
    }
}
pub fn torrent(d: &[u8]) -> Option<String> {
    let j = bencode(d, &mut 0, 0)?;
    let info = j.get("info")?;
    let name = info.get("name")?.str()?;
    let size = |j: &Json| j.get("length").and_then(|x| x.num()).unwrap_or(0.) as u64;
    let files = info.get("files").map(|x| x.items()).unwrap_or_default();
    let total: u64 = size(info) + files.iter().map(size).sum::<u64>();
    let mut o = format!("{name}\n{} · {}\n", tf("files", number(files.len().max(1) as f64)), human_size(total));
    for f in ["comment", "created by", "announce"].iter().filter_map(|k| j.get(k)?.str()) {
        o += &format!("{f}\n")
    }
    o.push('\n');
    for f in files.iter().take(2000) {
        let p: Vec<&str> = f.get("path").map(|x| x.items().iter().filter_map(|x| x.str()).collect()).unwrap_or_default();
        o += &format!("{}   {}\n", p.join("/"), human_size(size(f)))
    }
    Some(o)
}

// ---- Programs ----

pub unsafe fn program(path: &str, head: &[u8]) -> String {
    use windows::{core::*, Win32::Storage::FileSystem::*};
    let mut o = String::new();
    let p = HSTRING::from(path);
    let n = GetFileVersionInfoSizeW(&p, None);
    let mut d = vec![0u8; n as usize];
    if n > 0 && GetFileVersionInfoW(&p, None, n, d.as_mut_ptr() as _).is_ok() {
        let ask = |k: &str| {
            let (mut v, mut len) = (std::ptr::null_mut(), 0u32);
            VerQueryValueW(d.as_ptr() as _, &HSTRING::from(k), &mut v, &mut len).as_bool().then(|| std::slice::from_raw_parts(v as *const u16, len as usize))
        };
        let lang = ask("\\VarFileInfo\\Translation").filter(|v| v.len() >= 2).map_or("040904b0".into(), |v| format!("{:04x}{:04x}", v[0], v[1]));
        let mut last = String::new();
        for k in ["ProductName", "FileDescription", "ProductVersion", "CompanyName", "LegalCopyright"] {
            if let Some(v) = ask(&format!("\\StringFileInfo\\{lang}\\{k}")) {
                let s = String::from_utf16_lossy(v).trim_matches(['\0', ' ']).to_string();
                if !s.is_empty() && s != last {
                    o += &format!("{s}\n");
                    last = s
                }
            }
        }
    }
    let pe = head.get(60..64).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
    let machine = pe.and_then(|i| head.get(i + 4..i + 6)).map(|b| u16::from_le_bytes([b[0], b[1]]));
    o += match machine.filter(|_| head.starts_with(b"MZ")) {
        Some(0x8664) => "x64",
        Some(0xAA64) => "ARM64",
        Some(0x14C) => "x86",
        _ => "",
    };
    if o.trim().is_empty() {
        t("no_text").into()
    } else {
        o.trim().into()
    }
}

pub fn hex(d: &[u8]) -> String {
    d.chunks(16)
        .take(1024)
        .enumerate()
        .map(|(i, c)| {
            let h: String = (0..16).map(|k| c.get(k).map_or("   ".into(), |b| format!("{b:02x} ")) + if k == 7 { " " } else { "" }).collect();
            let a: String = c.iter().map(|b| if (32..127).contains(b) { *b as char } else { '·' }).collect();
            format!("{:08x}  {h} {a}\n", i * 16)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn json() {
        let j = Json::parse(r#" {"a":[1,-2.5e1,true,null],"b":{"c":"x\n\u00f1\ud83d\ude00\"\\"}} "#).unwrap();
        assert_eq!(j.get("a").unwrap().at(1).unwrap().num(), Some(-25.));
        assert_eq!(j.get("b").unwrap().get("c").unwrap().str(), Some("x\nñ😀\"\\"));
        assert!(Json::parse("{\"a\":}").is_none() && Json::parse("[1").is_none() && Json::parse(&"[".repeat(9999)).is_none());
        assert_eq!(indent(r#"{"a":[1,2],"b":{},"c":"x,{\"y"}"#), "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {},\n  \"c\": \"x,{\\\"y\"\n}");
    }
    #[test]
    fn notebooks() {
        let s = r##"{"cells":[{"cell_type":"markdown","source":["# Hi"]},{"cell_type":"code","source":"x = 1","outputs":[{"text":["1\n"]}]}]}"##;
        let (t, m) = notebook(s).unwrap();
        assert!(t.starts_with("Hi") && t.contains("x = 1\n  │ 1") && m.iter().any(|m| m.2 == 1), "{t:?}");
    }
    #[test]
    fn sql_columns() {
        let (c, id) = columns(
            "CREATE TABLE t (id INTEGER PRIMARY KEY, \"full name\" TEXT, price DECIMAL(10,2) DEFAULT 0, [odd one] INT, FOREIGN KEY(id) REFERENCES x(id))",
        );
        assert_eq!((c.join("|"), id), ("id|full name|price|odd one".into(), Some(0)));
    }
    #[test]
    fn torrents() {
        let s = torrent(b"d8:announce3:url4:infod5:filesld6:lengthi2048e4:pathl1:a1:beee4:name3:abcee").unwrap();
        assert!(s.starts_with("abc\n") && s.contains("a/b"), "{s}");
        assert!(torrent(b"d4:info").is_none() && torrent(b"99999999999:x").is_none());
    }
    #[test]
    fn sqlite_sample() {
        // Made by the sqlite3 command: two tables, one with more rows than fit in a page
        let Ok(d) = std::fs::read("tests/sample.db") else { return };
        let (names, text, n) = sqlite(&d, 1).unwrap();
        assert_eq!((names.join(","), n), ("people,numbers".into(), 3000));
        assert!(text.contains("2999") || text.contains("499"));
        let (_, text, n) = sqlite(&d, 0).unwrap();
        assert!(n == 2 && text.contains("Ana") && text.contains("id"), "{text}");
    }
}
