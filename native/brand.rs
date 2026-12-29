//! The Cliploom mark is rendered at the destination size. The two sheets
//! deliberately use different contours so they remain distinct at 16 px.
const BG_TOP: [f32; 3] = [10., 138., 116.];
const BG_BOTTOM: [f32; 3] = [0., 79., 74.];

fn inside(x: f32, y: f32, area: [f32; 4], r: f32) -> bool {
    let [left, top, right, bottom] = area;
    let dx = (left + r - x).max(x - right + r).max(0.);
    let dy = (top + r - y).max(y - bottom + r).max(0.);
    dx * dx + dy * dy <= r * r
}

fn sample(x: f32, y: f32) -> Option<[f32; 3]> {
    if !inside(x, y, [0., 0., 64., 64.], 15.) {
        return None;
    }
    let t = (y * 0.85 + x * 0.15) / 64.;
    let bg = std::array::from_fn(|i| BG_TOP[i] * (1. - t) + BG_BOTTOM[i] * t);
    // Back page tilts slightly out of a tidy stack.
    let dx = x - 28.;
    let dy = y - 29.;
    let a = dx * 0.9703 - dy * 0.2419 + 28.;
    let b = dx * 0.2419 + dy * 0.9703 + 29.;
    let mut color = bg;
    if inside(a, b, [12., 10., 43., 47.], 6.5) {
        color = [160., 235., 214.]
    }
    if inside(a, b, [16., 14., 39., 43.], 3.) {
        color = bg
    }
    if inside(x, y, [20., 17., 55., 56.], 7.) {
        color = [0., 89., 80.]
    }
    if inside(x, y, [22., 18., 53., 54.], 5.5) {
        color = [248., 255., 252.]
    }
    for (line, l) in [(32., 46.), (39., 41.)] {
        if inside(x, y, [29., line, l, line + 3.7], 1.85) {
            color = [6., 111., 96.]
        }
    }
    if inside(x, y, [30., 14., 45., 23.], 2.8) {
        color = [255., 185., 104.]
    }
    Some(color)
}

/// Unpremultiplied antialiased RGBA for the desktop window and package tools.
pub fn rgba(size: u32, padded: bool) -> Vec<u8> {
    assert!((16..=1024).contains(&size));
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    let factor = if padded { 0.81 } else { 1.0 };
    let unit = 64. / (size as f32 * factor);
    let offset = 32. - 32. / factor;
    for j in 0..size {
        for i in 0..size {
            let mut sum = [0.; 3];
            let mut n = 0;
            for sy in 0..4 {
                let y = offset + (j as f32 + (sy as f32 + 0.5) / 4.) * unit;
                for sx in 0..4 {
                    let x = offset + (i as f32 + (sx as f32 + 0.5) / 4.) * unit;
                    if let Some(rgb) = sample(x, y) {
                        n += 1;
                        for k in 0..3 {
                            sum[k] += rgb[k]
                        }
                    }
                }
            }
            pixels.extend(sum.map(|c| (c / (n.max(1) as f32)).round() as u8));
            pixels.push(((n * 255 + 8) / 16) as u8);
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    #[test]
    fn marker_is_transparent_only_outside_the_badge() {
        for n in [16u32, 32, 64] {
            let img = super::rgba(n, false);
            assert_eq!(img.len(), (n * n * 4) as usize);
            assert_eq!(img[3], 0);
            assert_eq!(img[((n * n / 2 + n / 2) * 4 + 3) as usize], 255);
        }
    }
}
