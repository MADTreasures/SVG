//! Bicubic (Catmull-Rom) enlargement of small images before tracing.
//!
//! Tracing works on pixel boundaries. For small images an enlarged copy gives the
//! engine more samples per shape, which yields visibly smoother outlines.

use rayon::prelude::*;

#[inline]
fn weights(t: f32) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        -0.5 * t3 + t2 - 0.5 * t,
        1.5 * t3 - 2.5 * t2 + 1.0,
        -1.5 * t3 + 2.0 * t2 + 0.5 * t,
        0.5 * t3 - 0.5 * t2,
    ]
}

/// For every destination index: the first source index (may be -1) and the tap weights.
fn taps(src: usize, dst: usize) -> Vec<(isize, [f32; 4])> {
    let ratio = src as f32 / dst as f32;
    (0..dst)
        .map(|d| {
            let s = (d as f32 + 0.5) * ratio - 0.5;
            let i = s.floor();
            (i as isize - 1, weights(s - i))
        })
        .collect()
}

/// Enlarges an RGBA8 image to `nw` x `nh` (both at least the source size).
pub fn upscale(src: &[u8], w: usize, h: usize, nw: usize, nh: usize) -> Vec<u8> {
    let tx = taps(w, nw);
    let ty = taps(h, nh);
    // horizontal pass into floats
    let mut mid = vec![0f32; h * nw * 4];
    mid.par_chunks_mut(nw * 4).enumerate().for_each(|(y, row)| {
        let s = &src[y * w * 4..(y + 1) * w * 4];
        for (x, (i0, wt)) in tx.iter().enumerate() {
            let mut acc = [0f32; 4];
            for (k, &wk) in wt.iter().enumerate() {
                let xi = (i0 + k as isize).clamp(0, w as isize - 1) as usize;
                for c in 0..4 {
                    acc[c] += wk * s[xi * 4 + c] as f32;
                }
            }
            row[x * 4..x * 4 + 4].copy_from_slice(&acc);
        }
    });
    // vertical pass
    let mut out = vec![0u8; nw * nh * 4];
    out.par_chunks_mut(nw * 4).enumerate().for_each(|(y, row)| {
        let (i0, wt) = ty[y];
        let rows: [usize; 4] = std::array::from_fn(|k| (i0 + k as isize).clamp(0, h as isize - 1) as usize * nw * 4);
        for x in 0..nw * 4 {
            let v = wt[0] * mid[rows[0] + x] + wt[1] * mid[rows[1] + x] + wt[2] * mid[rows[2] + x] + wt[3] * mid[rows[3] + x];
            row[x] = v.round().clamp(0.0, 255.0) as u8;
        }
    });
    out
}
