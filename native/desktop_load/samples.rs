//! Match offscreen/load.rs and offscreen/pictures.rs exactly. This native
//! test has no dependency on the offscreen renderer or its fixture host.
use cliploom::{picture::ImageKind, platform::Payload};

pub(super) const COUNT: usize = 1000;
pub(super) const TEXTS: usize = 900;
pub(super) const BYTES: usize = 251397;
pub(super) fn chinese(n: usize) -> String {
    let d = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    format!("文档{}{}{}号", d[n / 100], d[n / 10 % 10], d[n % 10])
}

pub(super) fn english(n: usize) -> String {
    let letter = |i: usize| char::from(b'a' + (i % 26) as u8);
    format!("note{}{}{}", letter(n / 676), letter(n / 26), letter(n))
}

pub(super) fn heading(n: usize) -> String {
    format!("{} · {}", chinese(n), english(n))
}

// The orange disk and diagonal ridges make a crop, stretch, or swapped
// channel obvious in the rendered review frames. The sky has partial alpha.
pub(super) fn landscape(w: u32, h: u32) -> Payload {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let u = x * 1000 / w as i32;
            let v = y * 1000 / h as i32;
            let radius = (w.min(h) / 8) as i32;
            let dx = x - (w * 69 / 100) as i32;
            let dy = y - (h * 29 / 100) as i32;
            let ridge = 228 + (u - 320).abs() * 6 / 5;
            let color = if v > 727 + (u - 950).pow(2) / 1940 {
                [13, 75, 77, 255]
            } else if v > 624 + (u + 35).pow(2) / 1530 {
                [20, 114, 103, 255]
            } else if v > 720 {
                [126, 201, 193, 255]
            } else if v > 416 + (u - 857).abs() / 2 {
                [42, 145, 129, 255]
            } else if v > ridge {
                if v < 320 + (u - 320).abs() / 2 {
                    [248, 250, 241, 255]
                } else if u > 320 {
                    [80, 161, 147, 255]
                } else {
                    [123, 183, 154, 255]
                }
            } else if v > 398 + (u - 545).abs() {
                [163, 202, 171, 255]
            } else if dx * dx + dy * dy < radius * radius {
                [248, 142, 56, 255]
            } else {
                [117 + (v / 6) as u8, 195 + (v / 24) as u8, 216, 202]
            };
            rgba.extend_from_slice(&color);
        }
    }
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&rgba).unwrap();
        writer.finish().unwrap();
    }
    Payload::picture(ImageKind::Png, bytes).unwrap()
}

pub(super) fn item(index: usize) -> Payload {
    let group = index / 10;
    let slot = index % 10;
    if slot == 9 {
        return landscape(128 + group as u32, 96);
    }
    let title = heading(group * 9 + slot);
    Payload::plain(format!(
        "{title}\n更新安排，核对资料和交付日期。\nReview the changes before distribution."
    ))
}

pub(super) fn query(cycle: usize, round: usize) -> (String, Option<usize>) {
    let n = (cycle * 137 + (round - 1) * 53) % TEXTS;
    match (cycle + 1) % 3 {
        0 => (chinese(n), Some(n)),
        1 => (english(n), Some(n)),
        _ => (format!("absent{n}"), None),
    }
}
