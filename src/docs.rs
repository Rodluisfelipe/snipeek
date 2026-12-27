use crate::i18n::{number, tf};
/// A styled range of text: start, length (UTF-16) and style. 1 bold, 2 inline code, 3 comment, 4 string, 5 keyword, 6 number.
pub type Mark = (u32, u32, u8);
fn n2(d: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(i..i + 2)?.try_into().ok()?) as usize)
}
fn n4(d: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?) as usize)
}
pub fn entry(d: &[u8], name: &str) -> Option<String> {
    String::from_utf8(entry_bytes(d, name)?).ok()
}
/// One file of a ZIP, decompressed.
pub fn entry_bytes(d: &[u8], index: &str) -> Option<Vec<u8>> {
    let f = d.windows(4).rposition(|x| x == b"PK\x05\x06")?;
    let (n, mut i) = (n2(d, f + 10)?, n4(d, f + 16)?);
    for _ in 0..n {
        if d.get(i..i + 4)? != b"PK\x01\x02" {
            return None;
        }
        let l = n2(d, i + 28)?;
        if d.get(i + 46..i + 46 + l)? == index.as_bytes() {
            let (met, shared, o) = (n2(d, i + 10)?, n4(d, i + 20)?, n4(d, i + 42)?);
            let a = o + 30 + n2(d, o + 26)? + n2(d, o + 28)?;
            let c = d.get(a..a + shared)?;
            let v = match met {
                0 => c.to_vec(),
                8 => miniz_oxide::inflate::decompress_to_vec_with_limit(c, 60_000_000).ok()?,
                _ => return None,
            };
            return Some(v);
        }
        i += 46 + l + n2(d, i + 30)? + n2(d, i + 32)?
    }
    None
}
pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.into();
    }
    let mut o = String::new();
    let mut r = s;
    while let Some(a) = r.find('&') {
        o += &r[..a];
        r = &r[a..];
        let Some(f) = r[..r.len().min(12)].find(';') else {
            o.push('&');
            r = &r[1..];
            continue;
        };
        match &r[1..f] {
            "amp" => o.push('&'),
            "lt" => o.push('<'),
            "gt" => o.push('>'),
            "quot" => o.push('"'),
            "apos" => o.push('\''),
            "nbsp" => o.push(' '),
            "ndash" => o.push('–'),
            "mdash" => o.push('—'),
            "hellip" => o.push('…'),
            "copy" => o.push('©'),
            "rsquo" => o.push('’'),
            "ldquo" => o.push('“'),
            "rdquo" => o.push('”'),
            "euro" => o.push('€'),
            x => {
                if let Some(c) =
                    x.strip_prefix('#').and_then(|x| x.strip_prefix('x').map_or(x.parse().ok(), |h| u32::from_str_radix(h, 16).ok())).and_then(char::from_u32)
                {
                    o.push(c)
                }
            }
        }
        r = &r[f + 1..]
    }
    o + r
}
pub fn tags(x: &str, mut f: impl FnMut(&str, &str)) {
    let mut r = x;
    while let Some(a) = r.find('<') {
        let Some(b) = r[a..].find('>') else { return };
        let t = &r[a + 1..a + b];
        r = &r[a + b + 1..];
        let s = &r[..r.find('<').unwrap_or(r.len())];
        f(t, s)
    }
}
pub fn is_tag(t: &str, n: &str) -> bool {
    t.strip_prefix(n).is_some_and(|r| r.is_empty() || r.starts_with([' ', '/']))
}
pub fn word(d: &[u8]) -> Option<String> {
    let x = entry(d, "word/document.xml")?;
    let mut s = String::new();
    let mut in_cell = false;
    tags(&x, |t, v| {
        if is_tag(t, "w:t") && !t.ends_with('/') {
            s += &unescape(v)
        } else if is_tag(t, "w:tab") {
            s += "    "
        } else if is_tag(t, "w:br") {
            s.push('\n')
        } else if is_tag(t, "w:tc") {
            in_cell = true
        } else if t == "/w:tc" {
            in_cell = false;
            while s.ends_with('\n') {
                s.pop();
            }
            s += "   |   "
        } else if t == "/w:tr" {
            s.push('\n')
        } else if t == "/w:p" {
            s.push('\n');
            if !in_cell {
                s.push('\n')
            }
        }
    });
    while s.contains("\n\n\n") {
        s = s.replace("\n\n\n", "\n\n")
    }
    Some(s.replace("   |   \n", "\n").trim().into())
}
pub fn slides(d: &[u8]) -> Option<String> {
    let mut s = String::new();
    for n in 1..300 {
        let Some(x) = entry(d, &format!("ppt/slides/slide{n}.xml")) else { break };
        s += &format!("— {} —\n", tf("slide", n));
        tags(&x, |t, v| {
            if is_tag(t, "a:t") {
                s += &unescape(v)
            } else if t == "/a:p" && !s.ends_with('\n') {
                s.push('\n')
            }
        });
        s.push('\n')
    }
    (!s.is_empty()).then_some(s)
}
pub fn attr(t: &str, n: &str) -> Option<String> {
    t.split_once(&format!(" {n}=\"")).and_then(|x| x.1.split_once('"')).map(|x| x.0.to_string())
}
fn sheets(d: &[u8]) -> Vec<(String, String)> {
    let (Some(l), Some(r)) = (entry(d, "xl/workbook.xml"), entry(d, "xl/_rels/workbook.xml.rels")) else { return vec![] };
    let mut rels = std::collections::HashMap::new();
    tags(&r, |t, _| {
        if is_tag(t, "Relationship") {
            if let (Some(i), Some(a)) = (attr(t, "Id"), attr(t, "Target")) {
                rels.insert(i, a.strip_prefix('/').map_or(format!("xl/{a}"), String::from));
            }
        }
    });
    let mut v = vec![];
    tags(&l, |t, _| {
        if is_tag(t, "sheet") && attr(t, "state").is_none_or(|s| s == "visible") {
            if let (Some(n), Some(a)) = (attr(t, "name"), attr(t, "r:id").and_then(|i| rels.get(&i).cloned())) {
                if a.contains("worksheets/") {
                    v.push((unescape(&n), a))
                }
            }
        }
    });
    v
}
pub fn civil_date(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let e = z.div_euclid(146097);
    let d = z.rem_euclid(146097);
    let y = (d - d / 1460 + d / 36524 - d / 146096) / 365;
    let n = d - (365 * y + y / 4 - y / 100);
    let m = (5 * n + 2) / 153;
    let me = if m < 10 { m + 3 } else { m - 9 };
    (y + e * 400 + (me <= 2) as i64, me, n - (153 * m + 2) / 5 + 1)
}
#[derive(Clone, Copy, PartialEq)]
pub enum NumFmt {
    Normal,
    Date,
    DateTime,
    Time,
    Percent,
}
impl NumFmt {
    /// Meaning of the formats every spreadsheet has, which files mention only by number.
    pub fn built_in(n: usize) -> Self {
        match n {
            14..=17 | 27..=31 | 36 | 50..=58 => NumFmt::Date,
            22 => NumFmt::DateTime,
            18..=21 | 45..=47 | 32..=35 => NumFmt::Time,
            9 | 10 => NumFmt::Percent,
            _ => NumFmt::Normal,
        }
    }
}
pub fn parse_format(c: &str) -> NumFmt {
    let mut l = String::new();
    let (mut q, mut k, mut skip) = (false, false, false);
    for x in c.split(';').next().unwrap_or("").to_lowercase().chars() {
        if skip {
            skip = false;
            continue;
        }
        match x {
            '\\' | '_' | '*' => skip = true,
            '"' => q = !q,
            '[' if !q => k = true,
            ']' if !q => k = false,
            _ if !q && !k => l.push(x),
            _ => {}
        }
    }
    let (d, h) = (l.contains('y') || l.contains('d'), l.contains('h') || l.contains('s') && l.contains(':'));
    if l.contains("general") {
        NumFmt::Normal
    } else if d && h {
        NumFmt::DateTime
    } else if d || l.contains("mmm") {
        NumFmt::Date
    } else if h {
        NumFmt::Time
    } else if l.contains('%') {
        NumFmt::Percent
    } else {
        NumFmt::Normal
    }
}
fn formats(d: &[u8]) -> Vec<NumFmt> {
    let Some(x) = entry(d, "xl/styles.xml") else { return vec![] };
    let mut own = std::collections::HashMap::new();
    let mut v = vec![];
    let mut inside = false;
    tags(&x, |t, _| {
        if is_tag(t, "numFmt") {
            if let (Some(i), Some(c)) = (attr(t, "numFmtId"), attr(t, "formatCode")) {
                own.insert(i, parse_format(&unescape(&c)));
            }
        } else if is_tag(t, "cellXfs") {
            inside = true
        } else if t == "/cellXfs" {
            inside = false
        } else if inside && is_tag(t, "xf") {
            let i = attr(t, "numFmtId").unwrap_or_default();
            v.push(own.get(&i).copied().unwrap_or(NumFmt::built_in(i.parse().unwrap_or(0))))
        }
    });
    v
}
pub fn format_number(n: f64, f: NumFmt, m1904: bool) -> String {
    if !matches!(f, NumFmt::Date | NumFmt::DateTime | NumFmt::Time) || !(0. ..2958466.).contains(&n) {
        return if f == NumFmt::Percent { number((n * 10000.).round() / 100.) + " %" } else { number(n) };
    }
    let mut seg = (n * 86400.).round() as i64;
    if f == NumFmt::Date {
        seg -= seg % 86400
    }
    let (d, s) = (seg / 86400, seg % 86400);
    let clock = format!("{}:{:02}", if f == NumFmt::Time { seg / 3600 } else { s / 3600 }, s / 60 % 60);
    if f == NumFmt::Time {
        return clock;
    }
    let (y, m, x) = civil_date(if m1904 { d - 24107 } else { d - 25569 + (d < 60) as i64 });
    let q = crate::i18n::date(y, m, x);
    if f == NumFmt::DateTime {
        q + " " + &clock
    } else {
        q
    }
}
pub fn excel(d: &[u8], index: usize) -> Option<(Vec<Vec<String>>, Vec<String>)> {
    let mut shared = vec![];
    if let Some(x) = entry(d, "xl/sharedStrings.xml") {
        let mut a = String::new();
        let mut phonetic = false;
        tags(&x, |t, v| {
            if is_tag(t, "si") {
                a.clear()
            } else if t == "/si" {
                shared.push(std::mem::take(&mut a))
            } else if is_tag(t, "rPh") {
                phonetic = true
            } else if t == "/rPh" {
                phonetic = false
            } else if is_tag(t, "t") && !phonetic {
                a += &unescape(v)
            }
        })
    }
    let hs = sheets(d);
    let h = entry(d, hs.get(index).or(hs.first()).map_or("xl/worksheets/sheet1.xml", |h| &h.1))?;
    let fs = formats(d);
    let m1904 = entry(d, "xl/workbook.xml").is_some_and(|x| x.contains("date1904=\"1\"") || x.contains("date1904=\"true\""));
    let mut f: Vec<Vec<String>> = vec![];
    let mut col = 0;
    let mut kind = String::new();
    let mut fo = NumFmt::Normal;
    tags(&h, |t, v| {
        if f.len() > 3000 {
            return;
        }
        if is_tag(t, "row") {
            f.push(vec![]);
            col = 0
        } else if is_tag(t, "c") {
            if let Some(r) = attr(t, "r") {
                col = r.bytes().take_while(|c| c.is_ascii_uppercase()).fold(0usize, |a, c| a * 26 + (c - b'A') as usize + 1).saturating_sub(1).min(200)
            }
            kind = attr(t, "t").unwrap_or_default();
            fo = attr(t, "s").and_then(|s| s.parse::<usize>().ok()).and_then(|s| fs.get(s)).copied().unwrap_or(NumFmt::Normal)
        } else if is_tag(t, "v") || is_tag(t, "t") {
            if let Some(u) = f.last_mut() {
                while u.len() <= col {
                    u.push(String::new())
                }
                let v = unescape(v);
                u[col] += &if kind == "s" {
                    v.parse::<usize>().ok().and_then(|i| shared.get(i)).cloned().unwrap_or_default()
                } else if kind == "b" {
                    if v == "1" { "TRUE" } else { "FALSE" }.into()
                } else if kind.is_empty() || kind == "n" {
                    v.parse().map_or(v, |n| format_number(n, fo, m1904))
                } else {
                    v
                }
            }
        }
    });
    Some((f, hs.into_iter().map(|h| h.0).collect()))
}
pub fn csv(t: &str) -> Vec<Vec<String>> {
    let p = t.lines().next().unwrap_or("");
    let s = [';', '\t', ',', '|'].into_iter().max_by_key(|c| p.matches(*c).count()).unwrap_or(',');
    let mut f = vec![];
    let mut u = vec![];
    let mut a = String::new();
    let mut q = false;
    let mut i = t.chars().peekable();
    while let Some(c) = i.next() {
        if q {
            if c == '"' {
                if i.peek() == Some(&'"') {
                    a.push('"');
                    i.next();
                } else {
                    q = false
                }
            } else {
                a.push(c)
            }
        } else if c == '"' {
            q = true
        } else if c == s {
            u.push(std::mem::take(&mut a))
        } else if c == '\n' {
            u.push(std::mem::take(&mut a));
            f.push(std::mem::take(&mut u));
            if f.len() > 3000 {
                return f;
            }
        } else if c != '\r' {
            a.push(c)
        }
    }
    if !a.is_empty() || !u.is_empty() {
        u.push(a);
        f.push(u)
    }
    f
}
pub fn table(f: &[Vec<String>]) -> String {
    let n = f.iter().map(|x| x.len()).max().unwrap_or(0);
    let shorten = |s: &str| {
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        if s.chars().count() > 34 {
            s.chars().take(33).collect::<String>() + "…"
        } else {
            s
        }
    };
    let g: Vec<Vec<String>> = f.iter().map(|x| x.iter().map(|y| shorten(y)).collect()).collect();
    let w: Vec<usize> = (0..n).map(|i| g.iter().filter_map(|x| x.get(i)).map(|x| x.chars().count()).max().unwrap_or(0)).collect();
    let num = |s: &str| s.chars().any(|c| c.is_ascii_digit()) && s.chars().all(|c| c.is_ascii_digit() || "$.,-% ".contains(c));
    g.iter()
        .map(|x| {
            x.iter()
                .enumerate()
                .filter(|(i, _)| w[*i] > 0)
                .map(|(i, y)| if num(y) { format!("{y:>0$}", w[i]) } else { format!("{y:<0$}", w[i]) })
                .collect::<Vec<_>>()
                .join("   ")
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
const KEYWORDS: &[&str] = &[
    "fn",
    "let",
    "mut",
    "pub",
    "use",
    "struct",
    "enum",
    "impl",
    "match",
    "mod",
    "const",
    "static",
    "async",
    "await",
    "function",
    "var",
    "return",
    "if",
    "else",
    "for",
    "while",
    "loop",
    "do",
    "switch",
    "case",
    "default",
    "break",
    "continue",
    "class",
    "new",
    "this",
    "self",
    "import",
    "from",
    "export",
    "extends",
    "try",
    "catch",
    "except",
    "finally",
    "throw",
    "raise",
    "def",
    "elif",
    "lambda",
    "with",
    "as",
    "in",
    "of",
    "is",
    "not",
    "and",
    "or",
    "pass",
    "yield",
    "global",
    "None",
    "True",
    "False",
    "null",
    "undefined",
    "true",
    "false",
    "void",
    "int",
    "string",
    "bool",
    "float",
    "double",
    "char",
    "public",
    "private",
    "protected",
    "using",
    "namespace",
    "interface",
    "type",
    "package",
    "func",
    "go",
    "defer",
    "select",
    "SELECT",
    "FROM",
    "WHERE",
    "INSERT",
    "UPDATE",
    "DELETE",
    "JOIN",
    "ORDER",
    "BY",
    "GROUP",
    "then",
    "fi",
    "done",
    "echo",
    "param",
    "foreach",
    "unsafe",
    "where",
    "trait",
    "typeof",
    "instanceof",
    "delete",
];
pub fn highlight(t: &str, ext: &str) -> Vec<Mark> {
    let hash_comments = matches!(ext, "py" | "sh" | "yml" | "yaml" | "toml" | "ps1" | "psm1" | "rb" | "env" | "conf" | "ini" | "dockerfile" | "r");
    let slash_comments = matches!(
        ext,
        "js" | "jsx"
            | "ts"
            | "tsx"
            | "mjs"
            | "cjs"
            | "rs"
            | "cs"
            | "java"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "css"
            | "scss"
            | "go"
            | "php"
            | "kt"
            | "swift"
            | "dart"
            | "slint"
            | "gradle"
    );
    let sql = ext == "sql";
    let markup = matches!(ext, "html" | "xml" | "svg" | "vue");
    if !(hash_comments || slash_comments || sql || markup || ext == "json") {
        return vec![];
    }
    let c: Vec<char> = t.chars().collect();
    let mut m = vec![];
    let (mut i, mut u) = (0usize, 0u32);
    let at_seq = |i: usize, s: &str| s.chars().enumerate().all(|(k, x)| c.get(i + k) == Some(&x));
    let is_word = |x: char| x.is_alphanumeric() || x == '_';
    while i < c.len() && m.len() < 9000 {
        let a = i;
        let k = if hash_comments && c[i] == '#' || slash_comments && at_seq(i, "//") && (i == 0 || c[i - 1] != ':') || sql && at_seq(i, "--") {
            while i < c.len() && c[i] != '\n' {
                i += 1
            }
            3
        } else if slash_comments && at_seq(i, "/*") {
            i += 2;
            while i < c.len() && !at_seq(i, "*/") {
                i += 1
            }
            i = (i + 2).min(c.len());
            3
        } else if markup && at_seq(i, "<!--") {
            while i < c.len() && !at_seq(i, "-->") {
                i += 1
            }
            i = (i + 3).min(c.len());
            3
        } else if c[i] == '"' || c[i] == '`' || c[i] == '\'' && !markup && !(ext == "rs" && !(c.get(i + 2) == Some(&'\'') || c.get(i + 1) == Some(&'\\'))) {
            let q = c[i];
            i += 1;
            while i < c.len() && c[i] != q && (q == '`' || c[i] != '\n') {
                i += if c[i] == '\\' { 2 } else { 1 }
            }
            i = (i + 1).min(c.len());
            4
        } else if c[i].is_ascii_digit() {
            while i < c.len() && (is_word(c[i]) || c[i] == '.') {
                i += 1
            }
            6
        } else if is_word(c[i]) {
            while i < c.len() && is_word(c[i]) {
                i += 1
            }
            let p: String = c[a..i].iter().collect();
            if KEYWORDS.contains(&p.as_str()) && !markup {
                5
            } else {
                0
            }
        } else {
            i += 1;
            0
        };
        let l: u32 = c[a..i].iter().map(|x| x.len_utf16() as u32).sum();
        if k > 0 {
            m.push((u, l, k))
        }
        u += l
    }
    m
}
/// Renders Markdown as plain text plus the ranges that need a style.
pub fn markdown(t: &str) -> (String, Vec<Mark>) {
    let mut s = String::new();
    let mut m = vec![];
    let mut n = 0u32;
    let mut first = true;
    fn push(s: &mut String, n: &mut u32, x: &str) {
        s.push_str(x);
        *n += x.encode_utf16().count() as u32
    }
    for l0 in t.replace('\r', "").split('\n') {
        if first && l0.trim().is_empty() {
            continue;
        }
        if !first {
            push(&mut s, &mut n, "\n")
        }
        first = false;
        let mut l = l0.to_string();
        let g = l.chars().take_while(|c| *c == '#').count();
        let heading = g > 0 && l[g..].starts_with(' ');
        if heading {
            l = l[g..].trim().replace("**", "")
        }
        let indent = l.len() - l.trim_start().len();
        if l[indent..].starts_with("- ") || l[indent..].starts_with("* ") {
            l = format!("{}•  {}", &l[..indent], l[indent + 2..].trim_start())
        }
        while let Some(a) = l.find("](") {
            let Some(i) = l[..a].rfind('[') else { break };
            let Some(f) = l[a..].find(')') else { break };
            l = format!("{}{}{}", &l[..i], &l[i + 1..a], &l[a + f + 1..])
        }
        if heading {
            let d = n;
            push(&mut s, &mut n, &l.replace('`', ""));
            m.push((d, n - d, 1));
            continue;
        }
        let mut r = l.as_str();
        while !r.is_empty() {
            if let Some(x) = r.strip_prefix("**") {
                if let Some(f) = x.find("**").filter(|f| *f > 0) {
                    let d = n;
                    push(&mut s, &mut n, &x[..f].replace('`', ""));
                    m.push((d, n - d, 1));
                    r = &x[f + 2..];
                    continue;
                }
            }
            if let Some(x) = r.strip_prefix('`') {
                if let Some(f) = x.find('`').filter(|f| *f > 0) {
                    let d = n;
                    push(&mut s, &mut n, &x[..f]);
                    m.push((d, n - d, 2));
                    r = &x[f + 1..];
                    continue;
                }
            }
            let c = r.chars().next().unwrap().len_utf8();
            let f = r[c..].find(['*', '`']).map_or(r.len(), |f| f + c);
            push(&mut s, &mut n, &r[..f]);
            r = &r[f..]
        }
    }
    (s, m)
}
#[cfg(test)]
mod t {
    use super::*;
    #[test]
    fn tables() {
        let f = csv("a;b;c\n\"x;1\";1.200;\"di \"\"ya\"\"\"\n");
        assert_eq!(f[1], ["x;1", "1.200", "di \"ya\""]);
        assert_eq!(table(&f), "a     b       c\nx;1   1.200   di \"ya\"");
        assert_eq!(unescape("a &amp; b &#241; &x"), "a & b ñ &x");
    }
    #[test]
    fn colors() {
        let t = "let ñ = \"a\\\"b\"; // hola 5\n";
        let m = highlight(t, "js");
        assert_eq!(m, [(0, 3, 5), (8, 6, 4), (16, 9, 3)]);
        assert!(highlight("hola 5", "txt").is_empty());
        assert_eq!(highlight("'a 5", "rs"), [(3, 1, 6)]);
        assert_eq!(highlight("x='", "py").len(), 1);
    }
    #[test]
    fn dates() {
        let g = |n, c| format_number(n, parse_format(c), false);
        assert_eq!(g(46382., "dd/mm/yyyy"), "2026-12-26");
        assert_eq!(g(46382.8125, "d/m/yy h:mm"), "2026-12-26 19:30");
        assert_eq!(g(0.5, "h:mm AM/PM"), "12:00");
        assert_eq!(g(1., "yyyy-mm-dd"), "1900-01-01");
        assert_eq!(g(0.19, "0%"), "19 %");
        assert!(
            parse_format("\"$\"#,##0;[Red]-\"$\"#,##0") == NumFmt::Normal
                && parse_format("#,##0 \"dias\"") == NumFmt::Normal
                && parse_format("[$-es-CO]mmm-yy") == NumFmt::Date
        );
        assert_eq!(civil_date(0), (1970, 1, 1));
        assert_eq!(civil_date(19782), (2024, 2, 29));
    }
    #[test]
    fn workbook() {
        let Ok(d) = std::env::var("MUESTRAS") else { return };
        let Ok(b) = std::fs::read(format!("{d}/hojas.xlsx")) else { return };
        let (f, n) = excel(&b, 1).unwrap();
        println!("{n:?}\n{}", table(&f));
        assert_eq!(n, ["Ventas", "Pagos & más"]);
        assert!(table(&f).contains("2026-12-26"));
    }
    #[test]
    fn office() {
        let Ok(d) = std::env::var("MUESTRAS") else { return };
        let l = |n: &str| std::fs::read(format!("{d}/{n}")).unwrap();
        let w = word(&l("w.docx")).unwrap();
        println!("WORD {w}");
        assert!(w.contains("Contrato de prueba ñ") && w.contains("celda 1   |   celda 2"));
        let e = table(&excel(&l("e.xlsx"), 0).unwrap().0);
        println!("EXCEL\n{e}");
        assert!(e.contains("38.900") && e.contains("Hamburguesa"));
        assert!(entry(&l("w.docx"), "nada").is_none());
    }
}
