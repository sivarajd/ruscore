//! Rebuild `assets/icon.png`, `icon.ico` and `icon.icns` from the SVG drawings:
//! `cargo run -p ruscore --example app_icon`
use resvg::{tiny_skia, usvg};
use std::path::Path;

/// The largest size drawn from the simplified `icon-small.svg`.
const SMALL_MAX: u32 = 24;
const ICO_SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let load = |name: &str| -> Result<usvg::Tree, Box<dyn std::error::Error>> {
        let svg = std::fs::read(assets.join(name))?;
        Ok(usvg::Tree::from_data(&svg, &usvg::Options::default())?)
    };
    let (large, small) = (load("icon.svg")?, load("icon-small.svg")?);

    let mut images = Vec::new();
    for size in ICO_SIZES {
        let pixmap = draw(if size <= SMALL_MAX { &small } else { &large }, size)?;
        // Windows expects PNG only for the 256 px image.
        let data = if size == 256 { pixmap.encode_png()? } else { bitmap(&pixmap) };
        images.push((size, data));
    }
    std::fs::write(assets.join("icon.ico"), ico(&images))?;
    std::fs::write(assets.join("icon.icns"), icns(&load("icon.svg")?)?)?;
    std::fs::write(assets.join("icon.png"), draw(&large, 256)?.encode_png()?)?;
    Ok(())
}

/// The macOS icon: a PNG for each size, with the space Apple's own icons leave around them.
fn icns(tree: &usvg::Tree) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    const KINDS: [(&[u8; 4], u32); 8] = [
        (b"ic11", 32),
        (b"ic12", 64),
        (b"ic07", 128),
        (b"ic13", 256),
        (b"ic08", 256),
        (b"ic14", 512),
        (b"ic09", 512),
        (b"ic10", 1024),
    ];
    let mut body = Vec::new();
    for (kind, size) in KINDS {
        let mut pixmap = tiny_skia::Pixmap::new(size, size).ok_or("empty icon size")?;
        let margin = size as f32 * 100.0 / 1024.0;
        let scale = (size as f32 - 2.0 * margin) / tree.size().width();
        let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(margin, margin);
        resvg::render(tree, transform, &mut pixmap.as_mut());
        let png = pixmap.encode_png()?;
        body.extend(kind);
        body.extend((png.len() as u32 + 8).to_be_bytes());
        body.extend(png);
    }
    let mut out = b"icns".to_vec();
    out.extend((body.len() as u32 + 8).to_be_bytes());
    out.extend(body);
    Ok(out)
}

fn draw(tree: &usvg::Tree, size: u32) -> Result<tiny_skia::Pixmap, &'static str> {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).ok_or("empty icon size")?;
    let scale = size as f32 / tree.size().width();
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(tree, transform, &mut pixmap.as_mut());
    Ok(pixmap)
}

/// A 32-bit icon bitmap: header, BGRA rows from the bottom up, then an unused mask.
fn bitmap(pixmap: &tiny_skia::Pixmap) -> Vec<u8> {
    let size = pixmap.width();
    let mut out = Vec::new();
    out.extend(40u32.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend((size * 2).to_le_bytes()); // picture and mask together
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend([0; 24]);
    for y in (0..size).rev() {
        for x in 0..size {
            let c = pixmap.pixel(x, y).expect("inside the icon").demultiply();
            out.extend([c.blue(), c.green(), c.red(), c.alpha()]);
        }
    }
    let mask_row = size.div_ceil(32) * 4;
    out.resize(out.len() + (mask_row * size) as usize, 0);
    out
}

fn ico(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    for word in [0u16, 1, images.len() as u16] {
        out.extend(word.to_le_bytes());
    }
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, data) in images {
        let side = *size as u8; // 256 is stored as 0
        out.extend([side, side, 0, 0, 1, 0, 32, 0]);
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in images {
        out.extend(data);
    }
    out
}
