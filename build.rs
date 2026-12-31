//! Puts the icon, version and manifest into the program without needing a resource compiler.
use std::{env, fs, path::Path};
fn entry(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes()); out.extend(32u32.to_le_bytes());
    for n in [0xffff, kind, 0xffff, id] { out.extend(n.to_le_bytes()) }
    out.extend(0u32.to_le_bytes()); out.extend(0x1030u16.to_le_bytes()); out.extend(0x409u16.to_le_bytes()); out.extend([0; 8]);
    out.extend(data);
    while out.len() % 4 != 0 { out.push(0) }
}
fn block(key: &str, value: &[u8], text: bool, kids: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0u8; 2];
    b.extend((if text { value.len() / 2 } else { value.len() } as u16).to_le_bytes()); b.extend((text as u16).to_le_bytes());
    for c in key.encode_utf16().chain([0]) { b.extend(c.to_le_bytes()) }
    while b.len() % 4 != 0 { b.push(0) }
    b.extend(value);
    for k in kids { while b.len() % 4 != 0 { b.push(0) } b.extend(k) }
    let n = b.len() as u16;
    b[..2].copy_from_slice(&n.to_le_bytes());
    b
}
fn main() {
    println!("cargo:rerun-if-changed=res");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=youtube.json");
    // Without the file the app builds as well, just without uploading.
    let keys = fs::read_to_string("youtube.json").unwrap_or_default();
    let get = |n: &str| keys.split_once(&format!("\"{n}\":\"")).and_then(|x| x.1.split('"').next()).unwrap_or_default().to_string();
    println!("cargo:rustc-env=YOUTUBE_ID={}", get("client_id"));
    println!("cargo:rustc-env=YOUTUBE_KEY={}", get("client_secret"));
    let mut out = Vec::new();
    entry(&mut out, 0, 0, &[]);
    out[8..16].copy_from_slice(&[0xff, 0xff, 0, 0, 0xff, 0xff, 0, 0]);
    // The app, then the tray's three states.
    let mut id = 0u16;
    for (g, name) in ["geilerclip", "idle", "ready", "recording"].iter().enumerate() {
        let ico = fs::read(format!("res/{name}.ico")).unwrap();
        let n = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        let mut group = ico[..6].to_vec();
        for i in 0..n {
            let e = &ico[6 + i * 16..22 + i * 16];
            let (len, at) = (u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize, u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize);
            id += 1;
            entry(&mut out, 3, id, &ico[at..at + len]);
            group.extend(&e[..12]); group.extend(id.to_le_bytes());
        }
        entry(&mut out, 14, g as u16 + 1, &group);
    }
    let v = env::var("CARGO_PKG_VERSION").unwrap();
    let p: Vec<u32> = v.split('.').map(|x| x.parse().unwrap_or(0)).collect();
    let mut fixed = Vec::new();
    for x in [0xfeef04bd, 0x10000, p[0] << 16 | p[1], p[2] << 16, p[0] << 16 | p[1], p[2] << 16, 0x3f, 0, 0x40004, 1, 0, 0, 0u32] { fixed.extend(x.to_le_bytes()) }
    let s = |k: &str, t: &str| block(k, &t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<_>>(), true, &[]);
    let info = block("StringFileInfo", &[], true, &[block("040904b0", &[], true, &[s("FileDescription", "GeilerClip"), s("ProductName", "GeilerClip"), s("FileVersion", &v), s("ProductVersion", &v), s("OriginalFilename", "geilerclip.exe")])]);
    let lang = block("VarFileInfo", &[], true, &[block("Translation", &[9, 4, 0xb0, 4], false, &[])]);
    entry(&mut out, 16, 1, &block("VS_VERSION_INFO", &fixed, false, &[info, lang]));
    entry(&mut out, 24, 1, br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0"><trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo><compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility><application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings><dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness><longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware></windowsSettings></application><dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency></assembly>"#);
    let f = Path::new(&env::var("OUT_DIR").unwrap()).join("geilerclip.res");
    fs::write(&f, out).unwrap();
    println!("cargo:rustc-link-arg-bins={}", f.display());
}
