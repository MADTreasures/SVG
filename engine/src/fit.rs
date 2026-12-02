//! Boundary geometry: sub-pixel edge localisation, corner detection and cubic
//! Bezier fitting (Schneider's algorithm) of the shared boundary chains.

use crate::color::LabImage;
use crate::segment::{KeyMap, RegionModel};
use crate::topo::{unpack, Topo, OUTSIDE};
use rayon::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

impl Pt {
    #[inline]
    pub fn new(x: f32, y: f32) -> Pt {
        Pt { x, y }
    }
    #[inline]
    fn sub(self, o: Pt) -> Pt {
        Pt::new(self.x - o.x, self.y - o.y)
    }
    #[inline]
    fn add(self, o: Pt) -> Pt {
        Pt::new(self.x + o.x, self.y + o.y)
    }
    #[inline]
    fn mul(self, s: f32) -> Pt {
        Pt::new(self.x * s, self.y * s)
    }
    #[inline]
    fn dot(self, o: Pt) -> f32 {
        self.x * o.x + self.y * o.y
    }
    #[inline]
    fn cross(self, o: Pt) -> f32 {
        self.x * o.y - self.y * o.x
    }
    #[inline]
    fn len(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
    #[inline]
    fn norm(self) -> Pt {
        let l = self.len();
        if l > 1e-9 {
            self.mul(1.0 / l)
        } else {
            Pt::new(0.0, 0.0)
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Seg {
    Line(Pt),
    Cubic(Pt, Pt, Pt),
}

#[derive(Clone, Debug, Default)]
pub struct ChainGeom {
    pub start: Pt,
    pub segs: Vec<Seg>,
}

#[derive(Clone, Debug)]
pub struct FitParams {
    /// Maximum deviation (px) of a fitted curve from the traced boundary.
    pub tol: f32,
    /// Maximum deviation (px) for replacing a run by a straight line.
    pub line_tol: f32,
    /// Turning angle (degrees) above which a point is treated as a corner.
    pub corner_deg: f32,
    /// Use anti-aliasing information to place boundaries with sub-pixel accuracy.
    pub subpixel: bool,
    /// Strength of the polyline pre-smoothing (0 = off).
    pub smooth: f32,
    /// Rounded corners are restored to a sharp point when that point lies within
    /// this distance (px) of the traced outline.
    pub corner_radius: f32,
    /// Enable corner detection at all.
    pub corners: bool,
    /// Number of smoothing passes.
    pub smooth_passes: u32,
}

/// Sub-pixel offset of the boundary across one unit edge.
/// `p` is the pixel on the low side (above / left), `q` on the high side.
#[inline]
fn edge_offset(img: &LabImage, regions: &[RegionModel], labels: &[u32], p: (i32, i32), q: (i32, i32), mid: (f32, f32)) -> f32 {
    let (w, h) = (img.w as i32, img.h as i32);
    if p.0 < 0 || p.1 < 0 || q.0 >= w || q.1 >= h {
        return 0.0;
    }
    let ip = (p.1 * w + p.0) as usize;
    let iq = (q.1 * w + q.0) as usize;
    let ra = &regions[labels[ip] as usize];
    let rb = &regions[labels[iq] as usize];
    let off;
    if ra.transparent || rb.transparent {
        if ra.transparent && rb.transparent {
            return 0.0;
        }
        let ap = img.alpha[ip] as f32 / 255.0;
        let aq = img.alpha[iq] as f32 / 255.0;
        off = if ra.transparent { 1.0 - ap - aq } else { ap + aq - 1.0 };
    } else {
        let ca = ra.at(mid.0, mid.1);
        let cb = rb.at(mid.0, mid.1);
        let ax = [cb[0] - ca[0], cb[1] - ca[1], cb[2] - ca[2]];
        let ax2 = ax[0] * ax[0] + ax[1] * ax[1] + ax[2] * ax[2];
        let contrast = ax2.sqrt();
        let fade = ((contrast - 0.012) / 0.03).clamp(0.0, 1.0);
        if fade <= 0.0 {
            return 0.0;
        }
        let cov = |c: &[f32; 3]| -> f32 { (((c[0] - ca[0]) * ax[0] + (c[1] - ca[1]) * ax[1] + (c[2] - ca[2]) * ax[2]) / ax2).clamp(0.0, 1.0) };
        off = (1.0 - cov(&img.lab[ip]) - cov(&img.lab[iq])) * fade;
    }
    off.clamp(-0.47, 0.47)
}

/// Sample points of a chain: one per unit edge, displaced across the edge.
fn chain_samples(topo: &Topo, c: usize, img: &LabImage, regions: &[RegionModel], labels: &[u32], subpixel: bool) -> Vec<Pt> {
    let ch = &topo.chains[c];
    let vs = &topo.verts[ch.start as usize..(ch.start + ch.len) as usize];
    let mut out = Vec::with_capacity(vs.len());
    for k in 0..vs.len() - 1 {
        let (x0, y0) = unpack(vs[k]);
        let (x1, y1) = unpack(vs[k + 1]);
        if y0 == y1 {
            // horizontal edge between pixel above and below
            let x = x0.min(x1);
            let mid = (x as f32 + 0.5, y0 as f32);
            let off = if subpixel { edge_offset(img, regions, labels, (x, y0 - 1), (x, y0), mid) } else { 0.0 };
            out.push(Pt::new(mid.0, mid.1 + off));
        } else {
            let y = y0.min(y1);
            let mid = (x0 as f32, y as f32 + 0.5);
            let off = if subpixel { edge_offset(img, regions, labels, (x0 - 1, y), (x0, y), mid) } else { 0.0 };
            out.push(Pt::new(mid.0 + off, mid.1));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Schneider curve fitting

#[inline]
fn bez(b: &[Pt; 4], t: f32) -> Pt {
    let mt = 1.0 - t;
    let a = mt * mt * mt;
    let bb = 3.0 * mt * mt * t;
    let c = 3.0 * mt * t * t;
    let d = t * t * t;
    Pt::new(a * b[0].x + bb * b[1].x + c * b[2].x + d * b[3].x, a * b[0].y + bb * b[1].y + c * b[2].y + d * b[3].y)
}

fn chord_params(d: &[Pt]) -> Vec<f32> {
    let mut u = vec![0f32; d.len()];
    for i in 1..d.len() {
        u[i] = u[i - 1] + d[i].sub(d[i - 1]).len();
    }
    let total = u[d.len() - 1];
    if total > 0.0 {
        for v in u.iter_mut() {
            *v /= total;
        }
    }
    u
}

fn generate_bezier(d: &[Pt], u: &[f32], t1: Pt, t2: Pt) -> [Pt; 4] {
    let n = d.len();
    let p0 = d[0];
    let p3 = d[n - 1];
    let (mut c00, mut c01, mut c11, mut x0, mut x1) = (0f64, 0f64, 0f64, 0f64, 0f64);
    for i in 0..n {
        let t = u[i];
        let mt = 1.0 - t;
        let b0 = mt * mt * mt;
        let b1 = 3.0 * mt * mt * t;
        let b2 = 3.0 * mt * t * t;
        let b3 = t * t * t;
        let a0 = t1.mul(b1);
        let a1 = t2.mul(b2);
        c00 += a0.dot(a0) as f64;
        c01 += a0.dot(a1) as f64;
        c11 += a1.dot(a1) as f64;
        let tmp = d[i].sub(p0.mul(b0 + b1)).sub(p3.mul(b2 + b3));
        x0 += a0.dot(tmp) as f64;
        x1 += a1.dot(tmp) as f64;
    }
    let det = c00 * c11 - c01 * c01;
    let (mut al, mut ar);
    if det.abs() > 1e-9 {
        al = ((x0 * c11 - x1 * c01) / det) as f32;
        ar = ((c00 * x1 - c01 * x0) / det) as f32;
    } else {
        let c0 = c00 + c01;
        let c1 = c01 + c11;
        if c0.abs() > 1e-9 {
            al = (x0 / c0) as f32;
        } else if c1.abs() > 1e-9 {
            al = (x1 / c1) as f32;
        } else {
            al = 0.0;
        }
        ar = al;
    }
    let seg = p3.sub(p0).len();
    let eps = 1e-4 * seg;
    if al < eps || ar < eps {
        al = seg / 3.0;
        ar = al;
    } else {
        let line = p3.sub(p0);
        let h1 = t1.mul(al);
        let h2 = t2.mul(ar);
        if h1.dot(line) - h2.dot(line) > seg * seg {
            al = seg / 3.0;
            ar = al;
        }
    }
    [p0, p0.add(t1.mul(al)), p3.add(t2.mul(ar)), p3]
}

fn max_error(d: &[Pt], b: &[Pt; 4], u: &[f32]) -> (f32, usize) {
    let mut best = 0f32;
    let mut split = d.len() / 2;
    for i in 1..d.len() - 1 {
        let p = bez(b, u[i]);
        let v = p.sub(d[i]);
        let e = v.dot(v);
        if e >= best {
            best = e;
            split = i;
        }
    }
    (best, split)
}

fn reparameterize(d: &[Pt], u: &mut [f32], b: &[Pt; 4]) -> bool {
    // derivative control points
    let q1 = [b[1].sub(b[0]).mul(3.0), b[2].sub(b[1]).mul(3.0), b[3].sub(b[2]).mul(3.0)];
    let q2 = [q1[1].sub(q1[0]).mul(2.0), q1[2].sub(q1[1]).mul(2.0)];
    for i in 0..d.len() {
        let t = u[i];
        let mt = 1.0 - t;
        let p = bez(b, t);
        let d1 = Pt::new(
            mt * mt * q1[0].x + 2.0 * mt * t * q1[1].x + t * t * q1[2].x,
            mt * mt * q1[0].y + 2.0 * mt * t * q1[1].y + t * t * q1[2].y,
        );
        let d2 = Pt::new(mt * q2[0].x + t * q2[1].x, mt * q2[0].y + t * q2[1].y);
        let diff = p.sub(d[i]);
        let num = diff.dot(d1);
        let den = d1.dot(d1) + diff.dot(d2);
        if den.abs() > 1e-9 {
            u[i] = t - num / den;
        }
    }
    // parameters must stay ordered
    for i in 1..d.len() {
        if u[i] <= u[i - 1] {
            return false;
        }
    }
    u[0] >= -1e-3 && u[d.len() - 1] <= 1.0 + 1e-3
}

fn max_chord_dist(d: &[Pt]) -> f32 {
    let a = d[0];
    let b = d[d.len() - 1];
    let ab = b.sub(a);
    let l = ab.len();
    let mut m = 0f32;
    if l < 1e-6 {
        for p in d {
            m = m.max(p.sub(a).len());
        }
        return m;
    }
    for p in &d[1..d.len() - 1] {
        let ap = p.sub(a);
        let t = ap.dot(ab) / (l * l);
        let dist = if t < 0.0 {
            ap.len()
        } else if t > 1.0 {
            p.sub(b).len()
        } else {
            (ap.cross(ab) / l).abs()
        };
        m = m.max(dist);
    }
    m
}

fn fit_cubic(d: &[Pt], t1: Pt, t2: Pt, p: &FitParams, out: &mut Vec<Seg>, depth: u32) {
    let n = d.len();
    let last = d[n - 1];
    if n < 2 {
        return;
    }
    let chord = last.sub(d[0]);
    let clen = chord.len();
    if n == 2 {
        let cdir = chord.norm();
        if clen < 1e-4 || (t1.dot(cdir) > 0.985 && t2.dot(cdir) < -0.985) {
            out.push(Seg::Line(last));
        } else {
            let dist = clen / 3.0;
            out.push(Seg::Cubic(d[0].add(t1.mul(dist)), last.add(t2.mul(dist)), last));
        }
        return;
    }
    if max_chord_dist(d) <= p.line_tol {
        let cdir = chord.norm();
        // keep tangent continuity where the neighbours ask for a clearly different direction
        if clen < 1e-4 || (t1.dot(cdir) > 0.94 && t2.dot(cdir) < -0.94) || n <= 3 && clen < 1.5 {
            out.push(Seg::Line(last));
            return;
        }
    }
    let err2 = p.tol * p.tol;
    let mut u = chord_params(d);
    let mut b = generate_bezier(d, &u, t1, t2);
    let (mut e, mut split) = max_error(d, &b, &u);
    if e < err2 {
        out.push(Seg::Cubic(b[1], b[2], b[3]));
        return;
    }
    if e < err2 * 16.0 {
        for _ in 0..4 {
            if !reparameterize(d, &mut u, &b) {
                break;
            }
            b = generate_bezier(d, &u, t1, t2);
            let (e2, s2) = max_error(d, &b, &u);
            e = e2;
            split = s2;
            if e < err2 {
                out.push(Seg::Cubic(b[1], b[2], b[3]));
                return;
            }
        }
    }
    if depth > 48 || n <= 3 {
        out.push(Seg::Cubic(b[1], b[2], b[3]));
        return;
    }
    let split = split.clamp(1, n - 2);
    let lo = split.saturating_sub(2);
    let hi = (split + 2).min(n - 1);
    let mut tc = d[lo].sub(d[hi]).norm();
    if tc.len() < 0.5 {
        tc = d[split - 1].sub(d[split + 1]).norm();
    }
    fit_cubic(&d[..=split], t1, tc, p, out, depth + 1);
    fit_cubic(&d[split..], tc.mul(-1.0), t2, p, out, depth + 1);
}

/// One-sided tangent at the first point of `d`, pointing into the run.
fn end_tangent(d: &[Pt]) -> Pt {
    let n = d.len();
    let k = (n - 1).min(3);
    let mut acc = Pt::new(0.0, 0.0);
    for j in 1..=k {
        acc = acc.add(d[j].sub(d[0]).norm().mul(j as f32));
    }
    let t = acc.norm();
    if t.len() < 0.5 {
        d[n - 1].sub(d[0]).norm()
    } else {
        t
    }
}

fn end_tangent_rev(d: &[Pt]) -> Pt {
    let n = d.len();
    let k = (n - 1).min(3);
    let mut acc = Pt::new(0.0, 0.0);
    for j in 1..=k {
        acc = acc.add(d[n - 1 - j].sub(d[n - 1]).norm().mul(j as f32));
    }
    let t = acc.norm();
    if t.len() < 0.5 {
        d[0].sub(d[n - 1]).norm()
    } else {
        t
    }
}

/// Turning angle (radians) at index i of an open polyline.
fn turning(pts: &[Pt], i: usize, k: usize) -> f32 {
    let n = pts.len();
    let ka = k.min(i);
    let kb = k.min(n - 1 - i);
    if ka == 0 || kb == 0 {
        return 0.0;
    }
    let a = pts[i].sub(pts[i - ka]);
    let b = pts[i + kb].sub(pts[i]);
    let la = a.len();
    let lb = b.len();
    if la < 1e-6 || lb < 1e-6 {
        return 0.0;
    }
    (a.dot(b) / (la * lb)).clamp(-1.0, 1.0).acos()
}

#[inline]
fn angle_between(a: Pt, b: Pt) -> f32 {
    let la = a.len();
    let lb = b.len();
    if la < 1e-6 || lb < 1e-6 {
        return 0.0;
    }
    (a.dot(b) / (la * lb)).clamp(-1.0, 1.0).acos()
}

/// A run of samples counts as straight when it stays close to its chord and
/// does not bend between its two halves.
fn run_is_straight(d: &[Pt]) -> bool {
    if d.len() < 2 {
        return false;
    }
    if d.len() >= 3 && max_chord_dist(d) > 0.28 {
        return false;
    }
    if d.len() >= 4 {
        let m = d.len() / 2;
        if angle_between(d[m].sub(d[0]), d[d.len() - 1].sub(d[m])) > 0.26 {
            return false;
        }
    }
    true
}

/// Tests whether sample `i` is the apex of a corner whose turn is concentrated
/// within `z` samples, with straight runs of up to `r` samples on both sides.
/// Returns the turning angle and the intersection of the two side lines.
fn corner_at(pts: &[Pt], i: usize, z: usize, r: usize, rmax: f32) -> Option<(f32, Pt)> {
    let n = pts.len();
    if i < z + 1 || i + z + 1 >= n {
        return None;
    }
    let a_hi = i - z;
    let a_lo = a_hi.saturating_sub(r);
    let b_lo = i + z;
    let b_hi = (b_lo + r).min(n - 1);
    let da = pts[a_hi].sub(pts[a_lo]);
    let db = pts[b_hi].sub(pts[b_lo]);
    if da.len() < 0.9 || db.len() < 0.9 {
        return None;
    }
    let ang = angle_between(da, db);
    if !run_is_straight(&pts[a_lo..=a_hi]) || !run_is_straight(&pts[b_lo..=b_hi]) {
        return None;
    }
    let den = da.cross(db);
    if den.abs() < 1e-4 * da.len() * db.len() {
        return None;
    }
    // intersection of line A (through a_lo, direction da) with line B
    let sa = pts[b_lo].sub(pts[a_lo]).cross(db) / den;
    let x = pts[a_lo].add(da.mul(sa));
    let sb = x.sub(pts[b_lo]).dot(db) / db.dot(db);
    // the corner must lie beyond the end of run A and before the start of run B
    if sa < 1.0 - 1e-3 || sb > 1e-3 {
        return None;
    }
    if x.sub(pts[i]).len() > rmax {
        return None;
    }
    Some((ang, x))
}

/// Detects corners and rebuilds them as sharp points. Returns the new point list
/// and the indices of the corner points inside it.
fn sharpen_corners(pts: &[Pt], thr: f32, rmax: f32) -> (Vec<Pt>, Vec<usize>) {
    let n = pts.len();
    if n < 5 {
        return (pts.to_vec(), Vec::new());
    }
    // candidates: (index, zone, corner point, distance apex -> corner)
    let mut cands: Vec<(usize, usize, Pt, f32)> = Vec::new();
    for i in 1..n - 1 {
        for (z, r, lim) in [(1usize, 3usize, rmax.min(1.0)), (2, 4, rmax), (3, 5, rmax)] {
            if z == 3 && rmax < 2.0 {
                continue;
            }
            if let Some((ang, x)) = corner_at(pts, i, z, r, lim) {
                if ang >= thr {
                    cands.push((i, z, x, x.sub(pts[i]).len()));
                    break;
                }
            }
        }
    }
    // keep the best candidate of every cluster
    let mut chosen: Vec<(usize, usize, Pt)> = Vec::new();
    let mut k = 0;
    while k < cands.len() {
        let mut best = k;
        let mut j = k + 1;
        while j < cands.len() && cands[j].0 <= cands[j - 1].0 + 2 {
            if cands[j].3 < cands[best].3 {
                best = j;
            }
            j += 1;
        }
        let (i, z, x, _) = cands[best];
        // zones of neighbouring corners must not overlap
        if chosen.last().map_or(true, |&(pi, pz, _)| pi + pz <= i - z) {
            chosen.push((i, z, x));
        }
        k = j;
    }
    let mut out: Vec<Pt> = Vec::with_capacity(n);
    let mut corners: Vec<usize> = Vec::with_capacity(chosen.len());
    let mut ci = 0;
    let mut i = 0;
    while i < n {
        if ci < chosen.len() && i + chosen[ci].1 == chosen[ci].0 + 1 {
            // i is the first sample inside the corner zone: replace the zone by the corner
            corners.push(out.len());
            out.push(chosen[ci].2);
            i = chosen[ci].0 + chosen[ci].1;
            ci += 1;
        } else {
            out.push(pts[i]);
            i += 1;
        }
    }
    // remaining sharp turns (too tight for the line test) still split the curve
    let m = out.len();
    let mut extra: Vec<usize> = Vec::new();
    let mut i = 1;
    while i + 1 < m {
        let a = turning(&out, i, 2);
        if a > thr.max(1.2) && !corners.iter().any(|&c| c.abs_diff(i) <= 2) {
            let mut best = i;
            let mut j = i + 1;
            while j + 1 < m && j <= i + 2 {
                if turning(&out, j, 2) > turning(&out, best, 2) {
                    best = j;
                }
                j += 1;
            }
            if !corners.iter().any(|&c| c.abs_diff(best) <= 2) {
                extra.push(best);
            }
            i = best + 3;
        } else {
            i += 1;
        }
    }
    corners.extend(extra);
    corners.sort_unstable();
    corners.dedup();
    (out, corners)
}

/// Mean distance of the samples from the midpoint of their neighbours: a measure
/// of how noisy (pixel-stepped) a traced boundary is.
fn roughness(d: &[Pt]) -> f32 {
    if d.len() < 3 {
        return 0.0;
    }
    let mut acc = 0f32;
    for i in 1..d.len() - 1 {
        acc += d[i - 1].add(d[i + 1]).mul(0.5).sub(d[i]).len();
    }
    acc / (d.len() - 2) as f32
}

/// Light smoothing of interior polyline points (corners and ends stay fixed).
fn smooth_run(d: &mut [Pt], amount: f32, passes: u32) {
    let n = d.len();
    if n < 3 || amount <= 0.0 {
        return;
    }
    let mut src: Vec<Pt> = d.to_vec();
    for _ in 0..passes.max(1) {
        for i in 1..n - 1 {
            let avg = src[i - 1].add(src[i + 1]).mul(0.5);
            d[i] = src[i].add(avg.sub(src[i]).mul(amount));
        }
        src.copy_from_slice(d);
    }
}

fn fit_open(pts_in: &[Pt], tan0: Option<Pt>, tan1: Option<Pt>, p: &FitParams) -> (Pt, Vec<Seg>) {
    let mut out = Vec::new();
    if pts_in.len() < 2 {
        return (pts_in.first().copied().unwrap_or_default(), out);
    }
    let (mut pts, corners) = if p.corners { sharpen_corners(pts_in, p.corner_deg.to_radians(), p.corner_radius) } else { (pts_in.to_vec(), Vec::new()) };
    let n = pts.len();
    let mut cuts = Vec::with_capacity(corners.len() + 2);
    cuts.push(0usize);
    cuts.extend(corners.iter().copied().filter(|&c| c > 0 && c + 1 < n));
    cuts.push(n - 1);
    for s in 0..cuts.len() - 1 {
        let (i0, i1) = (cuts[s], cuts[s + 1]);
        if i1 <= i0 {
            continue;
        }
        let run = &mut pts[i0..=i1];
        // The fit may be as loose as the samples are rough: clean anti-aliased edges
        // are followed closely, pixel staircases and noisy edges get the full tolerance.
        let rough = roughness(run);
        let tol = (0.14 + 3.0 * rough).min(p.tol).max(p.tol.min(0.14));
        let local = FitParams { tol, line_tol: (0.6 * tol).min(p.line_tol).max(0.1), ..p.clone() };
        smooth_run(run, p.smooth, p.smooth_passes);
        let t1 = if i0 == 0 { tan0.unwrap_or_else(|| end_tangent(run)) } else { end_tangent(run) };
        let t2 = if i1 == n - 1 { tan1.unwrap_or_else(|| end_tangent_rev(run)) } else { end_tangent_rev(run) };
        fit_cubic(run, t1, t2, &local, &mut out, 0);
    }
    (pts[0], out)
}

fn fit_closed(pts: &[Pt], p: &FitParams) -> (Pt, Vec<Seg>) {
    let n = pts.len();
    if n < 4 {
        let mut v = pts.to_vec();
        v.push(pts[0]);
        return fit_open(&v, None, None, &FitParams { corners: false, ..p.clone() });
    }
    // find a corner to start from, so the seam of the loop sits on it
    let mut start = None;
    if p.corners {
        let lead = 8.min(n);
        let mut ext: Vec<Pt> = Vec::with_capacity(n + 2 * lead);
        ext.extend_from_slice(&pts[n - lead..]);
        ext.extend_from_slice(pts);
        ext.extend_from_slice(&pts[..lead]);
        let (sharp, corners) = sharpen_corners(&ext, p.corner_deg.to_radians(), p.corner_radius);
        // map a corner of the unrolled loop back to the nearest original sample
        if let Some(&c) = corners.iter().find(|&&c| c >= lead / 2 && c + lead / 2 < sharp.len()) {
            let cp = sharp[c];
            let mut best = (f32::MAX, 0usize);
            for (i, q) in pts.iter().enumerate() {
                let d = q.sub(cp).len();
                if d < best.0 {
                    best = (d, i);
                }
            }
            start = Some(best.1);
        }
    }
    let s0 = start.unwrap_or(0);
    let mut v: Vec<Pt> = Vec::with_capacity(n + 1);
    if start.is_some() {
        // start in the middle of the straight run after the corner: the corner itself
        // then lies in the interior of the open polyline and gets rebuilt normally
        let s1 = (s0 + n / 2) % n;
        v.extend_from_slice(&pts[s1..]);
        v.extend_from_slice(&pts[..s1]);
        v.push(pts[s1]);
    } else {
        v.extend_from_slice(&pts[s0..]);
        v.extend_from_slice(&pts[..s0]);
        v.push(pts[s0]);
    }
    // shared tangent at the seam keeps the loop smooth there
    let t = v[1].sub(v[n - 1]).norm();
    let t = if t.len() < 0.5 { end_tangent(&v) } else { t };
    fit_open(&v, Some(t), Some(t.mul(-1.0)), p)
}

/// Fit all chains. Returns one geometry per chain (same indexing as `topo.chains`).
pub fn fit_chains(topo: &Topo, labels: &[u32], regions: &[RegionModel], img: &LabImage, p: &FitParams) -> Vec<ChainGeom> {
    let nchains = topo.chains.len();
    // 1. sub-pixel samples
    let samples: Vec<Vec<Pt>> = (0..nchains)
        .into_par_iter()
        .map(|c| chain_samples(topo, c, img, regions, labels, p.subpixel))
        .collect();

    // 2. junction positions: x from incident vertical edges, y from horizontal ones
    let mut nodes: KeyMap<[f32; 4]> = KeyMap::default();
    for (c, ch) in topo.chains.iter().enumerate() {
        if ch.closed {
            continue;
        }
        let vs = &topo.verts[ch.start as usize..(ch.start + ch.len) as usize];
        let sm = &samples[c];
        let m = vs.len();
        for (vi, si, vo) in [(0usize, 0usize, 1usize), (m - 1, sm.len() - 1, m - 2)] {
            let (x, y) = unpack(vs[vi]);
            let (ox, oy) = unpack(vs[vo]);
            let e = nodes.entry(vs[vi] as u64).or_insert([0.0; 4]);
            if oy == y {
                // horizontal edge: contributes a y offset
                e[2] += sm[si].y - y as f32;
                e[3] += 1.0;
            } else {
                e[0] += sm[si].x - x as f32;
                e[1] += 1.0;
            }
            let _ = ox;
        }
    }
    let (w, h) = (topo.w as i32, topo.h as i32);
    let node_pos = |v: u32| -> Pt {
        let (x, y) = unpack(v);
        let mut px = x as f32;
        let mut py = y as f32;
        if let Some(e) = nodes.get(&(v as u64)) {
            if e[1] > 0.0 && x > 0 && x < w {
                px += e[0] / e[1];
            }
            if e[3] > 0.0 && y > 0 && y < h {
                py += e[2] / e[3];
            }
        }
        Pt::new(px, py)
    };

    // 3. full point lists
    let mut points: Vec<Vec<Pt>> = samples;
    for (c, ch) in topo.chains.iter().enumerate() {
        if ch.closed {
            continue;
        }
        let vs = &topo.verts[ch.start as usize..(ch.start + ch.len) as usize];
        let mut v = Vec::with_capacity(points[c].len() + 2);
        v.push(node_pos(vs[0]));
        v.extend_from_slice(&points[c]);
        v.push(node_pos(vs[vs.len() - 1]));
        points[c] = v;
    }

    // 4. pair chain ends that pass straight through a junction (shared tangent)
    let mut ends: Vec<(u32, u32, Pt)> = Vec::with_capacity(nchains * 2); // (vertex, chain<<1|end, outward dir)
    for (c, ch) in topo.chains.iter().enumerate() {
        if ch.closed || ch.left == OUTSIDE || ch.right == OUTSIDE {
            continue;
        }
        let vs = &topo.verts[ch.start as usize..(ch.start + ch.len) as usize];
        let pts = &points[c];
        let n = pts.len();
        let k = (n - 1).min(3);
        ends.push((vs[0], (c as u32) << 1, pts[k].sub(pts[0]).norm()));
        ends.push((vs[vs.len() - 1], ((c as u32) << 1) | 1, pts[n - 1 - k].sub(pts[n - 1]).norm()));
    }
    ends.sort_unstable_by_key(|e| (e.0, e.1));
    let mut tangents: Vec<[Option<Pt>; 2]> = vec![[None, None]; nchains];
    let cos_lim = (35.0f32).to_radians().cos();
    let mut i = 0;
    while i < ends.len() {
        let mut j = i;
        while j < ends.len() && ends[j].0 == ends[i].0 {
            j += 1;
        }
        let group = &ends[i..j];
        let mut taken = [false; 4];
        for _ in 0..2 {
            let mut best: Option<(usize, usize, f32)> = None;
            for a in 0..group.len().min(4) {
                if taken[a] {
                    continue;
                }
                for b in a + 1..group.len().min(4) {
                    if taken[b] {
                        continue;
                    }
                    let s = -group[a].2.dot(group[b].2);
                    if s > cos_lim && best.map_or(true, |(_, _, bs)| s > bs) {
                        best = Some((a, b, s));
                    }
                }
            }
            let Some((a, b, _)) = best else { break };
            taken[a] = true;
            taken[b] = true;
            let t = group[a].2.sub(group[b].2).norm();
            if t.len() > 0.5 {
                tangents[(group[a].1 >> 1) as usize][(group[a].1 & 1) as usize] = Some(t);
                tangents[(group[b].1 >> 1) as usize][(group[b].1 & 1) as usize] = Some(t.mul(-1.0));
            }
        }
        i = j;
    }

    // 5. fit
    points
        .into_par_iter()
        .enumerate()
        .map(|(c, pts)| {
            let ch = &topo.chains[c];
            if ch.left == OUTSIDE || ch.right == OUTSIDE {
                // image border: keep it exactly straight
                if pts.is_empty() {
                    return ChainGeom::default();
                }
                let vs = &topo.verts[ch.start as usize..(ch.start + ch.len) as usize];
                let mut segs = Vec::new();
                let start = if ch.closed {
                    let (x, y) = unpack(vs[0]);
                    Pt::new(x as f32, y as f32)
                } else {
                    pts[0]
                };
                for k in 1..vs.len() {
                    let (x, y) = unpack(vs[k]);
                    let last = k == vs.len() - 1;
                    // emit only at direction changes
                    let turn = if !last {
                        let (px, py) = unpack(vs[k - 1]);
                        let (nx, ny) = unpack(vs[k + 1]);
                        (x - px, y - py) != (nx - x, ny - y)
                    } else {
                        true
                    };
                    if turn {
                        let pt = if last && !ch.closed { pts[pts.len() - 1] } else { Pt::new(x as f32, y as f32) };
                        segs.push(Seg::Line(pt));
                    }
                }
                return ChainGeom { start, segs };
            }
            // boundaries between similar colors (shading steps) need no precision:
            // fit them loosely and without corners so they come out calm and small
            let ra = &regions[ch.left as usize];
            let rb = &regions[ch.right as usize];
            let contrast = if ra.transparent || rb.transparent {
                1.0
            } else {
                let d = [ra.mean[0] - rb.mean[0], ra.mean[1] - rb.mean[1], ra.mean[2] - rb.mean[2]];
                (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
            };
            let soft = ((0.07 - contrast) / 0.05).clamp(0.0, 1.0);
            let local;
            let fp = if soft > 0.0 {
                local = FitParams {
                    tol: p.tol * (1.0 + 2.0 * soft),
                    line_tol: p.line_tol * (1.0 + soft),
                    smooth: p.smooth.max(0.5 * soft),
                    smooth_passes: p.smooth_passes + (4.0 * soft) as u32,
                    corners: p.corners && soft < 0.6,
                    ..p.clone()
                };
                &local
            } else {
                p
            };
            if ch.closed {
                let (start, segs) = fit_closed(&pts, fp);
                ChainGeom { start, segs }
            } else {
                let [t0, t1] = tangents[c];
                let (start, segs) = fit_open(&pts, t0, t1, fp);
                ChainGeom { start, segs }
            }
        })
        .collect()
}
