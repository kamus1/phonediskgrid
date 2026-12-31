//! The colour of each app: the main one of its icon, or one made from its name.

use std::collections::HashMap;

use eframe::egui::Color32;

/// Name of an app -> the main colour of its icon.
pub type Colors = HashMap<String, [u8; 3]>;

/// One colour, adjusted to be seen and written on in each theme.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tint {
    pub light: Color32,
    pub dark: Color32,
}

impl Tint {
    pub fn new(rgb: [u8; 3]) -> Self {
        let Lch { l, c, h } = Lch::from_rgb(rgb);
        let fit = |low: f32, high: f32| {
            if c < GREY {
                // Black and white icons: a bluish grey, apart from the plain greys of iOS.
                return Lch::new(l.clamp(low, high - 0.12), 0.035, 4.5).to_color();
            }
            Lch::new(l.clamp(low, high), c.clamp(0.09, 0.19), h).to_color()
        };
        Self {
            light: fit(0.56, 0.8),
            dark: fit(0.52, 0.76),
        }
    }

    /// Always the same for the same name.
    pub fn of_name(name: &str) -> Self {
        let mix = |n: u32, b: u8| (n ^ u32::from(b)).wrapping_mul(16_777_619);
        let n = name.bytes().fold(2_166_136_261, mix);
        let (l, c, h) = WHEEL[(n >> 8) as usize % WHEEL.len()];
        Self::new(Lch::new(l, c, f32::to_radians(h)).to_rgb())
    }
}

/// Colours for the apps without icon: lightness, strength and hue. Yellow and orange only look clean when
/// they are lighter, and blue and violet when they are darker.
const WHEEL: [(f32, f32, f32); 12] = [
    (0.64, 0.19, 24.0),
    (0.71, 0.17, 48.0),
    (0.79, 0.15, 78.0),
    (0.76, 0.17, 128.0),
    (0.70, 0.16, 150.0),
    (0.71, 0.12, 182.0),
    (0.70, 0.13, 222.0),
    (0.62, 0.17, 256.0),
    (0.60, 0.18, 280.0),
    (0.60, 0.19, 304.0),
    (0.64, 0.19, 334.0),
    (0.65, 0.19, 4.0),
];

/// Below this, a colour looks grey.
const GREY: f32 = 0.045;
const HUES: usize = 24;

/// The main colour of an icon, from its pixels in RGBA. A white background with a green drawing is green.
pub fn main_color(rgba: &[u8]) -> Option<[u8; 3]> {
    #[derive(Clone, Copy, Default)]
    struct Sum {
        weight: f32,
        l: f32,
        a: f32,
        b: f32,
    }
    let mut hues = [Sum::default(); HUES];
    let (mut all, mut colored, mut light) = (0.0, 0.0, 0.0);
    for pixel in rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 127) {
        let Lch { l, c, h } = Lch::from_rgb([pixel[0], pixel[1], pixel[2]]);
        all += 1.0;
        light += l;
        if c < GREY {
            continue;
        }
        colored += 1.0;
        let hue = (h / std::f32::consts::TAU * HUES as f32) as usize % HUES;
        let sum = &mut hues[hue];
        sum.weight += c;
        sum.l += c * l;
        sum.a += c * c * h.cos();
        sum.b += c * c * h.sin();
    }
    if all == 0.0 {
        return None;
    }
    if colored < all * 0.04 {
        return Some(Lch::new(light / all, 0.0, 0.0).to_rgb());
    }
    // Next to each other they look the same: a gradient should not lose against a flat colour.
    let near = |i: usize| [hues[(i + HUES - 1) % HUES], hues[i], hues[(i + 1) % HUES]];
    let weight = |i: &usize| near(*i).iter().map(|s| s.weight).sum::<f32>();
    let best = (0..HUES).max_by(|a, b| weight(a).total_cmp(&weight(b)))?;
    let total = near(best).iter().fold(Sum::default(), |t, s| Sum {
        weight: t.weight + s.weight,
        l: t.l + s.l,
        a: t.a + s.a,
        b: t.b + s.b,
    });
    let (a, b) = (total.a / total.weight, total.b / total.weight);
    Some(Lch::new(total.l / total.weight, a.hypot(b), b.atan2(a)).to_rgb())
}

/// Lightness, strength and hue as the eye sees them (OKLCH). The hue goes from 0 to a full turn.
struct Lch {
    l: f32,
    c: f32,
    h: f32,
}

impl Lch {
    fn new(l: f32, c: f32, h: f32) -> Self {
        let h = h.rem_euclid(std::f32::consts::TAU);
        Self { l, c, h }
    }

    fn from_rgb(rgb: [u8; 3]) -> Self {
        let [r, g, b] = rgb.map(|v| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
        let c = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
        let light = 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s;
        Self::new(light, a.hypot(c), c.atan2(a))
    }

    fn to_linear(&self, c: f32) -> [f32; 3] {
        let (a, b) = (c * self.h.cos(), c * self.h.sin());
        let l = (self.l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
        let m = (self.l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
        let s = (self.l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
        [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ]
    }

    /// If the screen cannot show it, the closest one with the same lightness and hue.
    fn to_rgb(&self) -> [u8; 3] {
        let fits = |rgb: &[f32; 3]| rgb.iter().all(|v| (-0.001..=1.001).contains(v));
        let mut c = self.c;
        let mut rgb = self.to_linear(c);
        while !fits(&rgb) && c > 0.0 {
            c = (c - 0.004).max(0.0);
            rgb = self.to_linear(c);
        }
        rgb.map(|v| {
            let v = v.clamp(0.0, 1.0);
            let v = if v <= 0.003_130_8 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
            (v * 255.0).round() as u8
        })
    }

    fn to_color(&self) -> Color32 {
        let [r, g, b] = self.to_rgb();
        Color32::from_rgb(r, g, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Palette;

    fn icon(parts: &[([u8; 3], usize)]) -> Vec<u8> {
        let pixels = parts
            .iter()
            .flat_map(|&([r, g, b], n)| std::iter::repeat_n([r, g, b, 255], n));
        pixels.flatten().collect()
    }

    fn near(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 6)
    }

    #[test]
    fn the_main_colour_is_the_one_of_the_drawing() {
        let (white, green, red) = ([255; 3], [37, 211, 102], [230, 40, 40]);
        assert!(near(main_color(&icon(&[(green, 80)])).unwrap(), green));
        let drawing = icon(&[(white, 80), (green, 15), (red, 5)]);
        assert!(near(main_color(&drawing).unwrap(), green));
        // A few coloured dots do not change a black icon.
        let black = main_color(&icon(&[([0; 3], 98), (red, 2)])).unwrap();
        assert!(near(black, [0; 3]));
        // What cannot be seen does not count.
        assert_eq!(main_color(&[255, 0, 0, 0]), None);
    }

    #[test]
    fn text_can_be_read_on_every_colour() {
        let bright = |c: Color32| {
            let part = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(c.r()) + 0.7152 * part(c.g()) + 0.0722 * part(c.b())
        };
        let steps = [0, 51, 102, 153, 204, 255];
        for r in steps {
            for g in steps {
                for b in steps {
                    let tint = Tint::new([r, g, b]);
                    for back in [tint.light, tint.dark] {
                        let (x, y) = (bright(back), bright(Palette::ink_on(back)));
                        let contrast = (x.max(y) + 0.05) / (x.min(y) + 0.05);
                        assert!(contrast >= 4.5, "{r} {g} {b}: {contrast}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_name_always_gives_the_same_colour() {
        assert_eq!(Tint::of_name("Maps"), Tint::of_name("Maps"));
        let names = ["Maps", "Bank", "Game", "Mail", "Music", "Notes"];
        let mut colors: Vec<_> = names.iter().map(|n| Tint::of_name(n).light).collect();
        colors.sort_by_key(|c| c.to_array());
        colors.dedup();
        assert!(colors.len() > 3);
    }
}
