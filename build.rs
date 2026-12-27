//! Puts the icon, the version and the manifest inside the program, without needing the resource compiler of the Windows SDK.
use std::{env, fs, path::Path};

fn pad(v: &mut Vec<u8>) {
    while v.len() % 4 != 0 {
        v.push(0)
    }
}
fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect()
}
/// One resource of a .res file.
fn resource(out: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    pad(out);
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for id in [kind, name] {
        out.extend(0xFFFFu16.to_le_bytes());
        out.extend(id.to_le_bytes())
    }
    out.extend([0; 4]);
    out.extend(0x1030u16.to_le_bytes());
    out.extend(0x409u16.to_le_bytes());
    out.extend([0; 8]);
    out.extend(data)
}
/// A node of the version information tree.
fn node(name: &str, text: bool, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut v = vec![0, 0];
    v.extend(((if text { value.len() / 2 } else { value.len() }) as u16).to_le_bytes());
    v.extend((text as u16).to_le_bytes());
    v.extend(wide(name));
    pad(&mut v);
    v.extend(value);
    for c in children {
        pad(&mut v);
        v.extend(c)
    }
    let n = (v.len() as u16).to_le_bytes();
    v[..2].copy_from_slice(&n);
    v
}

fn main() {
    println!("cargo:rerun-if-changed=assets/snipeek.ico");
    println!("cargo:rerun-if-changed=lang");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let mut out = vec![];
    resource(&mut out, 0, 0, &[]);
    let ico = fs::read("assets/snipeek.ico").unwrap();
    let count = ico[4] as usize;
    let mut group = ico[..6].to_vec();
    for k in 0..count {
        let e = &ico[6 + k * 16..22 + k * 16];
        let n = |i: usize| u32::from_le_bytes(e[i..i + 4].try_into().unwrap()) as usize;
        resource(&mut out, 3, k as u16 + 1, &ico[n(12)..n(12) + n(8)]);
        group.extend(&e[..12]);
        group.extend((k as u16 + 1).to_le_bytes())
    }
    resource(&mut out, 14, 1, &group);

    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let v: Vec<u16> = version.split('.').map(|x| x.parse().unwrap_or(0)).chain([0]).collect();
    let (high, low) = ((v[0] as u32) << 16 | v[1] as u32, (v[2] as u32) << 16 | v[3] as u32);
    let fixed: Vec<u8> = [0xFEEF04BD, 0x10000, high, low, high, low, 0x3F, 0, 0x40004, 1, 0, 0, 0].iter().flat_map(|x: &u32| x.to_le_bytes()).collect();
    let strings: Vec<Vec<u8>> = [
        ("CompanyName", "Snipeek contributors"),
        ("FileDescription", "Snipeek"),
        ("ProductName", "Snipeek"),
        ("LegalCopyright", "MIT License"),
        ("OriginalFilename", "snipeek.exe"),
        ("FileVersion", &version),
        ("ProductVersion", &version),
    ]
    .iter()
    .map(|(k, v)| node(k, true, &wide(v), &[]))
    .collect();
    let table = node("StringFileInfo", true, &[], &[node("040904b0", true, &[], &strings)]);
    let vars = node("VarFileInfo", true, &[], &[node("Translation", false, &[9, 4, 0xB0, 4], &[])]);
    resource(&mut out, 16, 1, &node("VS_VERSION_INFO", false, &fixed, &[table, vars]));

    let manifest = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
  <dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>
</assembly>"#;
    resource(&mut out, 24, 1, manifest.as_bytes());
    let file = Path::new(&env::var("OUT_DIR").unwrap()).join("snipeek.res");
    fs::write(&file, out).unwrap();
    println!("cargo:rustc-link-arg-bins={}", file.display());
    println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
}
