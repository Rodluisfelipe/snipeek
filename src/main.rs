//! Snipeek: a screenshot tool and a spacebar file preview in one small native program.
//!
//! `snipeek` stays in the tray and only listens for keys. `snipeek snip`, `snipeek view [file]` and `snipeek pin` run as
//! separate short lived processes, so the memory they use goes back to Windows as soon as they close.
#![windows_subsystem = "windows"]
#![allow(unsafe_op_in_unsafe_fn, clippy::missing_safety_doc)]
mod ask;
mod config;
mod data;
mod docs;
mod font;
mod i18n;
mod image;
mod mesh;
mod office;
mod pii;
mod pin;
mod preview;
mod raster;
mod snip;
mod ui;

use config::Config;
use i18n::{t, tf, LANGUAGES};
use std::{cell::RefCell, time::Instant};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, Threading::*},
        UI::{
            Accessibility::{SetWinEventHook, HWINEVENTHOOK},
            HiDpi::*,
            Input::{KeyboardAndMouse::*, *},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
};

const M_TRAY: u32 = WM_APP + 1;
const REPO: PCWSTR = w!("https://github.com/rodluisfelipe/snipeek");
const C_SNIP: usize = 1;
const C_PREVIEW: usize = 2;
const C_PRINT: usize = 3;
const C_START: usize = 4;
const C_REPO: usize = 5;
const C_QUIT: usize = 6;
const C_LANG: usize = 100;
const C_ASSISTANT: usize = 50;

struct App {
    wnd: HWND,
    cfg: Config,
    /// Raw keyboard input is on only while File Explorer or the desktop is in front.
    listening: bool,
    space_down: bool,
    /// Last letter typed: a space right after it belongs to a file name search.
    typed: Option<Instant>,
}
thread_local! { static APP: RefCell<Option<App>> = const { RefCell::new(None) }; }
fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

unsafe fn launch(mode: &str) {
    if let Ok(exe) = std::env::current_exe() {
        if let Ok(p) = std::process::Command::new(exe).arg(mode).spawn() {
            let _ = AllowSetForegroundWindow(p.id());
        }
    }
}

unsafe extern "system" fn foreground_changed(_: HWINEVENTHOOK, _: u32, h: HWND, _: i32, _: i32, _: u32, _: u32) {
    listen(h)
}

unsafe fn listen(front: HWND) {
    let explorer = preview::is_explorer(&preview::class_name(front));
    with_app(|a| {
        let want = explorer && a.cfg.preview;
        if want != a.listening {
            let d = RAWINPUTDEVICE {
                usUsagePage: 1,
                usUsage: 6,
                dwFlags: if want { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
                hwndTarget: if want { a.wnd } else { HWND::default() },
            };
            if RegisterRawInputDevices(&[d], size_of::<RAWINPUTDEVICE>() as u32).is_ok() {
                a.listening = want;
                a.space_down = false;
            }
        }
    });
}

/// True when the keyboard is on the file list and not on the address bar, the search box or a rename box.
unsafe fn on_file_list() -> bool {
    let f = GetForegroundWindow();
    let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    preview::is_explorer(&preview::class_name(f))
        && GetGUIThreadInfo(GetWindowThreadProcessId(f, None), &mut g).is_ok()
        && matches!(preview::class_name(g.hwndFocus).as_str(), "DirectUIHWND" | "SysListView32")
}

unsafe fn on_raw_key(l: LPARAM) {
    let mut r = RAWINPUT::default();
    let mut n = size_of::<RAWINPUT>() as u32;
    if GetRawInputData(HRAWINPUT(l.0 as _), RID_INPUT, Some(&mut r as *mut _ as _), &mut n, size_of::<RAWINPUTHEADER>() as u32) == u32::MAX
        || r.header.dwType != RIM_TYPEKEYBOARD.0
    {
        return;
    }
    let k = r.data.keyboard;
    let down = k.Flags & 1 == 0;
    let open = FindWindowW(w!("SnipeekPreview"), w!("Snipeek preview")).ok();
    let tell = |m| {
        if let Some(h) = open {
            let _ = PostMessageW(Some(h), m, WPARAM(0), LPARAM(0));
        }
    };
    match k.VKey {
        0x20 => {
            let Some((repeat, typing)) = with_app(|a| {
                let was = a.space_down;
                a.space_down = down;
                (was, a.typed.is_some_and(|t| t.elapsed().as_millis() < 900))
            }) else {
                return;
            };
            let modifier = [0x10, 0x11, 0x12, 0x5B, 0x5C].iter().any(|k| GetAsyncKeyState(*k) < 0);
            if !down || repeat || typing || modifier {
                return;
            }
            if open.is_some() {
                tell(WM_CLOSE)
            } else if on_file_list() {
                launch("view")
            }
        }
        0x1B | 0x0D if down => tell(WM_CLOSE),
        0x21..=0x28 if !down => tell(preview::M_CHANGED),
        0x30..=0x5A if down => {
            with_app(|a| a.typed = Some(Instant::now()));
        }
        _ => {}
    }
}

unsafe fn hotkeys(h: HWND, cfg: &Config) {
    let _ = UnregisterHotKey(Some(h), 1);
    if cfg.print_screen {
        let _ = RegisterHotKey(Some(h), 1, MOD_NOREPEAT, VK_SNAPSHOT.0 as u32);
    }
    let _ = RegisterHotKey(Some(h), 2, MOD_CONTROL | MOD_NOREPEAT, VK_SNAPSHOT.0 as u32);
}

unsafe fn tray(h: HWND, add: bool) {
    let mut d = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: h,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: M_TRAY,
        ..Default::default()
    };
    if !add {
        let _ = Shell_NotifyIconW(NIM_DELETE, &d);
        return;
    }
    d.hIcon = GetModuleHandleW(None)
        .ok()
        .and_then(|m| LoadIconW(Some(m.into()), PCWSTR(1 as _)).ok())
        .or_else(|| LoadIconW(None, IDI_APPLICATION).ok())
        .unwrap_or_default();
    for (a, b) in d.szTip.iter_mut().zip("Snipeek".encode_utf16()) {
        *a = b
    }
    let _ = Shell_NotifyIconW(NIM_ADD, &d);
}

unsafe fn menu(h: HWND) {
    let Some(cfg) = with_app(|a| a.cfg.clone()) else { return };
    let (Ok(m), Ok(langs)) = (CreatePopupMenu(), CreatePopupMenu()) else { return };
    let check = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };
    let item = |m: HMENU, f, id: usize, s: &str| {
        let _ = AppendMenuW(m, f, id, &HSTRING::from(s));
    };
    item(langs, check(cfg.language == "auto"), C_LANG, t("language_auto"));
    for (i, l) in LANGUAGES.iter().enumerate() {
        item(langs, check(cfg.language == l.0), C_LANG + 1 + i, l.1);
    }
    item(m, MF_STRING, C_SNIP, t("take_snip"));
    let _ = SetMenuDefaultItem(m, C_SNIP as u32, 0);
    item(m, MF_SEPARATOR, 0, "");
    item(m, check(cfg.preview), C_PREVIEW, t("use_preview"));
    item(m, check(cfg.print_screen), C_PRINT, t("use_print_screen"));
    item(m, check(config::starts_with_windows()), C_START, t("start_with_windows"));
    item(m, MF_POPUP, langs.0 as usize, t("language"));
    if GetKeyState(VK_SHIFT.0 as i32) < 0 || cfg.assistant != "off" {
        if let Ok(a) = CreatePopupMenu() {
            item(a, check(cfg.assistant == "off"), C_ASSISTANT, t("assistant_off"));
            for (i, x) in ask::ASSISTANTS.iter().enumerate() {
                item(a, check(cfg.assistant == x.0), C_ASSISTANT + 1 + i, x.1);
            }
            item(m, MF_POPUP, a.0 as usize, t("assistant"));
        }
    }
    item(m, MF_SEPARATOR, 0, "");
    item(m, MF_STRING, C_REPO, t("website"));
    item(m, MF_STRING, C_QUIT, t("quit"));
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    let _ = SetForegroundWindow(h);
    let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY, p.x, p.y, None, h, None).0 as usize;
    let _ = DestroyMenu(m);
    let mut new = cfg.clone();
    match c {
        C_SNIP => launch("snip"),
        C_PREVIEW => new.preview = !cfg.preview,
        C_PRINT => {
            new.print_screen = !cfg.print_screen;
            config::take_print_screen(new.print_screen)
        }
        C_START => config::start_with_windows(!config::starts_with_windows()),
        C_REPO => {
            ShellExecuteW(None, w!("open"), REPO, None, None, SW_SHOWNORMAL);
        }
        C_QUIT => {
            let _ = DestroyWindow(h);
        }
        C_ASSISTANT => new.assistant = "off".into(),
        c if c > C_ASSISTANT && c < C_LANG => {
            let a = &ask::ASSISTANTS[c - C_ASSISTANT - 1];
            let say = |s: &str, f| MessageBoxW(Some(h), &HSTRING::from(s), w!("Snipeek"), f);
            if ask::find(a.2).is_none() {
                say(&tf("assistant_missing", a.1), MB_ICONINFORMATION);
            } else if cfg.assistant != a.0 && say(&tf("assistant_permission", a.1).replace("||", "\n\n"), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES {
                new.assistant = a.0.into()
            }
        }
        C_LANG => new.language = "auto".into(),
        c if c > C_LANG => new.language = LANGUAGES[c - C_LANG - 1].0.into(),
        _ => {}
    }
    if new != cfg {
        config::save(&new);
        hotkeys(h, &new);
        let restart = new.language != cfg.language;
        with_app(|a| a.cfg = new);
        listen(GetForegroundWindow());
        if restart {
            launch("restart");
            let _ = DestroyWindow(h);
        }
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_HOTKEY => launch("snip"),
        WM_INPUT => {
            on_raw_key(l);
            return DefWindowProcW(h, m, w, l);
        }
        M_TRAY if l.0 as u32 == WM_LBUTTONUP => launch("snip"),
        M_TRAY if l.0 as u32 == WM_RBUTTONUP => menu(h),
        WM_DESTROY => {
            tray(h, false);
            PostQuitMessage(0)
        }
        m if m != 0 && m == RegisterWindowMessageW(w!("TaskbarCreated")) => tray(h, true),
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

unsafe fn resident(restarting: bool) -> Result<()> {
    let _mutex = CreateMutexW(None, true, w!("Local\\Snipeek"))?;
    if GetLastError() == ERROR_ALREADY_EXISTS {
        if !restarting {
            return Ok(());
        }
        let r = WaitForSingleObject(_mutex, 5000);
        if r != WAIT_OBJECT_0 && r != WAIT_ABANDONED {
            return Ok(());
        }
    }
    let i: HINSTANCE = GetModuleHandleW(None)?.into();
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: i, lpszClassName: w!("SnipeekMain"), ..Default::default() });
    let h = CreateWindowExW(Default::default(), w!("SnipeekMain"), w!("Snipeek"), WS_POPUP, 0, 0, 0, 0, None, None, Some(i), None)?;
    let cfg = config::load();
    hotkeys(h, &cfg);
    APP.with(|a| *a.borrow_mut() = Some(App { wnd: h, cfg, listening: false, space_down: false, typed: None }));
    tray(h, true);
    SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(foreground_changed), 0, 0, WINEVENT_OUTOFCONTEXT);
    listen(GetForegroundWindow());
    let mut m = MSG::default();
    while GetMessageW(&mut m, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    Ok(())
}

fn main() -> Result<()> {
    i18n::init(&config::load().language);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        match std::env::args().nth(1).as_deref() {
            Some("snip") => snip::run(),
            Some("view") => preview::run(),
            Some("pin") => pin::run(),
            Some("ask") => ask::run(),
            Some("restart") => resident(true),
            _ => resident(false),
        }
    }
}
