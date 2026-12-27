use crate::{
    data, docs, font,
    i18n::{date, number, t as tr, tf},
    image::{self, Img},
    mesh::{self, Mesh},
    office, raster,
    ui::{color, copy_text, rect_f, Ink},
};
use std::{cell::RefCell, path::Path, sync::mpsc};
use windows::{
    core::*,
    Data::Pdf::PdfDocument,
    Storage::{StorageFile, Streams::InMemoryRandomAccessStream},
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::*,
            Gdi::*,
            Imaging::*,
        },
        Media::MediaFoundation::*,
        System::{
            Com::{StructuredStorage::PROPVARIANT, *},
            LibraryLoader::GetModuleHandleW,
            Variant::VARIANT,
            WinRT::*,
        },
        UI::{
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            Shell::{PropertiesSystem::*, *},
            WindowsAndMessaging::*,
        },
    },
};
use windows_numerics::Vector2;
pub const M_CHANGED: u32 = WM_APP + 1;
const M_LOADED: u32 = WM_APP + 2;
const HEADER: f32 = 46.;
const FOOTER: f32 = 34.;
const HIRES: u32 = 1 << 31;
const M_OCR: u32 = WM_APP + 3;
const MAX_TEXT: usize = 300_000;
const IMAGES: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "bmp", "dib", "rle", "webp", "heic", "heif", "hif", "avif", "tif", "tiff", "ico", "cur", "dds", "jxr",
    "wdp", "hdp", "jxl",
];
const RAW: &[&str] = &[
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "raf", "orf", "rw2", "pef", "srw", "x3f", "3fr", "fff", "iiq", "mrw", "erf", "kdc", "dcr",
    "mos", "rwl", "gpr",
];
const ARCHIVES: &[&str] = &[
    "rar", "7z", "tar", "tgz", "gz", "xz", "txz", "bz2", "tbz", "tbz2", "zst", "tzst", "lzma", "lzh", "lha", "iso", "cab", "cpio", "deb", "rpm", "xar", "pkg",
    "ar", "a", "wim", "crx", "warc",
];
const ZIPS: &[&str] = &[
    "zip",
    "jar",
    "war",
    "ear",
    "aar",
    "apk",
    "aab",
    "ipa",
    "nupkg",
    "vsix",
    "whl",
    "xpi",
    "appx",
    "msix",
    "msixbundle",
    "appxbundle",
    "mcpack",
    "mcworld",
    "kmz",
    "cbz",
    "zipx",
];
const VIDEO: &[&str] = &["mp4", "mov", "m4v", "avi", "wmv", "mkv", "webm", "3gp", "3g2", "m2ts", "mpg", "mpeg", "m1v", "m2v", "asf", "mp4v", "ogv"];
const AUDIO: &[&str] = &["mp3", "wav", "m4a", "aac", "flac", "wma", "ogg", "oga", "opus", "mka", "adts", "ac3", "amr", "aif", "aiff"];
enum Content {
    Gif(Vec<(Img, u32)>, usize),
    Image(Img),
    Pdf(Img, u32, u32),
    Doc(String, Vec<docs::Mark>, u8),
    Media(bool),
    Card(Option<Img>, String),
    /// Model, how much it is turned and how much it is tilted.
    Mesh(Mesh, f32, f32),
    /// Another program draws inside our window.
    Hosted(GUID),
}
struct Loaded {
    path: String,
    info: String,
    content: Content,
    sheets: Vec<String>,
    index: usize,
    hires: bool,
    /// Album art
    cover: Option<Img>,
}
struct Preview {
    h: HWND,
    video_wnd: HWND,
    ink: Ink,
    dpi: f32,
    owner: HWND,
    path: String,
    info: String,
    content: Content,
    layout: Option<(IDWriteTextLayout, f32)>,
    scroll: f32,
    w: f32,
    a: f32,
    x: i32,
    y: i32,
    req: mpsc::Sender<(String, u32)>,
    player: Option<IMFPMediaPlayer>,
    measured: bool,
    hover: u8,
    zoom: f32,
    ox: f32,
    oy: f32,
    grab: Option<(i32, i32)>,
    toolbar: bool,
    brushed: std::cell::Cell<usize>,
    sheets: Vec<String>,
    index: usize,
    tab_x: RefCell<Vec<f32>>,
    marked: Option<(u32, u32)>,
    notice: String,
    hires: bool,
    cover: Option<Img>,
    host: Option<IPreviewHandler>,
    button_w: [f32; 3],
}
thread_local! { static V: RefCell<Option<Preview>> = const { RefCell::new(None) }; }
fn with_state<T>(f: impl FnOnce(&mut Preview) -> T) -> Option<T> {
    V.with(|e| e.try_borrow_mut().ok().and_then(|mut e| e.as_mut().map(f)))
}
pub unsafe fn class_name(h: HWND) -> String {
    let mut b = [0u16; 80];
    let n = GetClassNameW(h, &mut b) as usize;
    String::from_utf16_lossy(&b[..n])
}
pub fn is_explorer(c: &str) -> bool {
    matches!(c, "CabinetWClass" | "Progman" | "WorkerW")
}

pub unsafe fn selected_path(v: HWND) -> Option<String> {
    let s: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
    let de = |d: IDispatch| -> Option<IShellBrowser> { d.cast::<IServiceProvider>().ok()?.QueryService(&SID_STopLevelBrowser).ok() };
    let b = if class_name(v) == "CabinetWClass" {
        let tab = FindWindowExW(Some(v), None, w!("ShellTabWindowClass"), None).unwrap_or_default();
        (0..s.Count().ok()?)
            .filter_map(|i| {
                let d = s.Item(&VARIANT::from(i)).ok()?;
                let w: IWebBrowserApp = d.cast().ok()?;
                if w.HWND().ok()?.0 != v.0 as isize {
                    return None;
                }
                de(d)
            })
            .find(|b| tab.is_invalid() || b.GetWindow().is_ok_and(|h| h == tab))?
    } else {
        let mut h = 0;
        de(s.FindWindowSW(&VARIANT::from(0i32), &VARIANT::default(), SWC_DESKTOP, &mut h, SWFO_NEEDDISPATCH).ok()?)?
    };
    let f: IFolderView = b.QueryActiveShellView().ok()?.cast().ok()?;
    if f.ItemCount(SVGIO_SELECTION).ok()? < 1 {
        return None;
    }
    let a: IShellItemArray = f.Items(SVGIO_SELECTION).ok()?;
    let p = a.GetItemAt(0).ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let t = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as _));
    t
}
pub fn human_size(n: u64) -> String {
    let mut x = n as f64;
    for u in ["bytes", "KB", "MB", "GB", "TB"] {
        if x < 1000. || u == "TB" {
            return if u == "bytes" { format!("{n} bytes") } else { format!("{x:.1} {u}").replace('.', &crate::i18n::separators().1.to_string()) };
        }
        x /= 1024.
    }
    String::new()
}
pub fn zip(d: &[u8]) -> Option<Vec<(String, u64)>> {
    let u16_ = |i: usize| Some(u16::from_le_bytes(d.get(i..i + 2)?.try_into().ok()?) as usize);
    let u32_ = |i: usize| Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?) as usize);
    let f = d.windows(4).rposition(|x| x == b"PK\x05\x06")?;
    let (n, mut i) = (u16_(f + 10)?, u32_(f + 16)?);
    let mut v = vec![];
    for _ in 0..n.min(5000) {
        if d.get(i..i + 4)? != b"PK\x01\x02" {
            break;
        }
        let l = u16_(i + 28)?;
        v.push((String::from_utf8_lossy(d.get(i + 46..i + 46 + l)?).into_owned(), u32_(i + 24)? as u64));
        i += 46 + l + u16_(i + 30)? + u16_(i + 32)?
    }
    Some(v)
}
pub fn decode_text(b: &[u8]) -> Option<String> {
    if let Some(x) = b.strip_prefix(&[0xFF, 0xFE]) {
        return Some(String::from_utf16_lossy(&x.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()));
    }
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
    if b.iter().take(8000).any(|c| *c == 0) {
        return None;
    }
    match std::str::from_utf8(b) {
        Ok(s) => Some(s.into()),
        Err(e) if e.error_len().is_none() => Some(String::from_utf8_lossy(&b[..e.valid_up_to()]).into_owned()),
        _ => {
            let weird = b.iter().filter(|c| **c < 32 && !matches!(**c, 9 | 10 | 13 | 27)).count();
            (weird * 50 < b.len()).then(|| b.iter().map(|c| *c as char).collect())
        }
    }
}
/// Sorts "page 2" before "page 10".
fn natural_key(s: &str) -> Vec<(u64, String)> {
    let mut v: Vec<(u64, String)> = vec![(0, String::new())];
    for c in s.to_lowercase().chars() {
        let last = v.last_mut().unwrap();
        match c.to_digit(10) {
            Some(d) if last.1.is_empty() => last.0 = last.0.saturating_mul(10).saturating_add(d as u64),
            Some(d) => v.push((d as u64, String::new())),
            None => last.1.push(c),
        }
    }
    v
}
fn gunzip(d: &[u8]) -> Option<Vec<u8>> {
    if !d.starts_with(&[0x1F, 0x8B, 8]) {
        return None;
    }
    let f = *d.get(3)?;
    let mut i = 10;
    if f & 4 != 0 {
        i += 2 + u16::from_le_bytes([*d.get(10)?, *d.get(11)?]) as usize
    }
    for k in [8, 16] {
        if f & k != 0 {
            i += d.get(i..)?.iter().position(|c| *c == 0)? + 1
        }
    }
    i += (f & 2) as usize;
    // On a very long file the first part is enough
    Some(miniz_oxide::inflate::decompress_to_vec_with_limit(d.get(i..)?, 20_000_000).unwrap_or_else(|e| e.output))
}
fn read_head(p: &Path, n: usize) -> Vec<u8> {
    use std::io::Read;
    let mut v = vec![];
    if let Ok(f) = std::fs::File::open(p) {
        let _ = f.take(n as u64).read_to_end(&mut v);
    }
    v
}

fn folder_list(p: &Path) -> String {
    let mut v: Vec<(bool, u64, u64, String)> = std::fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            use std::os::windows::fs::MetadataExt;
            let m = e.metadata().ok()?;
            if m.file_attributes() & 6 != 0 {
                return None;
            }
            Some((!m.is_dir(), u64::MAX - m.last_write_time(), m.len(), e.file_name().to_string_lossy().into_owned()))
        })
        .collect();
    v.sort();
    let total = v.len();
    let mut z = windows::Win32::System::Time::TIME_ZONE_INFORMATION::default();
    unsafe { windows::Win32::System::Time::GetTimeZoneInformation(&mut z) };
    let mut s: String = v
        .iter()
        .take(400)
        .map(|(ar, f, n, t)| {
            let days = ((u64::MAX - f) as i64 / 10_000_000 - z.Bias as i64 * 60).div_euclid(86400) - 134774;
            let (y, m, d) = docs::civil_date(days);
            let mut c: String = t.chars().take(58).collect();
            if t.chars().count() > 58 {
                c.pop();
                c.push('…')
            }
            format!("{} {c:<58}  {:>10}  {}\n", if *ar { "  " } else { "▸ " }, if *ar { human_size(*n) } else { String::new() }, date(y, m, d))
        })
        .collect();
    if total > 400 {
        s += &format!("\n… +{}", total - 400)
    }
    s
}

fn tar_list(path: &str) -> Option<Vec<String>> {
    use std::{io::Read, os::windows::process::CommandExt};
    let r = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into());
    let mut h = std::process::Command::new(format!("{r}\\System32\\tar.exe"))
        .args(["-tf", path])
        .creation_flags(0x0800_0000)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let out = h.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut v = vec![];
        let _ = out.take(MAX_TEXT as u64).read_to_end(&mut v);
        let _ = tx.send(v);
    });
    let v = rx.recv_timeout(std::time::Duration::from_secs(6));
    let _ = h.kill();
    let _ = h.wait();
    let t = decode_text(&v.ok()?)?;
    let l: Vec<String> = t.lines().filter(|x| !x.is_empty() && !x.ends_with('/')).map(String::from).collect();
    (!l.is_empty()).then_some(l)
}
fn folder_size(p: &Path) -> (u64, u64, bool) {
    let t = std::time::Instant::now();
    let (mut n, mut b, mut stack) = (0, 0, vec![p.to_path_buf()]);
    while let Some(d) = stack.pop() {
        if t.elapsed().as_millis() > 900 {
            return (n, b, true);
        }
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            if let Ok(m) = e.metadata() {
                if m.is_dir() {
                    stack.push(e.path())
                } else {
                    n += 1;
                    b += m.len()
                }
            }
        }
    }
    (n, b, false)
}
unsafe fn file_type(path: &str) -> String {
    let mut i = SHFILEINFOW::default();
    SHGetFileInfoW(&HSTRING::from(path), Default::default(), Some(&mut i), size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME);
    let t = String::from_utf16_lossy(&i.szTypeName);
    t.split('\0').next().unwrap_or("").into()
}
type Doc = Option<(String, PdfDocument)>;
unsafe fn pdf(doc: &mut Doc, path: &str, n: u32, mw: u32, mh: u32) -> Result<(Img, u32)> {
    if doc.as_ref().is_none_or(|d| d.0 != path) {
        let f = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
        *doc = Some((path.into(), PdfDocument::LoadFromFileAsync(&f)?.join()?))
    }
    let d = &doc.as_ref().unwrap().1;
    let total = d.PageCount()?;
    let p = d.GetPage(n.min(total.saturating_sub(1)))?;
    let t = p.Size()?;
    let z = (mw as f32 / t.Width).min(mh as f32 / t.Height);
    let o = windows::Data::Pdf::PdfPageRenderOptions::new()?;
    o.SetDestinationWidth((t.Width * z) as u32)?;
    o.SetDestinationHeight((t.Height * z) as u32)?;
    let s = InMemoryRandomAccessStream::new()?;
    p.RenderWithOptionsToStreamAsync(&s, &o)?.join()?;
    s.Seek(0)?;
    let c: IStream = CreateStreamOverRandomAccessStream(&s)?;
    let f = image::wic()?;
    let i = image::decode(&f, &f.CreateDecoderFromStream(&c, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?, mw, mh)?.0;
    Ok((i, total))
}
/// Reads a file for the viewer. A broken file must never close the window, so any failure ends in a card with the icon.
unsafe fn load(path: &str, page: u32, doc: &mut Doc, mw: u32, mh: u32) -> Loaded {
    let target = if path.to_lowercase().ends_with(".lnk") { shortcut(path) } else { None };
    let real = target.as_deref().unwrap_or(path);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(real, page, doc, mw, mh)));
    let mut l = r.unwrap_or_else(|_| Loaded {
        path: String::new(),
        info: String::new(),
        content: card(real, tr("doc_failed")),
        sheets: vec![],
        index: 0,
        hires: false,
        cover: None,
    });
    l.path = path.into();
    l
}
unsafe fn card(path: &str, text: &str) -> Content {
    Content::Card(image::shell_icon(path, 128).map(|v| Img { w: 128, h: 128, v }), text.into())
}
/// Where a shortcut points, when that still exists.
unsafe fn shortcut(path: &str) -> Option<String> {
    let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
    l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(path), STGM_READ).ok()?;
    let mut b = [0u16; 1024];
    l.GetPath(&mut b, std::ptr::null_mut(), 0).ok()?;
    let s = String::from_utf16_lossy(&b);
    let s = s.split('\0').next()?;
    std::fs::metadata(s).is_ok().then(|| s.to_string())
}
/// The preview program that Office, Acrobat and others install for File Explorer.
unsafe fn handler_for(ext: &str) -> Option<GUID> {
    let mut b = [0u16; 64];
    let mut n = b.len() as u32;
    AssocQueryStringW(
        ASSOCF_INIT_DEFAULTTOSTAR | ASSOCF_NOTRUNCATE,
        ASSOCSTR_SHELLEXTENSION,
        &HSTRING::from(format!(".{ext}")),
        w!("{8895b1c6-b41f-4c1c-a562-0d564250836f}"),
        Some(PWSTR(b.as_mut_ptr())),
        &mut n,
    )
    .ok()
    .ok()?;
    CLSIDFromString(PCWSTR(b.as_ptr())).ok()
}
fn is_picture(n: &str) -> bool {
    n.rsplit('.').next().is_some_and(|e| matches!(e.to_lowercase().as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "avif" | "jxl"))
}
/// One file inside an archive, through the `tar` program that comes with Windows.
fn tar_file(path: &str, name: &str) -> Option<Vec<u8>> {
    use std::os::windows::process::CommandExt;
    let r = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into());
    let o = std::process::Command::new(format!("{r}\\System32\\tar.exe"))
        .args(["-xOf", path, "--", name])
        .creation_flags(0x0800_0000)
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    (!o.stdout.is_empty()).then_some(o.stdout)
}
unsafe fn read(path: &str, page: u32, doc: &mut Doc, mw: u32, mh: u32) -> Loaded {
    let hires = page & HIRES != 0;
    let page = page & !HIRES;
    let (mw, mh) = if hires { (mw * 3, mh * 3) } else { (mw, mh) };
    let (mut sheets, mut cover) = (vec![], None);
    let p = Path::new(path);
    let m = std::fs::metadata(p);
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut e = ext.as_str();
    let size = m.as_ref().map(|m| m.len()).unwrap_or(0);
    let mut info = human_size(size);
    let is_dir = m.as_ref().is_ok_and(|m| m.is_dir());
    let head = if is_dir { vec![] } else { read_head(p, 1024) };
    // The same extension can mean two things
    match e {
        "ts" | "mts" if head.first() == Some(&0x47) && head.get(188) == Some(&0x47) => e = "m2ts",
        "ts" | "mts" => e = "typescript",
        "ai" if head.starts_with(b"%PDF") => e = "pdf",
        "pages" | "numbers" | "key" if is_dir => {}
        "doc" | "xls" | "ppt" if head.starts_with(b"PK") => {
            e = match e {
                "doc" => "docx",
                "xls" => "xlsx",
                _ => "pptx",
            }
        }
        "doc" if head.starts_with(b"{\\rtf") => e = "rtf",
        _ => {}
    }
    let all = |max: u64| if size <= max { std::fs::read(p).unwrap_or_default() } else { vec![] };
    let picture = |b: &[u8]| image::from_bytes(b, mw * 2, mh * 2).ok();
    let mut pages = |files: Vec<String>, get: &dyn Fn(&str) -> Option<Vec<u8>>| -> Option<Content> {
        let mut v: Vec<String> = files.into_iter().filter(|n| is_picture(n) && !n.starts_with("__MACOSX")).collect();
        v.sort_by_key(|n| natural_key(n));
        let k = (page as usize).min(v.len().checked_sub(1)?);
        let (mut i, ..) = image::from_bytes(&get(&v[k])?, mw, mh).ok()?;
        image::paper(&mut i);
        info = format!("{} / {} · {info}", k + 1, v.len());
        Some(Content::Pdf(i, k as u32, v.len() as u32))
    };
    let first: Option<Content> = if m.is_err() || is_dir {
        None
    } else {
        let sheet = |r: Option<(Vec<Vec<String>>, Vec<String>)>, sheets: &mut Vec<String>, info: &mut String| {
            let (f, h) = r?;
            *info = format!("{} · {info}", tf("rows", number(f.len() as f64)));
            *sheets = h;
            let t = docs::table(&f);
            Some(Content::Doc(if t.trim().is_empty() { tr("empty_sheet").into() } else { t }, vec![], 2))
        };
        let text = |t: Option<String>| t.filter(|t| !t.trim().is_empty()).map(|t| Content::Doc(t, vec![], 1));
        let rich = |t: Option<(String, Vec<docs::Mark>)>| t.filter(|t| !t.0.trim().is_empty()).map(|t| Content::Doc(t.0, t.1, 1));
        match e {
            "tga" | "icb" | "vda" | "vst" | "ppm" | "pgm" | "pbm" | "pnm" | "qoi" | "pcx" | "hdr" | "rgbe" | "psd" | "psb" | "ff" => {
                raster::decode(e, &all(800_000_000)).map(|i| {
                    info = format!("{} × {} · {info}", i.w, i.h);
                    let mut i = image::shrink(i, mw * 2, mh * 2);
                    image::paper(&mut i);
                    Content::Image(i)
                })
            }
            "emf" | "wmf" => image::metafile(&all(80_000_000), mw, mh).map(Content::Image),
            "icns" => raster::icns(&all(80_000_000)).and_then(picture).map(|r| Content::Image(r.0)),
            "svgz" => gunzip(&all(20_000_000)).and_then(|b| image::svg(&b, mw, mh)).map(|r| {
                let mut i = r.0;
                image::paper(&mut i);
                Content::Image(i)
            }),
            _ if RAW.contains(&e) => {
                let r = image::open_file(path, mw * 2, mh * 2).ok().filter(|r| r.1 > 1000).or_else(|| {
                    let d = all(400_000_000);
                    raster::largest_jpeg(&d).and_then(picture)
                });
                r.map(|(i, w, h)| {
                    info = format!("{w} × {h} · {info}");
                    Content::Image(i)
                })
            }
            "stl" | "obj" | "off" | "ply" | "3mf" | "glb" => mesh::load(e, &all(400_000_000)).map(|m| {
                info = format!("{} · {info}", tf("triangles", number(m.faces.len() as f64)));
                Content::Mesh(m, 0.6, 0.45)
            }),
            "ttf" | "otf" | "ttc" | "otc" | "woff" => font::sheet(&all(80_000_000)).map(|(i, n)| {
                info = format!("{n} · {info}");
                Content::Image(image::shrink(i, mw, mh))
            }),
            "cbz" => {
                let d = all(1_500_000_000);
                zip(&d).and_then(|v| pages(v.into_iter().map(|x| x.0).collect(), &|n| docs::entry_bytes(&d, n)))
            }
            "cbr" | "cb7" | "cbt" => tar_list(path).and_then(|v| pages(v, &|n| tar_file(path, n))),
            "sketch" | "kra" | "ora" | "procreate" | "xmind" | "fig" | "pages" | "numbers" | "key" | "odg" => {
                let d = all(1_500_000_000);
                [
                    "mergedimage.png",
                    "previews/preview.png",
                    "preview.jpg",
                    "QuickLook/Preview.pdf",
                    "QuickLook/Thumbnail.png",
                    "QuickLook/Thumbnail.jpg",
                    "Thumbnails/thumbnail.png",
                    "thumbnail.png",
                    "preview-web.jpg",
                ]
                .iter()
                .find_map(|n| docs::entry_bytes(&d, n).and_then(|b| picture(&b)))
                .map(|r| Content::Image(r.0))
            }
            "doc" | "dot" => text(office::doc(&all(200_000_000))),
            "ppt" | "pps" | "pot" => text(office::ppt(&all(400_000_000))),
            "xls" | "xlt" => sheet(office::xls(&all(100_000_000), page as usize), &mut sheets, &mut info),
            "msg" => rich(office::msg(&all(100_000_000))),
            "eml" | "emlx" | "mht" | "mhtml" => rich(office::eml(&all(60_000_000))),
            "rtf" => text(office::rtf(&all(60_000_000))),
            "odt" | "ott" | "odp" | "otp" => text(office::open_document(&all(200_000_000))),
            "ods" | "ots" => sheet(office::ods(&all(100_000_000), page as usize), &mut sheets, &mut info),
            "epub" => rich(office::epub(&all(300_000_000), MAX_TEXT)),
            "fb2" => rich(decode_text(&all(100_000_000)).map(|t| office::html(&t))),
            "ipynb" => decode_text(&all(60_000_000)).and_then(|t| data::notebook(&t)).map(|(t, m)| Content::Doc(t, m, 1)),
            "torrent" => data::torrent(&all(20_000_000)).map(|t| Content::Doc(t, vec![], 0)),
            "exe" | "dll" | "sys" | "scr" | "ocx" | "cpl" => Some(card(path, &data::program(path, &read_head(p, 8192)))),
            "bin" | "dat" | "rom" | "img" if decode_text(&head).is_none() => Some(Content::Doc(data::hex(&read_head(p, 16384)), vec![], 0)),
            _ if head.starts_with(b"SQLite format 3") => data::sqlite(&all(500_000_000), page as usize).map(|(h, t, n)| {
                info = format!("{} · {info}", tf("rows", number(n as f64)));
                sheets = h;
                Content::Doc(t, vec![], 2)
            }),
            "gz" if !path.to_lowercase().ends_with(".tar.gz") => {
                gunzip(&all(100_000_000)).and_then(|b| decode_text(&b[..b.len().min(MAX_TEXT)])).map(|t| Content::Doc(t.replace('\t', "    "), vec![], 0))
            }
            _ => None,
        }
    };
    let card = |t: String| card(path, &t);
    let content = if let Some(c) = first {
        c
    } else if m.is_err() {
        info.clear();
        card(tr("open_failed").into())
    } else if is_dir {
        let (n, b, extra_w) = folder_size(p);
        info = format!("{}{} · {}", if extra_w { "+" } else { "" }, tf("files", number(n as f64)), human_size(b));
        let t = folder_list(p);
        if t.is_empty() {
            card(tr("empty_folder").into())
        } else {
            Content::Doc(t, vec![], 0)
        }
    } else if let Some(v) = (e == "gif").then(|| image::gif(path).ok()).flatten() {
        info = format!("{} × {} · {info}", v[0].0.w, v[0].0.h);
        Content::Gif(v, 0)
    } else if IMAGES.contains(&e) {
        match image::open_file(path, mw * 2, mh * 2) {
            Ok((mut i, w, h)) => {
                info = format!("{w} × {h} · {info}");
                image::paper(&mut i);
                Content::Image(i)
            }
            Err(_) => match raster::decode(e, &std::fs::read(p).unwrap_or_default()).or_else(|| image::thumbnail(path)) {
                Some(i) => Content::Image(image::shrink(i, mw * 2, mh * 2)),
                None => card(tr("image_failed").into()),
            },
        }
    } else if e == "pdf" {
        match pdf(doc, path, page, mw, mh) {
            Ok((i, n)) => {
                info = format!("{} / {n} · {info}", page.min(n - 1) + 1);
                Content::Pdf(i, page.min(n - 1), n)
            }
            Err(_) => card(tr("pdf_failed").into()),
        }
    } else if VIDEO.contains(&e) {
        Content::Media(true)
    } else if AUDIO.contains(&e) {
        cover = image::thumbnail(path);
        Content::Media(false)
    } else if let Some((mut i, w, h)) = (e == "svg" && size < 5_000_000).then(|| std::fs::read(p).ok().and_then(|b| image::svg(&b, mw, mh))).flatten() {
        info = format!("{w} × {h} · {info}");
        image::paper(&mut i);
        Content::Image(i)
    } else if ARCHIVES.contains(&e) {
        match tar_list(path) {
            Some(v) => {
                info = format!("{} · {info}", tf("files", number(v.len() as f64)));
                Content::Doc(v.join("\n"), vec![], 0)
            }
            None => card(tr("list_failed").into()),
        }
    } else if ZIPS.contains(&e) && size < 400_000_000 {
        match std::fs::read(p).ok().and_then(|d| zip(&d)) {
            Some(v) => {
                info = format!("{} · {info}", tf("files", number(v.iter().filter(|x| !x.0.ends_with('/')).count() as f64)));
                Content::Doc(v.iter().filter(|x| !x.0.ends_with('/')).map(|x| format!("{}   {}\n", x.0, human_size(x.1))).collect(), vec![], 0)
            }
            None => card(tr("archive_failed").into()),
        }
    } else if matches!(e, "docx" | "docm" | "dotx" | "dotm" | "xlsx" | "xlsm" | "xltx" | "xltm" | "pptx" | "pptm" | "ppsx" | "ppsm" | "potx")
        && size < 80_000_000
    {
        let d = std::fs::read(p).unwrap_or_default();
        let t = match e {
            "docx" | "docm" | "dotx" | "dotm" => docs::word(&d).map(|t| (t, 1)),
            "pptx" | "pptm" | "ppsx" | "ppsm" | "potx" => docs::slides(&d).map(|t| (t, 1)),
            _ => docs::excel(&d, page as usize).map(|(f, h)| {
                info = format!("{} · {info}", tf("rows", number(f.len() as f64)));
                sheets = h;
                let t = docs::table(&f);
                (if t.trim().is_empty() && sheets.len() > 1 { tr("empty_sheet").into() } else { t }, 2)
            }),
        };
        match t {
            Some((t, k)) if !t.trim().is_empty() => Content::Doc(t, vec![], k),
            Some(_) => card(tr("no_text").into()),
            None => card(tr("doc_failed").into()),
        }
    } else {
        let b = read_head(p, MAX_TEXT);
        match decode_text(&b).filter(|_| !b.is_empty() && !matches!(e, "exe" | "dll" | "msi")) {
            Some(mut t) => {
                if size as usize > MAX_TEXT {
                    t += &format!("\n\n… {}", tr("more"))
                }
                if matches!(e, "md" | "markdown") {
                    let (s, m) = docs::markdown(&t);
                    Content::Doc(s, m, 1)
                } else if matches!(e, "csv" | "tsv") {
                    let f = docs::csv(&t);
                    info = format!("{} · {info}", tf("rows", number(f.len() as f64)));
                    Content::Doc(docs::table(&f), vec![], 2)
                } else {
                    let mut t = t.replace('\t', "    ");
                    if matches!(e, "json" | "geojson" | "webmanifest" | "map") && size as usize <= MAX_TEXT && t.len() > 300 * t.lines().count().max(1) {
                        t = data::indent(&t)
                    }
                    let m = docs::highlight(&t, if e == "typescript" { "ts" } else { e });
                    Content::Doc(t, m, 0)
                }
            }
            None if size > 0 && !matches!(e, "msi" | "lnk") => match handler_for(e).map(Content::Hosted).or_else(|| image::thumbnail(path).map(Content::Image))
            {
                Some(c) => {
                    if matches!(c, Content::Image(_)) {
                        info = format!("{} · {info}", tr("thumbnail"))
                    }
                    c
                }
                None => card(file_type(path)),
            },
            None => card(if size == 0 { tr("empty_file").into() } else { file_type(path) }),
        }
    };
    Loaded { path: path.into(), info, content, sheets, index: page as usize, hires, cover }
}
impl Preview {
    unsafe fn show_loaded(&mut self, c: Loaded) {
        if c.hires {
            if let (true, Content::Pdf(_, a, _), Content::Pdf(_, b, _)) = (c.path == self.path, &c.content, &self.content) {
                if a == b {
                    self.content = c.content;
                    self.hires = true;
                    self.paint()
                }
            }
            return;
        }
        self.hires = false;
        self.marked = None;
        self.notice.clear();
        self.sheets = if c.sheets.len() > 1 { c.sheets } else { vec![] };
        self.index = c.index;
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN) as f32 / self.dpi, GetSystemMetrics(SM_CYSCREEN) as f32 / self.dpi);
        let changed = c.path != self.path;
        self.stop();
        self.path = c.path;
        self.info = c.info;
        self.content = c.content;
        self.cover = c.cover;
        self.scroll = 0.;
        self.layout = None;
        self.measured = false;
        self.zoom = 1.;
        self.ox = 0.;
        self.oy = 0.;
        self.brushed.set(0);
        self.toolbar = matches!(self.content, Content::Media(_));
        let (w, a) = match &self.content {
            Content::Image(i) => {
                let z = (sw * 0.8 / i.w as f32).min(sh * 0.84 / i.h as f32).min(1. / self.dpi);
                (i.w as f32 * z, i.h as f32 * z)
            }
            Content::Gif(v, _) => {
                let i = &v[0].0;
                let z = (sw * 0.7 / i.w as f32).min(sh * 0.7 / i.h as f32).min(1.4);
                (i.w as f32 * z + 12., i.h as f32 * z + 8.)
            }
            Content::Pdf(i, ..) => (i.w as f32 / self.dpi, i.h as f32 / self.dpi),
            Content::Doc(t, marks, file_type) => {
                let mut natural_w = 0f32;
                let w = match *file_type {
                    2 => sw * 0.8,
                    _ => (sw * 0.56).min(900.),
                };
                let pixels = DWRITE_TEXT_RANGE { startPosition: 0, length: u32::MAX };
                if let Ok(l) = self.ink.layout(t, if *file_type == 1 { 14.5 } else { 13. }, 400, w - 48., 1e7, *file_type != 2) {
                    if *file_type != 1 {
                        let _ = l.SetFontFamilyName(w!("Cascadia Mono"), pixels);
                    } else {
                        for k in marks {
                            let r = DWRITE_TEXT_RANGE { startPosition: k.0, length: k.1 };
                            let _ = if k.2 == 1 { l.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, r) } else { l.SetFontFamilyName(w!("Cascadia Mono"), r) };
                        }
                    }
                    self.layout = Some((l, 0.))
                }
                if let Some((l, h)) = &mut self.layout {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    let _ = l.GetMetrics(&mut m);
                    *h = m.height + 32.;
                    if *file_type == 2 {
                        natural_w = m.width + 56.
                    }
                }
                (if *file_type == 2 { w.min(natural_w) } else { w }, self.layout.as_ref().map_or(200., |c| c.1).clamp(120., sh * 0.74) + self.footer())
            }
            Content::Media(true) => (sw * 0.55, sw * 0.55 * 9. / 16.),
            Content::Media(false) => (640., if self.cover.is_some() { 380. } else { 170. }),
            Content::Mesh(..) => (sw * 0.55, sh * 0.7),
            Content::Hosted(_) => (sw * 0.6, sh * 0.8),
            Content::Card(..) => (640., 220.),
        };
        let paging = !changed && matches!(self.content, Content::Pdf(..));
        self.w = w.max(640.);
        self.a = a.max(100.) + HEADER;
        if !paging {
            self.center(sw, sh)
        }
        self.paint();
        let _ = SetWindowPos(self.h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        if let Content::Gif(v, _) = &self.content {
            SetTimer(Some(self.h), 3, v[0].1, None);
        } else {
            let _ = KillTimer(Some(self.h), 3);
        }
        if let Content::Hosted(id) = self.content {
            // Office can take a few seconds to start
            self.notice = tr("reading").into();
            self.paint();
            self.place_video();
            self.host = self.start_host(&id).ok();
            self.notice.clear();
            self.paint();
            if self.host.is_none() {
                let _ = ShowWindow(self.video_wnd, SW_HIDE);
                self.content = match image::thumbnail(&self.path) {
                    Some(i) => Content::Image(i),
                    None => card(&self.path, &file_type(&self.path)),
                };
                self.paint()
            }
        }
        if let Content::Media(v) = self.content {
            if v {
                self.place_video()
            }
            let mut r = None;
            let _ = MFPCreateMediaPlayer(
                &HSTRING::from(self.path.as_str()),
                true,
                MFP_OPTION_NONE,
                None::<&IMFPMediaPlayerCallback>,
                v.then_some(self.video_wnd),
                Some(&mut r),
            );
            self.player = r;
            if self.player.is_none() {
                self.info = tr("play_failed").into();
                self.paint()
            }
        }
    }
    unsafe fn center(&mut self, sw: f32, sh: f32) {
        self.x = ((sw - self.w) / 2. * self.dpi) as i32;
        self.y = (((sh - self.a) / 2. - 10.).max(8.) * self.dpi) as i32
    }
    /// Asks another program, which Windows runs in its own process, to draw the file inside our window.
    unsafe fn start_host(&self, id: &GUID) -> Result<IPreviewHandler> {
        let h: IPreviewHandler = CoCreateInstance(id, None, CLSCTX_LOCAL_SERVER)?;
        let p = HSTRING::from(self.path.as_str());
        if let Ok(f) = h.cast::<IInitializeWithFile>() {
            f.Initialize(&p, STGM_READ.0)?
        } else if let Ok(f) = h.cast::<IInitializeWithItem>() {
            f.Initialize(&SHCreateItemFromParsingName::<_, _, IShellItem>(&p, None)?, STGM_READ.0)?
        } else {
            h.cast::<IInitializeWithStream>()?.Initialize(&SHCreateStreamOnFileEx(&p, STGM_READ.0, 0, false, None)?, STGM_READ.0)?
        }
        let mut r = RECT::default();
        GetClientRect(self.video_wnd, &mut r)?;
        h.SetWindow(self.video_wnd, &r)?;
        h.DoPreview()?;
        Ok(h)
    }
    unsafe fn stop(&mut self) {
        if let Some(h) = self.host.take() {
            let _ = h.Unload();
        }
        if let Some(r) = self.player.take() {
            let _ = r.Shutdown();
        }
        let _ = ShowWindow(self.video_wnd, SW_HIDE);
    }
    unsafe fn place_video(&self) {
        let e = self.dpi;
        let _ = SetWindowPos(
            self.video_wnd,
            Some(HWND_TOPMOST),
            self.x + (6. * e) as i32,
            self.y + (HEADER * e) as i32,
            ((self.w - 12.) * e) as i32,
            ((self.a - HEADER - if self.toolbar { FOOTER } else { 8. }) * e) as i32,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
    fn max_scroll(&self) -> f32 {
        self.layout.as_ref().map_or(0., |c| (c.1 - (self.a - HEADER - self.footer())).max(0.))
    }
    fn footer(&self) -> f32 {
        if self.sheets.is_empty() {
            0.
        } else {
            FOOTER + 4.
        }
    }
    fn has_image(&self) -> bool {
        matches!(self.content, Content::Image(_) | Content::Pdf(..))
    }
    unsafe fn flash(&mut self, s: &str) {
        self.notice = s.into();
        self.paint();
        SetTimer(Some(self.h), 4, 1600, None);
    }
    unsafe fn copy(&mut self) {
        let t = match &self.content {
            Content::Doc(t, ..) => match self.marked {
                Some((a, b)) if a != b => {
                    let v: Vec<u16> = t.encode_utf16().collect();
                    String::from_utf16_lossy(&v[(a.min(b) as usize).min(v.len())..(a.max(b) as usize).min(v.len())]).replace('\n', "\r\n")
                }
                _ => t.replace('\n', "\r\n"),
            },
            Content::Image(i) | Content::Pdf(i, ..) => {
                let mut c = i.clone();
                c.v.chunks_exact_mut(4).for_each(|c| {
                    let q = 255 - c[3] as u32;
                    for k in &mut c[..3] {
                        *k = (*k as u32 + q).min(255) as u8
                    }
                    c[3] = 255
                });
                let ok = crate::snip::image_to_clipboard(self.h, &c);
                self.flash(if ok { tr("image_copied") } else { tr("copy_failed") });
                return;
            }
            _ => self.path.clone(),
        };
        copy_text(&t);
        self.flash(match self.content {
            Content::Doc(..) if self.marked.is_some_and(|m| m.0 != m.1) => tr("selection_copied"),
            Content::Doc(..) => tr("text_copied"),
            _ => tr("path_copied"),
        })
    }
    unsafe fn copy_ocr(&mut self) {
        let i = match &self.content {
            Content::Image(i) | Content::Pdf(i, ..) => i.clone(),
            _ => return,
        };
        self.notice = tr("reading").into();
        self.paint();
        let h = self.h.0 as isize;
        std::thread::spawn(move || {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let t = image::text(&i).unwrap_or_default();
            let _ = PostMessageW(Some(HWND(h as _)), M_OCR, WPARAM(0), LPARAM(Box::into_raw(Box::new(t)) as _));
        });
    }
    unsafe fn char_at(&self, l: LPARAM) -> Option<u32> {
        let (c, _) = self.layout.as_ref()?;
        let (x, y) = ((l.0 & 0xffff) as i16 as f32 / self.dpi, (l.0 >> 16) as i16 as f32 / self.dpi);
        let (mut end, mut den, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
        c.HitTestPoint(x - 22., y - (HEADER + 8. - self.scroll), &mut end, &mut den, &mut m).ok()?;
        Some(m.textPosition + if end.as_bool() { m.length } else { 0 })
    }
    unsafe fn paint(&self) {
        let (w, a) = (self.w, self.a);
        let _ = self.ink.paint(self.h, self.x, self.y, w, a, self.dpi, |g| {
            let b = g.CreateSolidColorBrush(&color(0xFF15161D), None)?;
            let r = D2D1_ROUNDED_RECT { rect: rect_f(0.6, 0.6, w - 1.2, a - 1.2), radiusX: 14., radiusY: 14. };
            g.FillRoundedRectangle(&r, &b);
            let buttons = self.buttons();
            let left = buttons.last().map_or(w, |b| b.2) - 12.;
            let l = self.ink.layout(
                if self.notice.is_empty() { &self.info } else { &self.notice },
                12.,
                if self.notice.is_empty() { 400 } else { 600 },
                230.,
                20.,
                false,
            )?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            let info = m.width.min(230.);
            b.SetColor(&color(if self.notice.is_empty() { 0xFF8D91A3 } else { 0xFF5FD18B }));
            g.DrawTextLayout(Vector2 { X: left - info, Y: 15. }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            let name = Path::new(&self.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(self.path.clone());
            let l = self.ink.layout(&name, 13.5, 600, (left - info - 34.).max(60.), 22., false)?;
            b.SetColor(&color(0xFFF4F5FA));
            g.DrawTextLayout(Vector2 { X: 18., Y: 14. }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            for (k, name, x, an) in buttons {
                let c = match (k, self.hover == k) {
                    (_, true) => 0xFF3D4153,
                    (1, _) => 0xFF2C2F3C,
                    _ => 0xFF22242F,
                };
                b.SetColor(&color(c));
                g.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect_f(x, 9., an, 28.), radiusX: 14., radiusY: 14. }, &b);
                let l = self.ink.layout(tr(name), 13., 600, an, 20., false)?;
                l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                b.SetColor(&color(if k == 1 { 0xFFFFFFFF } else { 0xFFE4E6EE }));
                g.DrawTextLayout(Vector2 { X: x, Y: 14. }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_NONE)
            }
            if self.hover == 2 {
                b.SetColor(&color(0x30FFFFFF));
                g.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect_f(w - 42., 9., 30., 28.), radiusX: 14., radiusY: 14. }, &b)
            }
            let x = self.ink.layout("×", 18., 600, 30., 26., false)?;
            x.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            b.SetColor(&color(0xFFC8CAD6));
            g.DrawTextLayout(Vector2 { X: w - 42., Y: 9. }, &x, &b, D2D1_DRAW_TEXT_OPTIONS_NONE);
            let to_bitmap = |i: &Img| {
                g.CreateBitmap(
                    D2D_SIZE_U { width: i.w, height: i.h },
                    Some(i.v.as_ptr() as _),
                    i.w * 4,
                    &D2D1_BITMAP_PROPERTIES {
                        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                        dpiX: 96.,
                        dpiY: 96.,
                    },
                )
            };
            match &self.content {
                Content::Image(i) | Content::Pdf(i, ..) if self.zoom > 1. => {
                    let (x, y, iw, ih) = self.image_rect(i);
                    g.PushAxisAlignedClip(&rect_f(6., HEADER, w - 12., a - HEADER - 8.), D2D1_ANTIALIAS_MODE_ALIASED);
                    let r = to_bitmap(i).map(|m| g.DrawBitmap(&m, Some(&rect_f(x, y, iw, ih)), 1., D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None));
                    g.PopAxisAlignedClip();
                    r?
                }
                Content::Gif(v, k) => {
                    let i = &v[*k].0;
                    let z = ((w - 12.) / i.w as f32).min((a - HEADER - 8.) / i.h as f32);
                    let (iw, ih) = (i.w as f32 * z, i.h as f32 * z);
                    g.DrawBitmap(&to_bitmap(i)?, Some(&rect_f((w - iw) / 2., HEADER, iw, ih)), 1., D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None)
                }
                Content::Image(i) | Content::Pdf(i, ..) => {
                    let (iw, ih) = (i.w as f32 / self.dpi, i.h as f32 / self.dpi);
                    let z = ((w - 12.) / iw).min((a - HEADER - 8.) / ih).min(1.);
                    let (iw, ih) = (iw * z, ih * z);
                    g.DrawBitmap(
                        &to_bitmap(i)?,
                        Some(&rect_f((w - iw) / 2., HEADER + (a - HEADER - 8. - ih) / 2., iw, ih)),
                        1.,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    )
                }
                Content::Doc(_, marks, file_type) => {
                    if let Some((l, h)) = &self.layout {
                        let yo = windows::core::Interface::as_raw(g) as usize;
                        if self.brushed.get() != yo {
                            let p = [0xFFFFB39A, 0xFF7E8296, 0xFF8FD6A0, 0xFFC49BFF, 0xFFFFC47A].map(|c| g.CreateSolidColorBrush(&color(c), None));
                            for k in marks {
                                if let (2..=6, false) = (k.2, *file_type == 1 && k.2 != 2) {
                                    if let Ok(b) = &p[k.2 as usize - 2] {
                                        let _ = l.SetDrawingEffect(b, DWRITE_TEXT_RANGE { startPosition: k.0, length: k.1 });
                                    }
                                }
                            }
                            self.brushed.set(yo)
                        }
                        let v = a - HEADER - 6. - self.footer();
                        g.PushAxisAlignedClip(&rect_f(0., HEADER, w, v), D2D1_ANTIALIAS_MODE_ALIASED);
                        if let Some((p, q)) = self.marked {
                            let (p, n) = (p.min(q), p.max(q) - p.min(q));
                            if n > 0 {
                                let mut c = 0;
                                let _ = l.HitTestTextRange(p, n, 22., HEADER + 8. - self.scroll, None, &mut c);
                                let mut z = vec![DWRITE_HIT_TEST_METRICS::default(); c as usize];
                                if l.HitTestTextRange(p, n, 22., HEADER + 8. - self.scroll, Some(&mut z), &mut c).is_ok() {
                                    b.SetColor(&color(0x664C7DFF));
                                    for m in z.iter().filter(|m| m.top + m.height > HEADER && m.top < a) {
                                        g.FillRectangle(&rect_f(m.left, m.top, m.width.max(4.), m.height), &b)
                                    }
                                }
                            }
                        }
                        b.SetColor(&color(0xFFDFE1EA));
                        g.DrawTextLayout(Vector2 { X: 22., Y: HEADER + 8. - self.scroll }, l, &b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                        g.PopAxisAlignedClip();
                        let t = self.max_scroll();
                        if t > 0. {
                            let k = (v * v / h).max(26.);
                            b.SetColor(&color(0x50FFFFFF));
                            g.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT { rect: rect_f(w - 9., HEADER + (v - k) * self.scroll / t, 4., k), radiusX: 2., radiusY: 2. },
                                &b,
                            )
                        }
                    }
                }
                Content::Mesh(m, yaw, tilt) => {
                    let (pw, ph) = (w - 12., a - HEADER - 8.);
                    let i = m.draw((pw * self.dpi) as u32, (ph * self.dpi) as u32, *yaw, *tilt, self.zoom);
                    g.DrawBitmap(&to_bitmap(&i)?, Some(&rect_f(6., HEADER, pw, ph)), 1., D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None)
                }
                Content::Hosted(_) => {}
                Content::Media(true) => self.timeline(g)?,
                Content::Media(false) => {
                    self.timeline(g)?;
                    if let Some(i) = &self.cover {
                        let h = a - HEADER - FOOTER - 16.;
                        let z = (h / i.h as f32).min((w - 40.) / i.w as f32);
                        let (iw, ih) = (i.w as f32 * z, i.h as f32 * z);
                        g.DrawBitmap(
                            &to_bitmap(i)?,
                            Some(&rect_f((w - iw) / 2., HEADER + 4. + (h - ih) / 2., iw, ih)),
                            1.,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        )
                    } else {
                        self.ink.draw_label(g, "\u{E8D6}", &self.ink.icon, rect_f(0., HEADER, w, a - HEADER - 40.), 0xFFB06CFF)?
                    }
                }
                Content::Card(i, s) => {
                    if let Some(i) = i {
                        g.DrawBitmap(&to_bitmap(i)?, Some(&rect_f(26., HEADER + 28., 96., 96.)), 1., D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None)
                    }
                    let l = self.ink.layout(s, 15., 400, w - 170., 90., true)?;
                    b.SetColor(&color(0xFFDFE1EA));
                    g.DrawTextLayout(Vector2 { X: 146., Y: HEADER + 62. }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP)
                }
            }
            if !self.sheets.is_empty() {
                let y = a - FOOTER;
                let mut x = 14.;
                let mut z = vec![x];
                for (k, n) in self.sheets.iter().enumerate() {
                    let l = self.ink.layout(n, 12., if k == self.index { 600 } else { 400 }, 150., 18., false)?;
                    let mut m = DWRITE_TEXT_METRICS::default();
                    l.GetMetrics(&mut m)?;
                    let an = m.width + 24.;
                    if x + an > w - 14. {
                        break;
                    }
                    b.SetColor(&color(if k == self.index { 0xFFB8443C } else { 0xFF2C2F3C }));
                    g.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect_f(x, y, an, 25.), radiusX: 12.5, radiusY: 12.5 }, &b);
                    b.SetColor(&color(0xFFF4F5FA));
                    g.DrawTextLayout(Vector2 { X: x + 12., Y: y + 4. }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                    x += an + 6.;
                    z.push(x)
                }
                *self.tab_x.borrow_mut() = z
            }
            b.SetColor(&color(0xFF34374A));
            g.DrawRoundedRectangle(&r, &b, 1.2, None);
            Ok(())
        });
    }
    /// Buttons at the top, from right to left: id, text, position and width.
    fn buttons(&self) -> Vec<(u8, &'static str, f32, f32)> {
        let mut x = self.w - 44.;
        let shown = [(1, "open"), (6, "copy"), (7, "text")].into_iter().zip(self.button_w);
        let v = shown.filter(|b| b.0 .0 != 7 || self.has_image());
        v.map(|((k, n), w)| {
            x -= w + 6.;
            (k, n, x, w)
        })
        .collect()
    }
    fn image_rect(&self, i: &Img) -> (f32, f32, f32, f32) {
        let (cw, ch) = (self.w - 12., self.a - HEADER - 8.);
        let z = (cw / i.w as f32).min(ch / i.h as f32) * self.zoom;
        let (w, h) = (i.w as f32 * z, i.h as f32 * z);
        (6. + (cw - w) / 2. + self.ox, HEADER + (ch - h) / 2. + self.oy, w, h)
    }
    unsafe fn zoom_at(&mut self, d: f32, px: f32, py: f32) {
        let n = (self.zoom * d).clamp(1., 8.);
        let k = n / self.zoom;
        let (cx, cy) = (px - self.w / 2., py - (HEADER + (self.a - HEADER - 8.) / 2.));
        self.ox = cx - (cx - self.ox) * k;
        self.oy = cy - (cy - self.oy) * k;
        self.zoom = n;
        self.clamp_pan();
        self.paint();
        if let (true, false, Content::Pdf(_, p, _)) = (n > 1., self.hires, &self.content) {
            self.hires = true;
            let _ = self.req.send((self.path.clone(), p | HIRES));
        }
    }
    fn clamp_pan(&mut self) {
        if let Content::Image(i) | Content::Pdf(i, ..) = &self.content {
            let (_, _, w, h) = self.image_rect(i);
            let (mx, my) = (((w - self.w + 12.) / 2.).max(0.), ((h - self.a + HEADER + 8.) / 2.).max(0.));
            self.ox = self.ox.clamp(-mx, mx);
            self.oy = self.oy.clamp(-my, my)
        }
    }
    unsafe fn playback(&self) -> Option<(f64, f64)> {
        let r = self.player.as_ref()?;
        let s = |p: PROPVARIANT| i64::try_from(&p).ok().or_else(|| u64::try_from(&p).ok().map(|x| x as i64)).map(|x| x as f64 / 1e7);
        Some((s(r.GetPosition(&GUID::zeroed()).ok()?)?, s(r.GetDuration(&GUID::zeroed()).ok()?)?))
    }
    unsafe fn skip(&self, s: f64) {
        if let (Some(r), Some((_, d))) = (&self.player, self.playback()) {
            let _ = r.SetPosition(&GUID::zeroed(), &PROPVARIANT::from((s.clamp(0., (d - 0.1).max(0.)) * 1e7) as i64));
        }
    }
    unsafe fn timeline(&self, g: &ID2D1DCRenderTarget) -> Result<()> {
        let (v, d) = self.playback().unwrap_or((0., 0.));
        let m = |s: f64| format!("{}:{:02}", s as i64 / 60, s as i64 % 60);
        let y = self.a - FOOTER;
        let b = g.CreateSolidColorBrush(&color(0xFFC8CAD6), None)?;
        let l = self.ink.layout(&format!("{} / {}", m(v), m(d)), 12., 400, 100., 20., false)?;
        g.DrawTextLayout(Vector2 { X: 18., Y: y + 8. }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_NONE);
        let an = self.w - 146.;
        b.SetColor(&color(0xFF34374A));
        let r = |w: f32| D2D1_ROUNDED_RECT { rect: rect_f(122., y + 14., w, 5.), radiusX: 2.5, radiusY: 2.5 };
        g.FillRoundedRectangle(&r(an), &b);
        if d > 0. {
            let k = an * (v / d) as f32;
            b.SetColor(&color(0xFFFF5A50));
            g.FillRoundedRectangle(&r(k.max(5.)), &b);
            g.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: 122. + k, Y: y + 16.5 }, radiusX: 6., radiusY: 6. }, &b)
        }
        Ok(())
    }
    fn zone(&self, l: LPARAM) -> u8 {
        let (x, y) = ((l.0 & 0xffff) as i16 as f32 / self.dpi, (l.0 >> 16) as i16 as f32 / self.dpi);
        if self.toolbar && y > self.a - FOOTER {
            4
        } else if !self.sheets.is_empty() && y > self.a - FOOTER - 4. {
            5
        } else if y > HEADER {
            0
        } else if x > self.w - 46. {
            2
        } else if let Some(b) = self.buttons().iter().find(|b| x >= b.2 - 3. && x < b.2 + b.3 + 3.) {
            b.0
        } else {
            3
        }
    }
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let video = with_state(|e| e.video_wnd == h).unwrap_or(false);
    match m {
        M_LOADED => {
            let c = *Box::from_raw(l.0 as *mut Loaded);
            with_state(|e| e.show_loaded(c));
        }
        M_CHANGED => {
            SetTimer(Some(h), 2, 110, None);
        }
        WM_MOUSEACTIVATE => return LRESULT(3),
        WM_CLOSE => {
            with_state(|e| e.stop());
            PostQuitMessage(0)
        }
        WM_TIMER if w.0 == 2 => {
            let _ = KillTimer(Some(h), 2);
            if let Some((o, p)) = with_state(|e| (e.owner, e.req.clone())) {
                if let Some(r) = selected_path(o) {
                    if with_state(|e| e.path != r) == Some(true) {
                        let _ = p.send((r, 0));
                    }
                }
            }
        }
        WM_TIMER if w.0 == 4 => {
            let _ = KillTimer(Some(h), 4);
            with_state(|e| {
                e.notice.clear();
                e.paint()
            });
        }
        M_OCR => {
            let t = *Box::from_raw(l.0 as *mut String);
            with_state(|e| {
                if t.is_empty() {
                    e.flash(tr("no_text_found"))
                } else {
                    copy_text(&t);
                    e.flash(tr("text_copied"))
                }
            });
        }
        WM_TIMER if w.0 == 3 => {
            with_state(|e| {
                let t = if let Content::Gif(v, k) = &mut e.content {
                    *k = (*k + 1) % v.len();
                    v[*k].1
                } else {
                    return;
                };
                e.paint();
                SetTimer(Some(h), 3, t.max(20), None);
            });
        }
        WM_TIMER => {
            with_state(|e| {
                if e.player.is_some() {
                    e.paint()
                }
            });
            let f = GetForegroundWindow();
            if with_state(|e| f != e.owner && f != e.h && f != e.video_wnd && !f.is_invalid()) == Some(true) {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            with_state(|e| {
                if !e.measured && matches!(e.content, Content::Media(true)) {
                    if let Some(r) = e.player.clone() {
                        let mut t = SIZE::default();
                        if r.GetNativeVideoSize(Some(&mut t), None).is_ok() && t.cx > 0 && t.cy > 0 {
                            e.measured = true;
                            let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN) as f32 / e.dpi, GetSystemMetrics(SM_CYSCREEN) as f32 / e.dpi);
                            let z = (sw * 0.62 / t.cx as f32).min(sh * 0.72 / t.cy as f32);
                            e.w = (t.cx as f32 * z + 12.).max(640.);
                            e.a = t.cy as f32 * z + HEADER + FOOTER;
                            e.info = format!("{} × {} · {}", t.cx, t.cy, e.info);
                            e.center(sw, sh);
                            e.paint();
                            e.place_video();
                            let _ = r.UpdateVideo();
                        }
                    }
                }
            });
        }
        WM_LBUTTONUP if video => {
            with_state(|e| {
                if let Some(r) = &e.player {
                    let _ = if r.GetState().is_ok_and(|s| s == MFP_MEDIAPLAYER_STATE_PLAYING) { r.Pause() } else { r.Play() };
                }
            });
        }
        WM_PAINT if video => {
            let mut p = PAINTSTRUCT::default();
            let _ = BeginPaint(h, &mut p);
            with_state(|e| {
                if let Some(r) = &e.player {
                    let _ = r.UpdateVideo();
                }
            });
            let _ = EndPaint(h, &p);
        }
        WM_LBUTTONDOWN if !video && with_state(|e| e.zone(l)) == Some(4) => {
            with_state(|e| {
                if let Some((_, d)) = e.playback() {
                    let x = (l.0 & 0xffff) as i16 as f32 / e.dpi;
                    e.skip(((x - 122.) / (e.w - 146.)).clamp(0., 1.) as f64 * d);
                    e.paint()
                }
            });
        }
        WM_LBUTTONDOWN if !video && with_state(|e| matches!(e.content, Content::Doc(..)) && e.zone(l) == 0) == Some(true) => {
            with_state(|e| {
                e.marked = e.char_at(l).map(|p| (p, p));
                e.grab = Some((-1, -1));
                SetCapture(h);
                e.paint()
            });
        }
        WM_MOUSEMOVE if with_state(|e| e.grab == Some((-1, -1)) && matches!(e.content, Content::Doc(..))) == Some(true) => {
            with_state(|e| {
                let y = (l.0 >> 16) as i16 as f32 / e.dpi;
                let d = if y > e.a - e.footer() - 6. {
                    24.
                } else if y < HEADER {
                    -24.
                } else {
                    0.
                };
                e.scroll = (e.scroll + d).clamp(0., e.max_scroll());
                if let (Some((a, _)), Some(q)) = (e.marked, e.char_at(l)) {
                    e.marked = Some((a, q));
                    e.paint()
                }
            });
        }
        WM_LBUTTONDOWN if with_state(|e| (e.zoom > 1. || matches!(e.content, Content::Mesh(..))) && e.zone(l) == 0) == Some(true) => {
            with_state(|e| {
                e.grab = Some(((l.0 & 0xffff) as i16 as i32, (l.0 >> 16) as i16 as i32));
                SetCapture(h);
            });
        }
        WM_MOUSEMOVE if with_state(|e| e.grab.is_some()) == Some(true) => {
            with_state(|e| {
                let (x, y) = ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16) as i16 as i32);
                if let Some((a, b)) = e.grab.replace((x, y)) {
                    if let Content::Mesh(_, yaw, tilt) = &mut e.content {
                        *yaw += (x - a) as f32 * 0.008;
                        *tilt = (*tilt + (y - b) as f32 * 0.008).clamp(-1.57, 1.57);
                        e.paint();
                        return;
                    }
                    e.ox += (x - a) as f32 / e.dpi;
                    e.oy += (y - b) as f32 / e.dpi;
                    e.clamp_pan();
                    e.paint()
                }
            });
        }
        WM_LBUTTONUP if with_state(|e| e.grab.take().is_some()) == Some(true) => {
            let _ = ReleaseCapture();
        }
        WM_LBUTTONDOWN if with_state(|e| e.zone(l)) == Some(3) => {
            let _ = ReleaseCapture();
            SendMessageW(h, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(l));
        }
        WM_MOVE if !video => {
            with_state(|e| {
                e.x = (l.0 & 0xffff) as i16 as i32;
                e.y = (l.0 >> 16) as i16 as i32;
                if e.player.is_some() && matches!(e.content, Content::Media(true)) {
                    e.place_video()
                }
            });
        }
        WM_LBUTTONUP => match with_state(|e| e.zone(l)) {
            Some(1) => {
                if let Some(r) = with_state(|e| e.path.clone()) {
                    ShellExecuteW(None, w!("open"), &HSTRING::from(r), None, None, SW_SHOWNORMAL);
                }
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            Some(2) => {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            Some(6) => {
                with_state(|e| e.copy());
            }
            Some(7) => {
                with_state(|e| e.copy_ocr());
            }
            Some(5) => {
                with_state(|e| {
                    let x = (l.0 & 0xffff) as i16 as f32 / e.dpi;
                    let k = e.tab_x.borrow().windows(2).position(|z| x >= z[0] && x < z[1]);
                    if let Some(k) = k {
                        if k != e.index {
                            let _ = e.req.send((e.path.clone(), k as u32));
                        }
                    }
                });
            }
            _ => {}
        },
        WM_MOUSEMOVE if !video => {
            with_state(|e| {
                let z = e.zone(l);
                if z != e.hover {
                    e.hover = z;
                    e.paint()
                }
            });
        }
        WM_SETCURSOR => {
            let _ = SetCursor(
                LoadCursorW(
                    None,
                    if with_state(|e| matches!(e.hover, 1 | 2 | 4..=7)) == Some(true) {
                        IDC_HAND
                    } else if with_state(|e| e.hover == 0 && matches!(e.content, Content::Doc(..))) == Some(true) {
                        IDC_IBEAM
                    } else {
                        IDC_ARROW
                    },
                )
                .ok(),
            );
            return LRESULT(1);
        }
        WM_MOUSEWHEEL => {
            let d = (w.0 >> 16) as i16;
            with_state(|e| {
                if matches!(e.content, Content::Mesh(..)) {
                    e.zoom = (e.zoom * if d > 0 { 1.15 } else { 0.87 }).clamp(0.3, 12.);
                    e.paint()
                } else if matches!(e.content, Content::Image(_)) || matches!(e.content, Content::Pdf(..)) && w.0 & 8 != 0 {
                    let mut p = POINT { x: (l.0 & 0xffff) as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
                    let _ = ScreenToClient(h, &mut p);
                    e.zoom_at(if d > 0 { 1.25 } else { 0.8 }, p.x as f32 / e.dpi, p.y as f32 / e.dpi)
                } else if e.player.is_some() {
                    if let Some((v, _)) = e.playback() {
                        e.skip(v + if d > 0 { 5. } else { -5. });
                        e.paint()
                    }
                } else if let Content::Pdf(_, p, n) = e.content {
                    if e.zoom > 1. {
                        let v = e.oy;
                        e.oy += d as f32 * 0.7;
                        e.clamp_pan();
                        if (e.oy - v).abs() > 0.5 {
                            e.paint();
                            return;
                        }
                    }
                    let q = if d < 0 { (p + 1).min(n - 1) } else { p.saturating_sub(1) };
                    if q != p {
                        let _ = e.req.send((e.path.clone(), q));
                    }
                } else {
                    let c = (e.scroll - d as f32 * 0.7).clamp(0., e.max_scroll());
                    if c != e.scroll {
                        e.scroll = c;
                        e.paint()
                    }
                }
            });
        }
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}
pub unsafe fn run() -> Result<()> {
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    let owner = GetForegroundWindow();
    let path = match std::env::args().nth(2) {
        Some(r) => r,
        None => match selected_path(owner) {
            Some(r) => r,
            None => return Ok(()),
        },
    };
    let i: HINSTANCE = GetModuleHandleW(None)?.into();
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: i,
        lpszClassName: w!("SnipeekPreview"),
        hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
        ..Default::default()
    });
    let v = |t: PCWSTR, x: WINDOW_EX_STYLE, d| {
        CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | x, w!("SnipeekPreview"), t, WS_POPUP, 0, 0, 10, 10, d, None, Some(i), None)
    };
    let h = v(w!("Snipeek preview"), WS_EX_LAYERED, None)?;
    let video_wnd = v(w!("Video"), Default::default(), Some(h))?;
    let (tx, rx) = mpsc::channel::<(String, u32)>();
    let p = h.0 as isize;
    let (mw, mh) = ((GetSystemMetrics(SM_CXSCREEN) as f32 * 0.8) as u32, (GetSystemMetrics(SM_CYSCREEN) as f32 * 0.84) as u32);
    std::thread::spawn(move || {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let mut doc: Doc = None;
        while let Ok(mut q) = rx.recv() {
            while let Ok(o) = rx.try_recv() {
                q = o
            }
            let c = Box::into_raw(Box::new(load(&q.0, q.1, &mut doc, mw, mh)));
            if PostMessageW(Some(HWND(p as _)), M_LOADED, WPARAM(0), LPARAM(c as _)).is_err() {
                drop(Box::from_raw(c))
            }
        }
    });
    let _ = tx.send((path, 0));
    let mut ink = Ink::new()?;
    ink.keep = true;
    let button_w = ["open", "copy", "text"].map(|k| ink.width(tr(k), 13., 600) + 28.);
    V.with(|e| {
        *e.borrow_mut() = Some(Preview {
            h,
            video_wnd,
            ink,
            dpi: GetDpiForSystem() as f32 / 96.,
            owner,
            path: String::new(),
            info: String::new(),
            content: Content::Card(None, String::new()),
            layout: None,
            scroll: 0.,
            w: 400.,
            a: 200.,
            x: 0,
            y: 0,
            req: tx,
            player: None,
            measured: false,
            hover: 0,
            zoom: 1.,
            ox: 0.,
            oy: 0.,
            grab: None,
            toolbar: false,
            brushed: Default::default(),
            sheets: vec![],
            index: 0,
            tab_x: Default::default(),
            marked: None,
            notice: String::new(),
            hires: false,
            cover: None,
            host: None,
            button_w,
        })
    });
    SetTimer(Some(h), 1, 250, None);
    let mut m = MSG::default();
    while GetMessageW(&mut m, None, 0, 0).as_bool() {
        DispatchMessageW(&m);
    }
    let e = V.with(|e| e.borrow_mut().take());
    drop(e);
    std::process::exit(0)
}
#[cfg(test)]
mod t {
    use super::*;
    #[test]
    fn decoding() {
        assert_eq!(decode_text("ñandú".as_bytes()).unwrap(), "ñandú");
        assert_eq!(decode_text(&[0xF1, b'a', b'n']).unwrap(), "ñan");
        assert_eq!(decode_text(&[0xFF, 0xFE, b'a', 0]).unwrap(), "a");
        assert!(decode_text(&[1, 0, 2]).is_none());
        assert_eq!(decode_text(&"añ".as_bytes()[..2]).unwrap(), "a");
        assert_eq!((human_size(999), human_size(2048), human_size(5 << 20)), ("999 bytes".into(), "2.0 KB".into(), "5.0 MB".into()));
    }
    /// Loads every file of the folder named by SNIPEEK_SAMPLES and says what came out.
    #[test]
    fn samples() {
        let Ok(dir) = std::env::var("SNIPEEK_SAMPLES") else { return };
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        files.sort();
        let _ = std::fs::create_dir_all(format!("{dir}/out"));
        for f in files {
            let t = std::time::Instant::now();
            let l = unsafe { load(&f.to_string_lossy(), 0, &mut None, 1200, 800) };
            let ms = t.elapsed().as_millis();
            let name = f.file_name().unwrap().to_string_lossy().into_owned();
            let save = |i: &Img| {
                let _ = unsafe { image::save(i, &format!("{dir}/out/{name}.png")) };
            };
            let kind = match &l.content {
                Content::Image(i) => {
                    save(i);
                    "image".to_string()
                }
                Content::Pdf(i, _, n) => {
                    save(i);
                    format!("{n} pages")
                }
                Content::Mesh(m, a, b) => {
                    save(&m.draw(700, 500, *a, *b, 1.));
                    "3D".into()
                }
                Content::Doc(s, m, k) => format!("text {k} ({} marks) {:?}", m.len(), s.chars().take(150).collect::<String>()),
                Content::Media(v) => format!("media {v}"),
                Content::Gif(v, _) => format!("gif {}", v.len()),
                Content::Card(_, s) => format!("CARD {s:?}"),
                Content::Hosted(_) => "hosted".into(),
            };
            println!("{name}: {ms} ms | {} | {:?} | {kind}", l.info, l.sheets);
        }
    }
    #[test]
    fn natural_order() {
        let mut v = ["p10", "p2", "P1", "a"];
        v.sort_by_key(|x| natural_key(x));
        assert_eq!(v, ["a", "P1", "p2", "p10"]);
    }
    #[test]
    fn zip_listing() {
        let mut d = vec![];
        let n = b"hola/a.txt";
        let mut c = vec![0u8; 46];
        c[..4].copy_from_slice(b"PK\x01\x02");
        c[24] = 7;
        c[28] = n.len() as u8;
        c.extend(n);
        let l = d.len() as u32;
        d.extend(&c);
        let mut f = vec![0u8; 22];
        f[..4].copy_from_slice(b"PK\x05\x06");
        f[10] = 1;
        f[16..20].copy_from_slice(&l.to_le_bytes());
        d.extend(f);
        assert_eq!(zip(&d).unwrap(), [("hola/a.txt".to_string(), 7)]);
        assert!(zip(b"nada").is_none());
    }
}
