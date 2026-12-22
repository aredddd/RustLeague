//! 自制占位图：按资源路径取色，画几何色块。不含任何官方美术资源。

use image::{ImageFormat, Rgba, RgbaImage};

fn seed(path: &str) -> u32 {
    path.bytes().fold(2_166_136_261, |h, b| (h ^ b as u32).wrapping_mul(16_777_619))
}

fn hsl(h: f32, s: f32, l: f32) -> [f32; 3] {
    let f = |n: f32| {
        let k = (n + h * 12.0) % 12.0;
        l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [f(0.0), f(8.0), f(4.0)]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0))
}

pub fn png(path: &str) -> Vec<u8> {
    let lower = path.to_ascii_lowercase();
    // 同一英雄的头像、原画共用色调：按路径里的第一串数字取种子。
    let digits: String = lower
        .rsplit("champion-")
        .next()
        .filter(|_| lower.contains("champion-"))
        .unwrap_or(&lower)
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    let key = if lower.contains("champion-") { format!("champion{digits}") } else { lower.clone() };
    let (w, h) = match () {
        _ if lower.contains("splash") && !lower.contains("_tile_") => (1280, 720),
        _ if lower.contains("tile") => (380, 380),
        _ if lower.contains("champion-icons") => (120, 120),
        _ => (64, 64),
    };
    let round = lower.contains("perk-images");
    let s = seed(&key);
    // 皮肤各有微差
    let v = seed(&lower);
    let r = |n: u32| ((s >> (n * 5)) & 31) as f32 / 31.0;
    let rv = |n: u32| ((v >> (n * 5)) & 31) as f32 / 31.0;
    let hue = r(0) + if w > 120 { (rv(0) - 0.5) * 0.18 } else { 0.0 };
    let (dark, base, light) = (hsl(hue, 0.35, 0.13), hsl(hue + 0.02, 0.42, 0.33), hsl(hue + 0.09, 0.55, 0.68));
    let (cx, cy, radius) = (0.35 + 0.3 * r(1), 0.36 + 0.2 * r(2), 0.2 + 0.12 * r(3));
    let slope = 0.5 + 1.4 * r(4);
    let petals = 3 + s % 5;

    let image = RgbaImage::from_fn(w, h, |px, py| {
        let aspect = w as f32 / h as f32;
        let (x, y) = ((px as f32 / w as f32 - 0.5) * aspect + 0.5, py as f32 / h as f32);
        let mut c = mix(base, dark, y * 0.9 + (x - 0.5).abs() * 0.4);
        // 斜向山脊
        for layer in 0..3 {
            let l = layer as f32;
            let ridge = 0.62 + l * 0.13 + ((x * slope * 3.0 + l * 1.7 + r(5) * 6.0).sin()) * 0.09;
            if y > ridge {
                c = mix(c, dark, 0.35);
            }
        }
        let (dx, dy) = (x - cx, y - cy);
        let (d, a) = ((dx * dx + dy * dy).sqrt(), dy.atan2(dx));
        let edge = radius * (0.82 + 0.18 * (a * petals as f32 + r(1) * 6.0).cos());
        let soft = 1.5 / h as f32;
        let inside = ((edge - d) / soft + 0.5).clamp(0.0, 1.0);
        c = mix(c, mix(light, base, d / radius * 0.8), inside);
        let ring = ((soft * 1.6 - (d - radius * 1.28).abs()) / soft + 0.5).clamp(0.0, 1.0);
        c = mix(c, light, ring * 0.55);
        // 真实的符文图标是透明底圆形
        let alpha = if round { ((0.5 - ((x - 0.5).powi(2) + (y - 0.5).powi(2)).sqrt()) / soft).clamp(0.0, 1.0) } else { 1.0 };
        let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8);
        Rgba([r, g, b, (alpha * 255.0) as u8])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, ImageFormat::Png).expect("写内存不会失败");
    out.into_inner()
}
