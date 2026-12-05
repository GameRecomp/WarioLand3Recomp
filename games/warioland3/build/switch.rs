// SPDX-License-Identifier: MIT
//! The Switch program's icon (feature `nro-info`): `tools/icons/warioland3.svg` rendered at
//! 256 × 256 on white and written as `icon.jpg` into the build script's output folder, where
//! `tools/build-switch` takes it for elf2nro (the homebrew menu shows a JPEG of that size).

use std::path::Path;

const SIZE: u32 = 256;

pub fn icon(manifest: &Path, out: &Path) {
    let svg_path = manifest.join("../../tools/icons/warioland3.svg");
    println!("cargo::rerun-if-changed={}", svg_path.display());
    let svg = std::fs::read(&svg_path).expect("tools/icons/warioland3.svg");
    let tree = resvg::usvg::Tree::from_data(&svg, &resvg::usvg::Options::default())
        .expect("the icon's SVG");
    let mut pixmap = resvg::tiny_skia::Pixmap::new(SIZE, SIZE).expect("a pixmap");
    pixmap.fill(resvg::tiny_skia::Color::WHITE);
    let scale = SIZE as f32 / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // Opaque now (drawn over white), so the premultiplied pixels are the colours.
    let rgb: Vec<u8> = pixmap
        .data()
        .chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let path = out.join("icon.jpg");
    let encoder = jpeg_encoder::Encoder::new_file(&path, 92).expect("icon.jpg");
    encoder
        .encode(&rgb, SIZE as u16, SIZE as u16, jpeg_encoder::ColorType::Rgb)
        .expect("the icon as JPEG");
}
