<div align="center">
<img src="assets/icon.png" width="96" alt="">

# Snipeek

**Screenshots and spacebar file preview for Windows, in one small native program.**

[Español](README.es.md)

**[Download for Windows](https://github.com/Rodluisfelipe/snipeek/releases/latest/download/snipeek.exe)** · [All versions](../../releases)

<img src="assets/hero.en.png" alt="Snipeek in one picture: preview files with Space, take screenshots with Print Screen, cover personal data. 200+ file types, 1.2 MB, 23 languages, no account.">
</div>

- **Press Print Screen**: select, draw, copy. It can find and cover personal data for you.
- **Press Space on a file**: see it without opening it. More than 200 file types.
- **One file of about 1 MB.** No installer needed, no .NET, no browser engine, no account and no telemetry.

## Why another one

Snipeek does its work in short lived processes. The part that stays in the tray only waits for keys. When you close a preview or a screenshot, that process ends and Windows gets all its memory back.

Measured on one Windows 11 laptop: previews appeared in 0.1 to 0.3 seconds and used 10 to 25 MB for documents, code and 3D models. Big photos and PDF files used up to 82 MB.

## Screenshots

<img src="assets/snip.png" alt="A screenshot with an arrow, a box and personal data covered">

| Key | What it does |
|---|---|
| `Print Screen` | Start. Click a window or drag an area. It is copied right away |
| `A` `B` `H` `T` `N` | Arrow, box, highlight, type, numbered steps |
| `D` | Find and cover personal data |
| `X` | Cover something by hand |
| `P` | Pin the picture on top of other windows |
| `1` to `5`, mouse wheel | Color |
| `Ctrl+Z`, `Ctrl+S`, `Esc` | Undo, save, close |

Before you select: `A` takes the whole screen, `R` repeats the last area and `C` copies the color under the pointer.

You can also copy the text of a picture. Windows reads it on your computer, in the languages you have installed.

### Covering personal data

Snipeek looks for e-mail addresses, phone and ID numbers, cards, bank accounts, IP addresses, street addresses, passwords after a label, and API keys. It paints a solid block over them, so there is no blur to undo.

**It can miss things. Names are never detected.** Look at the picture before you share it.

## File preview

Select a file in File Explorer and press `Space`. Press it again, or `Esc`, to close. The arrow keys move to the next file.

| | |
|---|---|
| Pictures | JPG, PNG, GIF, WebP, SVG, TIFF, BMP, ICO, TGA, QOI, HDR, PCX, DDS, PPM, EMF, WMF, ICNS |
| Design | PSD, PSB, AI, Sketch, Krita, OpenRaster, Procreate |
| Camera RAW | DNG, CR2, CR3, NEF, ARW, RAF, ORF, RW2 and more |
| Documents | PDF, DOCX, DOC, ODT, RTF, PPTX, PPT, ODP, EPUB, FB2, Markdown |
| Tables and data | XLSX, XLS, ODS, CSV, TSV, SQLite, JSON, Jupyter notebooks |
| E-mail | EML, MSG |
| 3D models | STL, OBJ, PLY, OFF, 3MF, GLB. Drag to turn them |
| Fonts | TTF, OTF, TTC, WOFF |
| Archives | ZIP, 7z, RAR, TAR, GZ, ISO, CAB, DEB, RPM, APK, JAR and more |
| Comics | CBZ, CBR, CB7 |
| Audio and video | MP4, MKV, MOV, AVI, WebM, MP3, FLAC, WAV, M4A, OGG and more |
| Code | Colors for the common languages, and any text file |
| Other | Folders, programs, torrents, shortcuts |

What to expect:

- HEIC, AVIF, JPEG XL and some videos need the codec from the Microsoft Store.
- Office documents show their text and tables, not the page design.
- For other types Snipeek uses the preview program installed for File Explorer, when there is one.

## Install

Download `snipeek.exe` from the releases page and run it. To start it with Windows, right click its tray icon.

To keep the settings next to the program, on a USB drive for example, create an empty file called `portable` beside it.

It needs Windows 10 version 1809 or later, 64-bit. **So far it has only been tested on Windows 11.** Reports from Windows 10 and from several monitors are very welcome.

## Privacy

Snipeek never connects to the internet. The only exception is the assistant below, which is off unless you turn it on.

## For developers: ask an assistant about a screenshot

Hold `Shift` and right click the tray icon to find **Assistant for developers**. If you turn it on, screenshots get an **Ask Claude** button.

- It runs the [Claude Code](https://claude.com/claude-code) program you already have, with your account. Snipeek stores no keys.
- The picture and your question are sent only when you press `Enter`.
- All tools of the assistant are turned off, so it can only answer.

Other assistants can be added in [`src/ask.rs`](src/ask.rs).

## Languages

English, Español, Português, Français, Deutsch, Italiano, Nederlands, Polski, Türkçe, Русский, Українська, 简体中文, 繁體中文, 日本語, 한국어, Tiếng Việt, Bahasa Indonesia, Svenska, Čeština, Română, Magyar, हिन्दी, العربية.

Most of these translations have not been checked by a native speaker yet. Fixing one is a great first contribution: each language is a short text file in [`lang`](lang).

## Build

```
cargo build --release
```

You need Rust and the Visual Studio C++ build tools. See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
