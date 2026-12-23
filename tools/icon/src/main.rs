//! 从 SVG 生成图标：cargo run -p icon，在仓库根目录跑。加一个目录参数，就把每个尺寸另存一份 PNG 供查看。

use std::path::Path;

use anyhow::{Context, Result};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{Options, Tree},
};

const DIR: &str = "crates/app/assets/icon";
const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

fn main() -> Result<()> {
    let dir = Path::new(DIR);
    let full = load(&dir.join("icon.svg"))?;
    draw(&full, 512)?.save_png(dir.join("icon-512.png"))?;

    let views = std::env::args().nth(1);
    let mut images = Vec::new();
    for size in SIZES {
        // 小尺寸另有对齐像素的版本，造型相同
        let own = dir.join(format!("icon-{size}.svg"));
        let picture = if own.exists() { draw(&load(&own)?, size)? } else { draw(&full, size)? };
        if let Some(views) = &views {
            std::fs::create_dir_all(views)?;
            picture.save_png(Path::new(views).join(format!("{size}.png")))?;
        }
        // 256 按惯例存 PNG，小的存位图，老程序也认
        images.push((size, if size == 256 { picture.encode_png()? } else { bitmap(&picture) }));
    }
    std::fs::write(dir.join("icon.ico"), ico(&images))?;
    Ok(())
}

fn load(path: &Path) -> Result<Tree> {
    let data = std::fs::read(path).with_context(|| path.display().to_string())?;
    Ok(Tree::from_data(&data, &Options::default())?)
}

fn draw(tree: &Tree, size: u32) -> Result<Pixmap> {
    let mut to = Pixmap::new(size, size).context("尺寸不对")?;
    let scale = size as f32 / tree.size().width();
    resvg::render(tree, Transform::from_scale(scale, scale), &mut to.as_mut());
    Ok(to)
}

/// 32 位 BMP，从下往上存，后面跟一份全零的旧式遮罩。
fn bitmap(picture: &Pixmap) -> Vec<u8> {
    let (w, h) = (picture.width(), picture.height());
    let mut out = Vec::new();
    // 高度按规定写两倍，因为包含遮罩
    for v in [40, w, h * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    for row in picture.pixels().chunks(w as usize).rev() {
        for p in row {
            let c = p.demultiply();
            out.extend([c.blue(), c.green(), c.red(), c.alpha()]);
        }
    }
    out.resize(out.len() + (w.div_ceil(32) * 4 * h) as usize, 0);
    out
}

fn ico(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in [0, 1, images.len() as u16] {
        out.extend(v.to_le_bytes());
    }
    let mut at = 6 + 16 * images.len() as u32;
    for (size, data) in images {
        // 256 在一个字节里写作 0
        out.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(at.to_le_bytes());
        at += data.len() as u32;
    }
    out.extend(images.iter().flat_map(|(_, data)| data));
    out
}
