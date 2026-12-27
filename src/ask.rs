//! Optional and off by default: ask an AI assistant about a screenshot, through a command line program the user already has.
//!
//! Hidden behind Shift + right click on the tray icon. Snipeek stores no key and talks to no server by itself: it runs the
//! user's own program, with every tool disabled, and only after the user types a question and presses Enter.
//!
//! To support another assistant, add it to `ASSISTANTS` and write how it is called in `ask`.
use crate::{
    config, docs,
    i18n::{t, tf},
    image,
    ui::{color, copy_text, rect_f, to_front, Ink},
};
use std::{
    cell::RefCell,
    io::Write,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::{Direct2D::*, DirectWrite::*},
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};
use windows_numerics::Vector2;

const M_ANSWER: u32 = WM_APP + 1;
const WIDTH: f32 = 640.;
const TOP: f32 = 58.;

/// Name in the settings file, name shown to people and command.
pub const ASSISTANTS: &[(&str, &str, &str)] = &[("claude", "Claude", "claude")];

/// The assistant chosen in the settings, if any.
pub fn chosen() -> Option<&'static (&'static str, &'static str, &'static str)> {
    let c = config::load().assistant;
    ASSISTANTS.iter().find(|a| a.0 == c)
}

/// Where the command is, if it is installed.
pub fn find(command: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("USERPROFILE")?).join(".local\\bin");
    let paths = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&paths)
        .filter(|p| p.is_absolute())
        .chain([home])
        .flat_map(|d| ["exe", "cmd"].map(|e| d.join(format!("{command}.{e}"))))
        .find(|p| p.is_file())
}

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            o.push(if i <= c.len() { A[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' })
        }
    }
    o
}

fn json_string(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o += "\\\"",
            '\\' => o += "\\\\",
            '\n' => o += "\\n",
            c if (c as u32) < 32 => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o + "\""
}

/// Reads the string that follows `"key":` in a line of JSON.
fn json_field(line: &str, key: &str) -> Option<String> {
    let rest = line.split_once(&format!("\"{key}\":\""))?.1;
    let mut o: Vec<u16> = vec![];
    let mut c = rest.chars();
    loop {
        let x = match c.next()? {
            '"' => return Some(String::from_utf16_lossy(&o)),
            '\\' => match c.next()? {
                'n' => '\n',
                't' => '\t',
                'r' => continue,
                'u' => {
                    let h: String = c.by_ref().take(4).collect();
                    o.push(u16::from_str_radix(&h, 16).ok()?);
                    continue;
                }
                x => x,
            },
            x => x,
        };
        o.extend_from_slice(x.encode_utf16(&mut [0; 2]));
    }
}

fn ask(question: &str, png: &[u8]) -> Option<String> {
    let a = chosen()?;
    match a.0 {
        "claude" => ask_claude(find(a.2)?, question, png),
        _ => None,
    }
}

fn ask_claude(program: PathBuf, question: &str, png: &[u8]) -> Option<String> {
    // An empty folder, so no project settings are picked up
    let folder = config::data_path("assistant");
    let _ = std::fs::create_dir_all(&folder);
    let mut p = Command::new(program)
        .args([
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--tools",
            "",
            "--strict-mcp-config",
            "--no-session-persistence",
        ])
        .current_dir(folder)
        .creation_flags(0x0800_0000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let msg = format!(
        "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":[{{\"type\":\"image\",\"source\":{{\"type\":\"base64\",\"media_type\":\"image/png\",\"data\":\"{}\"}}}},{{\"type\":\"text\",\"text\":{}}}]}}}}\n",
        base64(png),
        json_string(question)
    );
    p.stdin.take()?.write_all(msg.as_bytes()).ok()?;
    let out = p.wait_with_output().ok()?;
    let out = String::from_utf8_lossy(&out.stdout);
    let last = out.lines().rev().find(|l| l.contains("\"type\":\"result\""))?;
    json_field(last, "result")
}

struct Ask {
    wnd: HWND,
    ink: Ink,
    dpi: f32,
    png: Vec<u8>,
    question: String,
    answer: Option<String>,
    waiting: bool,
    note: &'static str,
    scroll: f32,
    x: i32,
    y: i32,
}
thread_local! { static ASK: RefCell<Option<Ask>> = const { RefCell::new(None) }; }
fn with_ask<T>(f: impl FnOnce(&mut Ask) -> T) -> Option<T> {
    ASK.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

impl Ask {
    unsafe fn paint(&mut self) {
        let (body, marks) = match (&self.answer, self.waiting) {
            (Some(a), _) => docs::markdown(a),
            (None, true) => (t("ask_waiting").to_string(), vec![]),
            _ => (tf("ask_privacy", chosen().map_or("", |a| a.1)), vec![]),
        };
        let soft = self.answer.is_none();
        let Ok(l) = self.ink.layout(&body, if soft { 12.5 } else { 14.5 }, 400, WIDTH - 48., 1e6, true) else { return };
        for k in marks {
            let r = DWRITE_TEXT_RANGE { startPosition: k.0, length: k.1 };
            let _ = if k.2 == 1 { l.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, r) } else { l.SetFontFamilyName(w!("Cascadia Mono"), r) };
        }
        let mut m = DWRITE_TEXT_METRICS::default();
        let _ = l.GetMetrics(&mut m);
        let screen = GetSystemMetrics(SM_CYSCREEN) as f32 / self.dpi;
        let view = m.height.min(screen * 0.55);
        self.scroll = self.scroll.clamp(0., (m.height - view).max(0.));
        let h = TOP + view + if soft { 26. } else { 58. };
        let _ = self.ink.paint(self.wnd, self.x, self.y, WIDTH, h, self.dpi, |g| {
            let b = g.CreateSolidColorBrush(&color(0xFF15161D), None)?;
            let r = D2D1_ROUNDED_RECT { rect: rect_f(1., 1., WIDTH - 2., h - 2.), radiusX: 16., radiusY: 16. };
            g.FillRoundedRectangle(&r, &b);
            let empty = self.question.is_empty();
            let shown = if empty { t("ask_hint").to_string() } else { format!("{}|", self.question) };
            let q = self.ink.layout(&shown, 17., 400, WIDTH - 48., 30., false)?;
            b.SetColor(&color(if empty { 0xFF8D91A3 } else { 0xFFF4F5FA }));
            g.DrawTextLayout(Vector2 { X: 24., Y: 17. }, &q, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            g.PushAxisAlignedClip(&rect_f(0., TOP, WIDTH, view), D2D1_ANTIALIAS_MODE_ALIASED);
            b.SetColor(&color(if soft { 0xFF9CA0B2 } else { 0xFFDFE1EA }));
            g.DrawTextLayout(Vector2 { X: 24., Y: TOP - self.scroll }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
            g.PopAxisAlignedClip();
            if !soft {
                let n = self.ink.layout(if self.note.is_empty() { t("ask_copy") } else { self.note }, 12., 600, WIDTH - 48., 20., false)?;
                b.SetColor(&color(if self.note.is_empty() { 0xFF8D91A3 } else { 0xFF5FD18B }));
                g.DrawTextLayout(Vector2 { X: 24., Y: h - 36. }, &n, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            }
            b.SetColor(&color(0xFF34374A));
            g.DrawRoundedRectangle(&r, &b, 1.2, None);
            Ok(())
        });
    }

    unsafe fn send(&mut self) {
        if self.waiting || self.question.trim().is_empty() {
            return;
        }
        (self.waiting, self.answer, self.note, self.scroll) = (true, None, "", 0.);
        self.paint();
        let (h, q, png) = (self.wnd.0 as isize, self.question.clone(), self.png.clone());
        std::thread::spawn(move || {
            let a = ask(&q, &png).unwrap_or_else(|| t("ask_failed").into());
            let _ = PostMessageW(Some(HWND(h as _)), M_ANSWER, WPARAM(0), LPARAM(Box::into_raw(Box::new(a)) as _));
        });
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_KEYDOWN if w.0 == 27 => PostQuitMessage(0),
        WM_KEYDOWN if w.0 == 13 => {
            with_ask(|a| a.send());
        }
        WM_KEYDOWN if w.0 == 0x43 && GetKeyState(0x11) < 0 => {
            with_ask(|a| {
                if let Some(x) = &a.answer {
                    copy_text(x);
                    a.note = t("text_copied");
                    a.paint()
                }
            });
        }
        WM_CHAR if w.0 == 8 => {
            with_ask(|a| {
                a.question.pop();
                a.paint()
            });
        }
        WM_CHAR if w.0 >= 32 && w.0 != 127 => {
            with_ask(|a| {
                if a.question.len() < 2000 {
                    a.question.extend(char::from_u32(w.0 as u32));
                    a.paint()
                }
            });
        }
        WM_MOUSEWHEEL => {
            with_ask(|a| {
                a.scroll -= (w.0 >> 16) as i16 as f32 * 0.6;
                a.paint()
            });
        }
        WM_LBUTTONDOWN => {
            let _ = ReleaseCapture();
            SendMessageW(h, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(l));
        }
        WM_MOVE => {
            with_ask(|a| (a.x, a.y) = ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16) as i16 as i32));
        }
        WM_RBUTTONUP | WM_CLOSE => PostQuitMessage(0),
        M_ANSWER => {
            let x = *Box::from_raw(l.0 as *mut String);
            with_ask(|a| {
                a.waiting = false;
                a.answer = Some(x);
                a.paint()
            });
        }
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

pub unsafe fn run() -> Result<()> {
    let Some(path) = std::env::args().nth(2) else { return Ok(()) };
    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    // Large screens are reduced: it is faster and the text stays readable
    let small = image::open_file(&path, 1920, 1920)?.0;
    image::save(&small, &path)?;
    let png = std::fs::read(&path).unwrap_or_default();
    let _ = std::fs::remove_file(&path);
    let i: HINSTANCE = GetModuleHandleW(None)?.into();
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: i,
        lpszClassName: w!("SnipeekAsk"),
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        ..Default::default()
    });
    let h =
        CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED, w!("SnipeekAsk"), w!("Snipeek"), WS_POPUP, 0, 0, 10, 10, None, None, Some(i), None)?;
    let dpi = GetDpiForSystem() as f32 / 96.;
    let (x, y) = ((GetSystemMetrics(SM_CXSCREEN) - (WIDTH * dpi) as i32) / 2, GetSystemMetrics(SM_CYSCREEN) / 5);
    ASK.with(|a| {
        *a.borrow_mut() =
            Some(Ask { wnd: h, ink: Ink::new().unwrap(), dpi, png, question: String::new(), answer: None, waiting: false, note: "", scroll: 0., x, y })
    });
    with_ask(|a| a.paint());
    let _ = ShowWindow(h, SW_SHOW);
    to_front(h);
    let mut m = MSG::default();
    while GetMessageW(&mut m, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encodes() {
        assert_eq!((base64(b"Man"), base64(b"Ma"), base64(b"M"), base64(b"")), ("TWFu".into(), "TWE=".into(), "TQ==".into(), "".into()));
        assert_eq!(json_string("a\"b\\\n\u{1}ñ"), "\"a\\\"b\\\\\\n\\u0001ñ\"");
    }
    /// Uses the real program and a little of its quota, so it only runs when SNIPEEK_ASK names a picture.
    #[test]
    fn real_answer() {
        let Ok(f) = std::env::var("SNIPEEK_ASK") else { return };
        let a = ask_claude(find("claude").unwrap(), "Which number is written in the picture? Answer only the number.", &std::fs::read(f).unwrap());
        println!("ANSWER {a:?}");
        assert!(a.unwrap().contains("4821"));
    }
    #[test]
    fn decodes() {
        let l = r#"{"type":"result","result":"Hi \"you\"\n\u00f1 \ud83d\ude00 é","x":1}"#;
        assert_eq!(json_field(l, "result").unwrap(), "Hi \"you\"\nñ 😀 é");
        assert_eq!(json_field(l, "nope"), None);
    }
}
