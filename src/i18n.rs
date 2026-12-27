//! Interface texts. Each language is a plain `lang/xx.txt` file with `key = text` lines; missing keys fall back to English.
use std::{collections::HashMap, sync::OnceLock};

macro_rules! languages { ($($code:literal, $name:literal;)*) => { pub const LANGUAGES: &[(&str, &str, &str)] = &[$(($code, $name, include_str!(concat!("../lang/", $code, ".txt")))),*]; } }
include!("languages.in");

static CHOSEN: OnceLock<usize> = OnceLock::new();
static TEXTS: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();

pub fn parse(file: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    file.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim()))
}

/// Best match for a list of Windows language tags such as `pt-BR`, `zh-Hant-TW` or `es-CO`.
pub fn pick(tags: &[String]) -> usize {
    for tag in tags {
        let tag = tag.to_lowercase();
        let tag = match tag.as_str() {
            x if x.starts_with("zh") && ["hant", "tw", "hk", "mo"].iter().any(|k| x.split('-').any(|p| p == *k)) => "zh-tw",
            x if x.starts_with("zh") => "zh-cn",
            x if x.starts_with("nb") || x.starts_with("nn") => "no",
            x => x,
        };
        let base = tag.split('-').next().unwrap_or("");
        let find = |f: &dyn Fn(&str) -> bool| LANGUAGES.iter().position(|l| f(&l.0.to_lowercase()));
        if let Some(i) = find(&|c| c == tag).or_else(|| find(&|c| c == base)) {
            return i;
        }
    }
    0
}

/// `choice` is a language code or `auto` to follow Windows.
pub fn init(choice: &str) {
    let index = LANGUAGES.iter().position(|l| l.0 == choice).unwrap_or_else(|| pick(&crate::config::windows_languages()));
    let _ = CHOSEN.set(index);
}

pub fn language() -> &'static str {
    LANGUAGES[*CHOSEN.get_or_init(|| 0)].0
}

pub fn t(key: &'static str) -> &'static str {
    let texts = TEXTS.get_or_init(|| {
        let mut m: HashMap<_, _> = parse(LANGUAGES[0].2).collect();
        m.extend(parse(LANGUAGES[*CHOSEN.get_or_init(|| 0)].2));
        m
    });
    texts.get(key).copied().unwrap_or(key)
}

/// Text with one `{}` replaced.
pub fn tf(key: &'static str, value: impl std::fmt::Display) -> String {
    t(key).replacen("{}", &value.to_string(), 1)
}

/// Thousands and decimal separators of the chosen language.
pub fn separators() -> (char, char) {
    match language() {
        "en" | "zh-CN" | "zh-TW" | "ja" | "ko" | "he" | "hi" | "th" => (',', '.'),
        "fr" | "ru" | "uk" | "pl" | "cs" | "sv" | "no" | "fi" | "hu" => ('\u{a0}', ','),
        _ => ('.', ','),
    }
}

pub fn number(v: f64) -> String {
    let (th, de) = separators();
    let s = format!("{:.6}", v.abs());
    let (int, dec) = s.split_once('.').unwrap_or((&s, ""));
    let mut o = String::new();
    if v < 0. && s.bytes().any(|c| (b'1'..=b'9').contains(&c)) {
        o.push('-');
    }
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            o.push(th);
        }
        o.push(c);
    }
    let dec = dec.trim_end_matches('0');
    if !dec.is_empty() {
        o.push(de);
        o.push_str(dec);
    }
    o
}

/// Day, month and year in the order people expect in the chosen language.
pub fn date(y: i64, m: i64, d: i64) -> String {
    match language() {
        "zh-CN" | "zh-TW" | "ja" | "ko" | "hu" | "sv" | "en" => format!("{y:04}-{m:02}-{d:02}"),
        "de" | "ru" | "uk" | "pl" | "cs" | "tr" | "no" | "fi" | "ro" | "da" => format!("{d:02}.{m:02}.{y:04}"),
        _ => format!("{d:02}/{m:02}/{y:04}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_language_is_complete() {
        let en: HashMap<_, _> = parse(LANGUAGES[0].2).collect();
        for (code, name, file) in LANGUAGES {
            let m: HashMap<_, _> = parse(file).collect();
            for (k, v) in &en {
                let x = m.get(k).unwrap_or_else(|| panic!("{code} ({name}) is missing `{k}`"));
                assert!(!x.is_empty() && x.matches("{}").count() == v.matches("{}").count(), "{code}: bad `{k}`");
            }
            assert!(m.keys().all(|k| en.contains_key(k)), "{code} has unknown keys");
        }
    }
    #[test]
    fn picks_language() {
        let p = |t: &str| LANGUAGES[pick(&[t.into()])].0;
        assert_eq!((p("es-CO"), p("pt-BR"), p("zh-Hant-TW"), p("zh-CN"), p("xx-YY")), ("es", "pt", "zh-TW", "zh-CN", "en"));
        assert_eq!(LANGUAGES[pick(&["xx".into(), "fr-CA".into()])].0, "fr");
    }
    #[test]
    fn numbers() {
        assert_eq!((number(1234567.5), number(-0.0), number(999.)), ("1,234,567.5".into(), "0".into(), "999".into()));
    }
}
