// SPDX-License-Identifier: MIT
//! The Windows program's resources (feature `exe-info`): its icon, rendered from
//! `tools/icons/warioland3.svg` at the sizes Explorer shows, and its version information (name,
//! description, version, licence). Written as a compiled resource file (`.res`) for the
//! linker, without a resource compiler: MSVC's `link.exe` and `lld-link` take it as an input.

use std::path::Path;

/// The icon's sizes in pixels (256 is stored as 0 in the icon directory).
const SIZES: [u32; 7] = [16, 20, 24, 32, 48, 64, 256];

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
/// English (United States), as the version information's translation says.
const LANGUAGE: u16 = 0x0409;

/// Writes `warioland3.res` into `out` and has the program linked with it.
pub fn resources(manifest: &Path, out: &Path) {
    let svg_path = manifest.join("../../tools/icons/warioland3.svg");
    println!("cargo::rerun-if-changed={}", svg_path.display());
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        println!("cargo::warning=exe-info: the icon is linked for the MSVC targets only");
        return;
    }
    let svg = std::fs::read(&svg_path).expect("tools/icons/warioland3.svg");
    let mut res = Vec::new();
    // A .res file starts with an empty resource.
    entry(&mut res, 0, 0, 0, 0, &[]);
    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
    for (i, &size) in SIZES.iter().enumerate() {
        let png = render(&svg, size);
        let id = i as u16 + 1;
        entry(&mut res, RT_ICON, id, 0x1010, LANGUAGE, &png);
        let side = if size >= 256 { 0 } else { size as u8 };
        group.extend_from_slice(&[side, side, 0, 0]);
        group.extend_from_slice(&1u16.to_le_bytes());
        group.extend_from_slice(&32u16.to_le_bytes());
        group.extend_from_slice(&(png.len() as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    entry(&mut res, RT_GROUP_ICON, 1, 0x1030, LANGUAGE, &group);
    entry(&mut res, RT_VERSION, 1, 0x0030, LANGUAGE, &version_info());
    let path = out.join("warioland3.res");
    std::fs::write(&path, &res).expect("warioland3.res");
    println!("cargo::rustc-link-arg-bins={}", path.display());
}

/// The SVG at `size` × `size` pixels, as PNG (Windows reads PNG icons of any size).
fn render(svg: &[u8], size: u32) -> Vec<u8> {
    let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default())
        .expect("the icon's SVG");
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).expect("a pixmap");
    let scale = size as f32 / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().expect("the icon as PNG")
}

/// One resource: its header (type and name as numbers) and its data, padded to four bytes.
fn entry(res: &mut Vec<u8>, kind: u16, name: u16, flags: u16, language: u16, data: &[u8]) {
    res.extend_from_slice(&(data.len() as u32).to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    for n in [kind, name] {
        res.extend_from_slice(&0xffffu16.to_le_bytes());
        res.extend_from_slice(&n.to_le_bytes());
    }
    res.extend_from_slice(&0u32.to_le_bytes()); // data version
    res.extend_from_slice(&flags.to_le_bytes());
    res.extend_from_slice(&language.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes()); // version
    res.extend_from_slice(&0u32.to_le_bytes()); // characteristics
    res.extend_from_slice(data);
    pad(res);
}

fn pad(b: &mut Vec<u8>) {
    while !b.len().is_multiple_of(4) {
        b.push(0);
    }
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// A node of the version information: length, value length, type (1: text), key, value,
/// children, each aligned to four bytes from the start of the resource (which is aligned).
fn node(key: &str, value: &[u8], value_len: u16, text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend_from_slice(&value_len.to_le_bytes());
    b.extend_from_slice(&u16::from(text).to_le_bytes());
    b.extend_from_slice(&utf16(key));
    pad(&mut b);
    b.extend_from_slice(value);
    for c in children {
        pad(&mut b);
        b.extend_from_slice(c);
    }
    let len = b.len() as u16;
    b[..2].copy_from_slice(&len.to_le_bytes());
    b
}

fn version_info() -> Vec<u8> {
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let mut parts = version
        .split(['.', '-', '+'])
        .map(|p| p.parse::<u16>().unwrap_or(0));
    let mut v = [0u16; 4];
    for x in &mut v[..3] {
        *x = parts.next().unwrap_or(0);
    }
    let ms = (u32::from(v[0]) << 16) | u32::from(v[1]);
    let ls = (u32::from(v[2]) << 16) | u32::from(v[3]);
    let mut fixed = Vec::new();
    for x in [
        0xfeef_04bd, // signature
        0x0001_0000, // structure version
        ms,
        ls, // file version
        ms,
        ls,          // product version
        0x3f,        // flags mask
        0,           // flags
        0x0004_0004, // VOS_NT_WINDOWS32
        1,           // VFT_APP
        0,           // subtype
        0,
        0, // date
    ] {
        fixed.extend_from_slice(&u32::to_le_bytes(x));
    }
    let strings: Vec<Vec<u8>> = [
        ("FileDescription", "Wario Land 3"),
        ("ProductName", "Wario Land 3 (WarioLand3Recomp)"),
        ("FileVersion", version.as_str()),
        ("ProductVersion", version.as_str()),
        ("InternalName", "warioland3"),
        ("OriginalFilename", "warioland3.exe"),
        (
            "Comments",
            "Wario Land 3, recompiled from your own cartridge. Unofficial, not affiliated with Nintendo.",
        ),
        ("LegalCopyright", "WarioLand3Recomp, MIT licence"),
    ]
    .iter()
    .map(|(k, v)| {
        let value = utf16(v);
        node(k, &value, (value.len() / 2) as u16, true, &[])
    })
    .collect();
    let table = node("040904b0", &[], 0, true, &strings);
    let string_info = node("StringFileInfo", &[], 0, true, &[table]);
    let mut translation = Vec::new();
    translation.extend_from_slice(&LANGUAGE.to_le_bytes());
    translation.extend_from_slice(&1200u16.to_le_bytes()); // UTF-16
    let var = node("Translation", &translation, 4, false, &[]);
    let var_info = node("VarFileInfo", &[], 0, true, &[var]);
    node(
        "VS_VERSION_INFO",
        &fixed,
        fixed.len() as u16,
        false,
        &[string_info, var_info],
    )
}
