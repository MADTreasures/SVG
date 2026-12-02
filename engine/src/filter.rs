//! Edge-preserving noise filter (bilateral, 5x5) in Oklab.

use crate::color::LabImage;
use rayon::prelude::*;

/// `strength` in 0..1 controls the range sigma and the number of passes.
pub fn bilateral(img: &mut LabImage, strength: f32) {
    let (w, h) = (img.w, img.h);
    if w < 5 || h < 5 {
        return;
    }
    let sigma_r = 0.015 + 0.045 * strength;
    let inv2 = 1.0 / (2.0 * sigma_r * sigma_r);
    let passes = if strength > 0.66 { 2 } else { 1 };
    // spatial weights for a 5x5 window, sigma ~1.5
    let mut ws = [0f32; 25];
    for dy in -2i32..=2 {
        for dx in -2i32..=2 {
            ws[((dy + 2) * 5 + dx + 2) as usize] = (-((dx * dx + dy * dy) as f32) / (2.0 * 1.5 * 1.5)).exp();
        }
    }
    for _ in 0..passes {
        let src = img.lab.clone();
        img.lab.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, out) in row.iter_mut().enumerate() {
                let c = src[y * w + x];
                let mut acc = [0f32; 3];
                let mut wsum = 0f32;
                for dy in -2i32..=2 {
                    let yy = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                    for dx in -2i32..=2 {
                        let xx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                        let p = src[yy * w + xx];
                        let d0 = p[0] - c[0];
                        let d1 = p[1] - c[1];
                        let d2 = p[2] - c[2];
                        let r2 = (d0 * d0 + d1 * d1 + d2 * d2) * inv2;
                        if r2 > 6.0 {
                            continue;
                        }
                        // cheap exp(-r2) approximation
                        let e = 1.0 - r2 * (1.0 / 6.0);
                        let e2 = e * e;
                        let wr = e2 * e2 * e2;
                        let wgt = ws[((dy + 2) * 5 + dx + 2) as usize] * wr;
                        acc[0] += p[0] * wgt;
                        acc[1] += p[1] * wgt;
                        acc[2] += p[2] * wgt;
                        wsum += wgt;
                    }
                }
                let inv = 1.0 / wsum;
                *out = [acc[0] * inv, acc[1] * inv, acc[2] * inv];
            }
        });
    }
}
