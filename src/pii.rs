#[derive(Clone, Debug)]
pub struct Word {
    pub t: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub line: usize,
}
/// Words that open an address when a number follows right away, as in "Cra 45 # 12-30".
const STREETS: &[&str] = &["calle", "carrera", "cra", "cll", "cl", "kr", "kra", "cr", "diagonal", "dg", "transversal", "tv", "avenida", "av", "manzana", "mz"];
/// Words that open an address with a name first, as in "Rua Augusta, 120".
const STREET_FIRST: &[&str] = &[
    "calle",
    "avenida",
    "av",
    "paseo",
    "plaza",
    "rua",
    "travessa",
    "via",
    "viale",
    "piazza",
    "corso",
    "rue",
    "avenue",
    "boulevard",
    "strada",
    "ulica",
    "ul",
    "улица",
    "ул",
    "вулиця",
    "вул",
    "jalan",
    "jl",
    "đường",
    "ulice",
];
/// Words that close an address, as in "221 Baker Street".
const STREET_LAST: &[&str] = &[
    "street",
    "st",
    "road",
    "rd",
    "avenue",
    "ave",
    "lane",
    "ln",
    "drive",
    "dr",
    "boulevard",
    "blvd",
    "court",
    "ct",
    "terrace",
    "cadde",
    "caddesi",
    "sokak",
    "utca",
    "út",
];
/// Endings of street names written as one word, as in "Hauptstraße 12".
const STREET_ENDINGS: &[&str] = &["straße", "strasse", "str", "straat", "laan", "gatan", "vägen", "gade", "vej"];
const SECRETS: &[&str] =
    &["sk-", "sk_", "pk_", "rk_", "ghp_", "gho_", "ghs_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "AKIA", "ASIA", "AIza", "eyJ", "npm_", "hf_", "SG."];
const PASSWORDS: &[&str] = &[
    "password",
    "passwort",
    "contraseña",
    "clave",
    "senha",
    "wachtwoord",
    "hasło",
    "пароль",
    "parola",
    "şifre",
    "密码",
    "密碼",
    "パスワード",
    "비밀번호",
    "token",
    "secret",
    "apikey",
    "api_key",
    "pin",
];
fn capital(s: &str) -> bool {
    s.chars().find(|c| c.is_alphabetic()).is_some_and(|c| c.is_uppercase())
}
fn is_ip(s: &str) -> bool {
    let s = s.trim_matches(['(', ')', ',', ';']).split(':').next().unwrap_or("");
    let p: Vec<&str> = s.split('.').collect();
    p.len() == 4 && p.iter().all(|x| x.len() <= 3 && x.parse::<u16>().is_ok_and(|n| n < 256))
}
fn is_secret(s: &str) -> bool {
    let s = s.rsplit(['=', '"', '\'']).find(|x| x.len() > 5).unwrap_or(s);
    let has = |f: fn(&char) -> bool| s.chars().any(|c| f(&c));
    let mixed = has(char::is_ascii_digit) && has(char::is_ascii_lowercase) && has(char::is_ascii_uppercase);
    SECRETS.iter().any(|p| s.starts_with(p)) && s.len() >= 16 || s.len() >= 32 && mixed && !s.contains(['/', '\\'])
}
/// Letters that text recognition writes instead of digits.
fn looks_numeric(s: &str) -> bool {
    !s.is_empty() && s.len() <= 4 && s.chars().all(|c| c.is_ascii_digit() || "OoQDIlSB".contains(c))
}
/// Something with the shape of an IBAN, for when one letter was read wrong and the check digits fail.
fn iban_shape(p: &[Word]) -> Option<usize> {
    let b = p.first()?.t.as_bytes();
    let group = |w: &&Word| w.t.len() <= 4 && w.t.chars().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase());
    let start = b.len() == 4 && b[0].is_ascii_uppercase() && b[1].is_ascii_uppercase() && (looks_numeric(&p[0].t[2..]));
    let n = p.iter().skip(1).take(9).take_while(group).count();
    (start && n >= 3 && p[1..n].iter().all(|w| w.t.len() == 4)).then_some(n + 1)
}
/// How many words from the start form a valid bank account number (IBAN).
fn iban(p: &[Word]) -> Option<usize> {
    let mut s = String::new();
    for (k, w) in p.iter().enumerate().take(10) {
        s += w.t.trim_matches([',', '.', ';', ':']);
        let b = s.as_bytes();
        if s.len() > 34
            || !b.iter().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
            || b.len() >= 4 && !(b[0].is_ascii_uppercase() && b[1].is_ascii_uppercase() && b[2].is_ascii_digit() && b[3].is_ascii_digit())
        {
            return None;
        }
        if s.len() >= 15 {
            let rest = b[4..].iter().chain(&b[..4]).fold(0u32, |a, c| {
                if c.is_ascii_digit() {
                    (a * 10 + (c - b'0') as u32) % 97
                } else {
                    (a * 100 + (c - b'A') as u32 + 10) % 97
                }
            });
            if rest == 1 {
                return Some(k + 1);
            }
        }
    }
    None
}
/// How many words from the start form an address in one of the ways used outside Latin America.
fn address(p: &[Word]) -> Option<usize> {
    let clean = |w: &Word| w.t.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    let first = clean(p.first()?);
    let number = |w: &Word| w.t.starts_with(|c: char| c.is_ascii_digit()) && digits(&w.t) <= 5 && !w.t.contains([':', '%']);
    let next = p.get(1)?;
    if STREET_FIRST.contains(&first.as_str()) && capital(&next.t) {
        let k = p.iter().take(7).skip(2).position(|w| number(w))?;
        return Some(k + 3);
    }
    if STREET_ENDINGS.iter().any(|e| first.ends_with(e) && first.len() > e.len() + 2) && number(next) {
        return Some(2);
    }
    if number(&p[0]) {
        let second = clean(next);
        // "12 rue de la Paix" and "221 Baker Street"
        if matches!(second.as_str(), "rue" | "avenue" | "boulevard" | "bd" | "impasse" | "chemin") && p.len() > 2 {
            return Some(p.len().min(7));
        }
        let k = p.iter().take(6).skip(1).position(|w| STREET_LAST.contains(&clean(w).as_str()) && capital(&w.t))? + 1;
        return (k > 1 && p[1..k].iter().all(|w| capital(&w.t) || digits(&w.t) > 0)).then_some(k + 1);
    }
    None
}
fn digits(s: &str) -> usize {
    s.chars().filter(|c| c.is_ascii_digit()).count()
}
fn is_numeric(s: &str) -> bool {
    digits(s) > 0 && s.chars().all(|c| c.is_ascii_digit() || "()+-.,:;#".contains(c))
}
fn is_date(s: &str) -> bool {
    let p: Vec<&str> = s.split(['-', '/', '.']).collect();
    p.len() == 3
        && p.iter().all(|x| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit()))
        && (p[0].len() == 4 && p[1].len() <= 2 && p[2].len() <= 2 || p[2].len() == 4 && p[0].len() <= 2 && p[1].len() <= 2)
}

pub fn find_pii(p: &[Word]) -> Vec<(usize, usize)> {
    let mut v = vec![];
    let mut i = 0;
    while i < p.len() {
        let l = p[i].line;
        let end = (i..p.len()).find(|k| p[*k].line != l).unwrap_or(p.len());
        let t = p[i].t.as_str();
        let lower = t.to_lowercase();
        let lower = lower.trim_matches(|c: char| !c.is_alphanumeric());
        if t.contains('@') && t.chars().count() > 3 {
            v.push((i, i + 1));
            i += 1;
            continue;
        }
        if is_ip(t) || is_secret(t) {
            v.push((i, i + 1));
            i += 1;
            continue;
        }
        if let Some(n) = iban(&p[i..end]).or_else(|| iban_shape(&p[i..end])).or_else(|| address(&p[i..end])) {
            v.push((i, i + n));
            i += n;
            continue;
        }
        if PASSWORDS.contains(&lower) && t.ends_with([':', '=', '：']) && i + 1 < end {
            v.push((i + 1, i + 2));
            i += 2;
            continue;
        }
        if STREETS.contains(&lower) && p[i + 1..end].iter().take(2).any(|x| digits(&x.t) > 0) {
            v.push((i, end));
            i = end;
            continue;
        }
        if is_numeric(t) && !is_date(t) {
            let mut f = i + 1;
            while f < end && is_numeric(&p[f].t) && !is_date(&p[f].t) {
                f += 1
            }
            let n: usize = p[i..f].iter().map(|x| digits(&x.t)).sum();
            let money = i > 0 && p[i - 1].line == l && p[i - 1].t.ends_with('$');
            if n >= 7 && !money {
                while f < end && looks_numeric(&p[f].t) {
                    f += 1
                }
                v.push((i, f))
            }
            i = f;
            continue;
        }

        if !t.contains(['$', '/']) && t.split(|c: char| !(c.is_ascii_digit() || "+-.".contains(c))).any(|x| digits(x) >= 7 && !is_date(x)) {
            v.push((i, i + 1))
        }
        i += 1
    }
    v
}
#[cfg(test)]
mod t {
    use super::*;
    fn l(t: &str, n: usize) -> Vec<Word> {
        t.split(' ').map(|t| Word { t: t.into(), x: 0., y: 0., w: 1., h: 1., line: n }).collect()
    }
    fn que(t: &str) -> Vec<String> {
        let p = l(t, 0);
        find_pii(&p).iter().map(|(a, b)| p[*a..*b].iter().map(|x| x.t.clone()).collect::<Vec<_>>().join(" ")).collect()
    }
    #[test]
    fn finds() {
        assert_eq!(que("Escribe a ana@x.co hoy"), ["ana@x.co"]);
        assert_eq!(que("Cel 300 123 45 67 ya"), ["300 123 45 67"]);
        assert_eq!(que("CC 1.020.345.678"), ["1.020.345.678"]);
        assert_eq!(que("Tel:3001234567"), ["Tel:3001234567"]);
        assert_eq!(que("Entregar en Cra 45 # 12-30 apto 501"), ["Cra 45 # 12-30 apto 501"]);
        assert_eq!(que("(601) 745-1234"), ["(601) 745-1234"]);
    }
    #[test]
    fn avoids_false_positives() {
        for t in ["Total $ 1.234.500", "$1.234.500", "Fecha 26/12/2026", "2026-12-26 19:30", "Pedido 1234", "Mesa 4 calle", "av. de la paz", "2 combos 38.900"]
        {
            assert!(que(t).is_empty(), "{t}: {:?}", que(t))
        }
    }
    #[test]
    fn finds_around_the_world() {
        for (t, x) in [
            ("Pay to DE89 3704 0044 0532 0130 00 today", "DE89 3704 0044 0532 0130 00"),
            ("Iban ES9121000418450200051332", "ES9121000418450200051332"),
            ("IBAN: DE89 3704 0044 0532 0130 OO", "DE89 3704 0044 0532 0130 OO"),
            ("Call 300 123 45 6O now", "300 123 45 6O"),
            ("Server 10.0.0.1 is up", "10.0.0.1"),
            ("key sk-abcdef1234567890abcd ok", "sk-abcdef1234567890abcd"),
            ("Password: hunter2 done", "hunter2"),
            ("Live at 221 Baker Street, London", "221 Baker Street,"),
            ("Hauptstraße 12, Berlin", "Hauptstraße 12,"),
            ("Rua Augusta, 120 São Paulo", "Rua Augusta, 120"),
            ("Via Roma 10 Milano", "Via Roma 10"),
            ("12 rue de Rivoli Paris", "12 rue de Rivoli Paris"),
            ("Card 4111 1111 1111 1111", "4111 1111 1111 1111"),
        ] {
            assert_eq!(que(t), [x], "{t}")
        }
        for t in [
            "Go via 2 routes",
            "Version 1.2.3",
            "I have 3 dogs on the street",
            "Your password is safe",
            "10 best ways to drive",
            "DE89 is a prefix",
            "Skip step 4",
            "https://example.com/a/very/long/path/With/Things/123456",
        ] {
            assert!(que(t).is_empty(), "{t}: {:?}", que(t))
        }
    }
    #[test]
    fn does_not_join_lines() {
        let mut p = l("300 123", 0);
        p.extend(l("45 67", 1));
        assert!(find_pii(&p).is_empty());
    }
}
