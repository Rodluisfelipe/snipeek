//! Settings: a small text file in `%APPDATA%\Snipeek`, or next to the program when a file called `portable` is there.
use std::path::PathBuf;
use windows::{
    core::*,
    Win32::{Foundation::*, Globalization::*, System::Registry::*},
};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const KEYBOARD: PCWSTR = w!("Control Panel\\Keyboard");
const PRINT_SCREEN: PCWSTR = w!("PrintScreenKeyForSnippingEnabled");

#[derive(Clone, PartialEq, Debug)]
pub struct Config {
    pub language: String,
    pub preview: bool,
    pub print_screen: bool,
    /// Program that answers questions about a screenshot: `off`, or `claude`. Hidden on purpose, see `ask.rs`.
    pub assistant: String,
}

pub fn data_path(name: &str) -> PathBuf {
    let exe = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_default();
    let dir = if exe.join("portable").exists() { exe } else { PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Snipeek") };
    let _ = std::fs::create_dir_all(&dir);
    dir.join(name)
}

fn read(text: &str) -> Config {
    let get = |k: &str| text.lines().filter_map(|l| l.split_once('=')).find(|x| x.0.trim() == k).map(|x| x.1.trim().to_string());
    let on = |k: &str| get(k).is_none_or(|x| x != "off");
    Config {
        language: get("language").unwrap_or("auto".into()),
        preview: on("preview"),
        print_screen: on("print_screen"),
        assistant: get("assistant").unwrap_or("off".into()),
    }
}

pub fn load() -> Config {
    read(&std::fs::read_to_string(data_path("settings.txt")).unwrap_or_default())
}

fn write(c: &Config) -> String {
    let on = |b| if b { "on" } else { "off" };
    format!("language = {}\npreview = {}\nprint_screen = {}\nassistant = {}\n", c.language, on(c.preview), on(c.print_screen), c.assistant)
}

pub fn save(c: &Config) {
    let _ = std::fs::write(data_path("settings.txt"), write(c));
}

pub fn windows_languages() -> Vec<String> {
    unsafe {
        let (mut n, mut len) = (0, 0);
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut n, None, &mut len).is_err() {
            return vec![];
        }
        let mut b = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut n, Some(PWSTR(b.as_mut_ptr())), &mut len).is_err() {
            return vec![];
        }
        String::from_utf16_lossy(&b).split('\0').filter(|x| !x.is_empty()).map(String::from).collect()
    }
}

pub fn starts_with_windows() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, w!("Snipeek"), RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS }
}

pub fn start_with_windows(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Snipeek"));
            return;
        }
        let Ok(exe) = std::env::current_exe() else { return };
        let v: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain([0]).collect();
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("Snipeek"), REG_SZ.0, Some(v.as_ptr() as _), (v.len() * 2) as u32);
    }
}

/// Windows keeps Print Screen for its own Snipping Tool until this value is 0. The change applies after signing in again.
pub fn take_print_screen(on: bool) {
    let v: u32 = if on { 0 } else { 1 };
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, KEYBOARD, PRINT_SCREEN, REG_DWORD.0, Some(&v as *const _ as _), 4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let c = Config { language: "es".into(), preview: false, print_screen: true, assistant: "claude".into() };
        assert_eq!(read(&write(&c)), c);
        assert_eq!(read(""), Config { language: "auto".into(), preview: true, print_screen: true, assistant: "off".into() });
    }
}
