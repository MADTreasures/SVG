//! Color conversion: sRGB (8 bit) <-> Oklab.

use rayon::prelude::*;

/// sRGB 8-bit -> linear light lookup table.
pub fn srgb_lut() -> [f32; 256] {
    let mut lut = [0f32; 256];
    for (i, v) in lut.iter_mut().enumerate() {
        let c = i as f32 / 255.0;
        *v = if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    }
    lut
}

#[inline]
pub fn linear_to_oklab(r: f32, g: f32, b: f32) -> [f32; 3] {
    let l = 0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b;
    let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;
    let l_ = l.cbrt();
    let m_ = m.cbrt();
    let s_ = s.cbrt();
    [
        0.210_454_26 * l_ + 0.793_617_8 * m_ - 0.004_072_047 * s_,
        1.977_998_5 * l_ - 2.428_592_2 * m_ + 0.450_593_7 * s_,
        0.025_904_037 * l_ + 0.782_771_77 * m_ - 0.808_675_77 * s_,
    ]
}

#[inline]
pub fn oklab_to_linear(lab: [f32; 3]) -> [f32; 3] {
    let l_ = lab[0] + 0.396_337_78 * lab[1] + 0.215_803_76 * lab[2];
    let m_ = lab[0] - 0.105_561_346 * lab[1] - 0.063_854_17 * lab[2];
    let s_ = lab[0] - 0.089_484_18 * lab[1] - 1.291_485_5 * lab[2];
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}

#[inline]
pub fn linear_to_srgb8(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let v = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (v * 255.0 + 0.5) as u8
}

/// Working image: Oklab pixels plus the alpha channel.
pub struct LabImage {
    pub w: usize,
    pub h: usize,
    pub lab: Vec<[f32; 3]>,
    pub alpha: Vec<u8>,
    pub has_alpha: bool,
}

/// Convert an RGBA8 buffer (straight or premultiplied alpha) to Oklab.
pub fn to_lab(rgba: &[u8], w: usize, h: usize, premultiplied: bool) -> LabImage {
    let lut = srgb_lut();
    let n = w * h;
    let mut lab = vec![[0f32; 3]; n];
    let mut alpha = vec![255u8; n];
    lab.par_chunks_mut(w)
        .zip(alpha.par_chunks_mut(w))
        .zip(rgba.par_chunks(w * 4))
        .for_each(|((lrow, arow), src)| {
            for x in 0..w {
                let a = src[x * 4 + 3];
                let (mut r, mut g, mut b) = (src[x * 4], src[x * 4 + 1], src[x * 4 + 2]);
                if premultiplied && a != 255 && a != 0 {
                    let un = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
                    r = un(r);
                    g = un(g);
                    b = un(b);
                }
                arow[x] = a;
                lrow[x] = linear_to_oklab(lut[r as usize], lut[g as usize], lut[b as usize]);
            }
        });
    let has_alpha = alpha.par_iter().any(|&a| a < 128);
    LabImage { w, h, lab, alpha, has_alpha }
}

#[inline]
pub fn dist2(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    let d0 = a[0] - b[0];
    let d1 = a[1] - b[1];
    let d2 = a[2] - b[2];
    d0 * d0 + d1 * d1 + d2 * d2
}
