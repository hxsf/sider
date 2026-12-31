//! Derive an accent from a small, straight-alpha sRGB application icon.
//! Fixed histograms keep the work linear in the pixel count, with no heap
//! allocation and no dependence on an application's identity.
use cpui::Color;

#[derive(Default, Clone, Copy)]
struct Bin {
    mass: f64,
    sum: [f64; 3],
}

impl Bin {
    fn add(&mut self, rgb: [f64; 3], weight: f64) {
        self.mass += weight;
        for (sum, channel) in self.sum.iter_mut().zip(rgb) {
            *sum += channel * weight;
        }
    }

    fn color(self, neutral: bool) -> Color {
        let [r, g, b] = self.sum.map(|v| v / self.mass);
        // Keep a white glyph visible on a white card, without replacing
        // cool/warm grays or turning a black terminal badge into silver.
        let level = (r + 2. * g + b) / 4.;
        let shift = if neutral {
            level.clamp(26., 182.) - level
        } else {
            0.
        };
        let channel = |v: f64| ((v + shift) / 255.).clamp(0., 1.) as f32;
        Color {
            r: channel(r),
            g: channel(g),
            b: channel(b),
            a: 1.,
        }
    }
}

// 24 hue buckets. The two neighbors receive three quarters of a vote, so shades,
// gradients and colors on either side of red's wrap share support.
fn bucket([r, g, b]: [f64; 3], hi: f64, span: f64) -> usize {
    let sector = if hi == r {
        (g - b) / span
    } else if hi == g {
        2. + (b - r) / span
    } else {
        4. + (r - g) / span
    };
    ((sector * 4.).round() as i32).rem_euclid(24) as usize
}

pub(super) fn dominant(rgba: &[u8]) -> Color {
    let mut hues = [Bin::default(); 24];
    let mut tones = [Bin::default(); 16];
    let (mut visible, mut colorful, mut gray) = (0., 0., 0.);
    for pixel in rgba.as_chunks::<4>().0 {
        if pixel[3] < 64 {
            continue;
        }
        // Suppress the translucent black shadow around many app icons and
        // edge colors produced by antialiasing or unpremultiplication.
        let weight = f64::from(pixel[3]).powi(3);
        let rgb = [pixel[0], pixel[1], pixel[2]].map(f64::from);
        let [r, g, b] = rgb;
        let hi = r.max(g).max(b);
        let span = hi - r.min(g).min(b);
        visible += weight;
        if span >= 26. {
            let hue = bucket(rgb, hi, span);
            // A lightly colored paper background should not drown a small
            // saturated mark. Once color is strong, choose by coverage.
            let vote = weight * (span / 160.).min(1.).powi(2);
            colorful += vote;
            hues[hue].add(rgb, vote);
            hues[(hue + 1) % 24].add(rgb, vote * 0.75);
            hues[(hue + 23) % 24].add(rgb, vote * 0.75);
        } else {
            // A near-white canvas is often larger than the artwork. Give
            // it less weight than contrasting ink, but retain it if alone.
            let level = (r + 2. * g + b) / 4.;
            let vote = weight * (1. - 0.93 * ((level - 180.) / 60.).clamp(0., 1.));
            gray += vote;
            tones[level as usize / 16].add(rgb, vote);
        }
    }
    if visible == 0. {
        return Color::hex(0x71777a);
    }
    // A small, clear accent on a white icon can carry its identity. Don't
    // let a stray bright pixel override an otherwise monochrome glyph.
    let neutral = colorful < visible * 0.007 || colorful < gray * 0.04;
    let bins = if neutral { &tones[..] } else { &hues[..] };
    let best = bins
        .iter()
        .max_by(|a, b| a.mass.total_cmp(&b.mass))
        .unwrap();
    best.color(neutral)
}

/// Tint an existing surface without changing its coverage.
pub(super) fn tint(base: Color, accent: Color, strength: f32) -> Color {
    if !strength.is_finite() {
        return base;
    }
    base.mix(accent.alpha(base.a), strength.clamp(0., 1.) * accent.a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_foreground_beats_transparency_shadow_and_paper() {
        let pixels = [
            [255, 20, 20, 0].repeat(1600),
            [0, 0, 0, 70].repeat(600),
            [255; 4].repeat(1800),
            [18, 88, 226, 255].repeat(96),
        ]
        .concat();
        assert_eq!(dominant(&pixels), Color::hex(0x1258e2));
        assert_eq!(dominant(&[]), dominant(&[45, 90, 255, 0]));
        assert_eq!(dominant(&[18, 88, 226, 64]), Color::hex(0x1258e2));
        let pastel = [
            [222, 240, 255, 255].repeat(3800),
            [226, 92, 18, 255].repeat(296),
        ]
        .concat();
        assert_eq!(dominant(&pastel), Color::hex(0xe25c12));
    }

    #[test]
    fn distinct_hues_do_not_average_to_mud_or_split_across_red() {
        let mut bands = [
            [255; 4].repeat(1800),
            [229, 14, 46, 255].repeat(660),
            [229, 46, 14, 255].repeat(660),
            [18, 88, 226, 255].repeat(900),
        ];
        let c = dominant(&bands.concat());
        assert!(c.r > 0.85 && c.g < 0.2 && c.b < 0.2);
        bands.reverse();
        assert_eq!(c, dominant(&bands.concat()));
    }

    #[test]
    fn white_prompt_and_small_noise_do_not_erase_a_dark_terminal() {
        let dark = [29, 33, 38, 255].repeat(3000);
        let white = [255; 4];
        let terminal = dominant(&[dark, white.repeat(480), [18, 88, 226, 255].repeat(2)].concat());
        let pale = dominant(&white);
        let ink = dominant(&[white.repeat(3200), [104, 104, 104, 255].repeat(600)].concat());
        assert!(terminal.r < 0.2 && terminal.b > terminal.r);
        assert!(terminal.b < ink.b && ink.b < pale.b && pale.b < 0.8);
        assert_eq!(ink.r, ink.b);
    }

    #[test]
    fn tint_changes_only_the_surface_color_and_respects_endpoints() {
        let base = Color::hex(0xffffff).alpha(0.75);
        let accent = Color::hex(0xff0000);
        assert_eq!(tint(base, accent, -1.), base);
        assert_eq!(tint(base, accent, 2.), accent.alpha(base.a));
        assert_eq!(
            tint(base, accent, 0.25),
            Color {
                r: 1.,
                g: 0.75,
                b: 0.75,
                a: 0.75
            }
        );
        assert_eq!(tint(base, accent.alpha(0.), 0.5), base);
    }
}
