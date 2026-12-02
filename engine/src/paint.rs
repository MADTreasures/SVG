//! Fill of every region: a flat sRGB color or a linear gradient.

use crate::segment::Mom;

#[derive(Clone, Copy, Debug)]
pub enum Paint {
    Flat([u8; 3]),
    /// Gradient from (x1, y1) to (x2, y2) in working-pixel coordinates.
    Linear { x1: f32, y1: f32, x2: f32, y2: f32, c1: [u8; 3], c2: [u8; 3] },
}

#[inline]
fn to8(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Fit paints in gamma-encoded sRGB (the space SVG interpolates gradients in).
/// Pixels on a region border are down-weighted: they are mostly anti-aliasing blends.
#[allow(clippy::too_many_arguments)]
pub fn compute_paints(rgba: &[u8], premultiplied: bool, w: usize, h: usize, labels: &[u32], count: usize, gradients: bool, grad_scale: f32) -> Vec<Paint> {
    let s = grad_scale.max(1.0) as f64;
    let cx = w as f64 * 0.5;
    let cy = h as f64 * 0.5;
    let mut mom = vec![Mom::default(); count];
    for y in 0..h {
        let v = (y as f64 + 0.5 - cy) / s;
        let row = y * w;
        for x in 0..w {
            let i = row + x;
            let l = labels[i];
            let interior = (x == 0 || labels[i - 1] == l) && (x + 1 == w || labels[i + 1] == l) && (y == 0 || labels[i - w] == l) && (y + 1 == h || labels[i + w] == l);
            let wgt = if interior { 1.0 } else { 0.08 };
            let a = rgba[i * 4 + 3];
            let mut c = [rgba[i * 4] as f64, rgba[i * 4 + 1] as f64, rgba[i * 4 + 2] as f64];
            if premultiplied && a != 0 && a != 255 {
                let f = 255.0 / a as f64;
                c = [(c[0] * f).min(255.0), (c[1] * f).min(255.0), (c[2] * f).min(255.0)];
            }
            let u = (x as f64 + 0.5 - cx) / s;
            mom[l as usize].push(u, v, [c[0] / 255.0, c[1] / 255.0, c[2] / 255.0], wgt);
        }
    }

    // direction + slope of the gradient candidates
    struct Cand {
        dir: (f64, f64),
        slope: [f64; 3],
        mean: [f64; 3],
        cu: f64,
        cv: f64,
        tmin: f64,
        tmax: f64,
    }
    let mut paints: Vec<Paint> = Vec::with_capacity(count);
    let mut cands: Vec<Option<Cand>> = Vec::with_capacity(count);
    for m in &mom {
        let (mean, gx, gy, mu, mv) = m.fit(gradients, 1.0);
        paints.push(Paint::Flat([to8(mean[0]), to8(mean[1]), to8(mean[2])]));
        if !gradients || m.n < 6.0 {
            cands.push(None);
            continue;
        }
        // principal direction of the three channel gradients
        let (mut a, mut b, mut d) = (0.0, 0.0, 0.0);
        for k in 0..3 {
            a += gx[k] * gx[k];
            b += gx[k] * gy[k];
            d += gy[k] * gy[k];
        }
        if a + d < 1e-12 {
            cands.push(None);
            continue;
        }
        let theta = 0.5 * (2.0 * b).atan2(a - d);
        let dir = (theta.cos(), theta.sin());
        let slope = [gx[0] * dir.0 + gy[0] * dir.1, gx[1] * dir.0 + gy[1] * dir.1, gx[2] * dir.0 + gy[2] * dir.1];
        cands.push(Some(Cand { dir, slope, mean, cu: mu, cv: mv, tmin: f64::MAX, tmax: f64::MIN }));
    }
    if gradients {
        // exact extent of every candidate region along its gradient direction
        for y in 0..h {
            let v = (y as f64 + 0.5 - cy) / s;
            let row = y * w;
            for x in 0..w {
                if let Some(c) = cands[labels[row + x] as usize].as_mut() {
                    let u = (x as f64 + 0.5 - cx) / s;
                    let t = (u - c.cu) * c.dir.0 + (v - c.cv) * c.dir.1;
                    if t < c.tmin {
                        c.tmin = t;
                    }
                    if t > c.tmax {
                        c.tmax = t;
                    }
                }
            }
        }
        for (i, c) in cands.iter().enumerate() {
            let Some(c) = c else { continue };
            if c.tmax <= c.tmin {
                continue;
            }
            // half a pixel of margin so the stops sit on the region's outer edge
            let pad = 0.5 / s;
            let (t0, t1) = (c.tmin - pad, c.tmax + pad);
            let c1 = [c.mean[0] + c.slope[0] * t0, c.mean[1] + c.slope[1] * t0, c.mean[2] + c.slope[2] * t0];
            let c2 = [c.mean[0] + c.slope[0] * t1, c.mean[1] + c.slope[1] * t1, c.mean[2] + c.slope[2] * t1];
            let span = (0..3).map(|k| (c2[k] - c1[k]).abs()).fold(0.0, f64::max);
            if span < 3.0 / 255.0 {
                continue;
            }
            let px = |t: f64| -> (f32, f32) { (((c.cu + c.dir.0 * t) * s + cx) as f32, ((c.cv + c.dir.1 * t) * s + cy) as f32) };
            let (x1, y1) = px(t0);
            let (x2, y2) = px(t1);
            paints[i] = Paint::Linear { x1, y1, x2, y2, c1: [to8(c1[0]), to8(c1[1]), to8(c1[2])], c2: [to8(c2[0]), to8(c2[1]), to8(c2[2])] };
        }
    }
    paints
}
