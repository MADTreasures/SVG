//! Region segmentation.
//!
//! 1. Phase 1: fast union-find pre-segmentation into near-constant patches.
//! 2. Anti-aliasing slivers (thin regions whose color is a blend of their two
//!    neighbours) are dissolved so that edges become crisp.
//! 3. Phase 2: greedy region merging minimising a piecewise constant / piecewise
//!    linear Mumford-Shah energy (lazy heap over the region adjacency graph).
//! 4. Tiny leftovers are merged into their best neighbour.

use crate::color::{dist2, LabImage};
use std::collections::{BinaryHeap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

pub const NONE: u32 = u32::MAX;

#[derive(Clone, Debug)]
pub struct SegParams {
    /// Phase-1 threshold on the color difference of two neighbouring pixels.
    pub tau_pix: f32,
    /// Phase-1 threshold on the difference of the two patch means.
    pub tau_mean: f32,
    /// Mumford-Shah scale: larger merges more.
    pub lambda: f32,
    /// Boundary contrast scale (edges stronger than this resist merging).
    pub e0: f32,
    /// Merge eagerness across boundaries without contrast (smaller merges smooth
    /// shading more readily; 1 = neutral).
    pub g0: f32,
    /// Fit linear color gradients instead of constant colors.
    pub linear: bool,
    /// Length scale (px) below which regions are effectively constant colored.
    pub grad_scale: f32,
    /// Regions smaller than this (px) are always merged away.
    pub min_area: u32,
    /// Maximum width (px) of an anti-aliasing sliver.
    pub sliver_width: f32,
    /// Maximum width (px) of a low-contrast rim along a strong edge that is merged away.
    pub rim_width: f32,
    /// Color change across a pixel's opposite neighbours above which a pixel
    /// lying in between counts as an edge transition (anti-aliasing / blur).
    pub edge_t: f32,
}

/// Additive moments of a pixel set, enough to fit `color = c0 + gx*u + gy*v`.
#[derive(Clone, Copy, Default)]
pub struct Mom {
    pub n: f64,
    pub sx: f64,
    pub sy: f64,
    pub sxx: f64,
    pub sxy: f64,
    pub syy: f64,
    pub c: [f64; 3],
    pub xc: [f64; 3],
    pub yc: [f64; 3],
    pub cc: f64,
}

impl Mom {
    #[inline]
    pub fn push(&mut self, u: f64, v: f64, col: [f64; 3], wgt: f64) {
        self.n += wgt;
        self.sx += wgt * u;
        self.sy += wgt * v;
        self.sxx += wgt * u * u;
        self.sxy += wgt * u * v;
        self.syy += wgt * v * v;
        for k in 0..3 {
            self.c[k] += wgt * col[k];
            self.xc[k] += wgt * u * col[k];
            self.yc[k] += wgt * v * col[k];
            self.cc += wgt * col[k] * col[k];
        }
    }

    #[inline]
    pub fn add(&mut self, o: &Mom) {
        self.n += o.n;
        self.sx += o.sx;
        self.sy += o.sy;
        self.sxx += o.sxx;
        self.sxy += o.sxy;
        self.syy += o.syy;
        for k in 0..3 {
            self.c[k] += o.c[k];
            self.xc[k] += o.xc[k];
            self.yc[k] += o.yc[k];
        }
        self.cc += o.cc;
    }

    /// Residual sum of squares of the best (ridge regularised) model.
    #[inline]
    pub fn rss(&self, linear: bool, ridge: f64) -> f64 {
        if self.n <= 0.0 {
            return 0.0;
        }
        let inv = 1.0 / self.n;
        let mut r = self.cc;
        for k in 0..3 {
            r -= self.c[k] * self.c[k] * inv;
        }
        if linear {
            let mx = self.sx * inv;
            let my = self.sy * inv;
            let cxx = self.sxx - self.sx * mx + ridge;
            let cyy = self.syy - self.sy * my + ridge;
            let cxy = self.sxy - self.sx * my;
            let det = cxx * cyy - cxy * cxy;
            if det > 1e-12 {
                for k in 0..3 {
                    let bx = self.xc[k] - mx * self.c[k];
                    let by = self.yc[k] - my * self.c[k];
                    r -= (cyy * bx * bx - 2.0 * cxy * bx * by + cxx * by * by) / det;
                }
            }
        }
        r.max(0.0)
    }

    /// Returns (mean color at centroid, slope in u, slope in v, centroid u, centroid v).
    pub fn fit(&self, linear: bool, ridge: f64) -> ([f64; 3], [f64; 3], [f64; 3], f64, f64) {
        let inv = if self.n > 0.0 { 1.0 / self.n } else { 0.0 };
        let mx = self.sx * inv;
        let my = self.sy * inv;
        let mean = [self.c[0] * inv, self.c[1] * inv, self.c[2] * inv];
        let mut gx = [0.0; 3];
        let mut gy = [0.0; 3];
        if linear {
            let cxx = self.sxx - self.sx * mx + ridge;
            let cyy = self.syy - self.sy * my + ridge;
            let cxy = self.sxy - self.sx * my;
            let det = cxx * cyy - cxy * cxy;
            if det > 1e-12 {
                for k in 0..3 {
                    let bx = self.xc[k] - mx * self.c[k];
                    let by = self.yc[k] - my * self.c[k];
                    gx[k] = (cyy * bx - cxy * by) / det;
                    gy[k] = (cxx * by - cxy * bx) / det;
                }
            }
        }
        (mean, gx, gy, mx, my)
    }
}

/// Color model of a final region in Oklab: `mean + gx*(x-cx) + gy*(y-cy)` (pixel units).
#[derive(Clone, Copy, Default, Debug)]
pub struct RegionModel {
    pub n: u32,
    pub transparent: bool,
    pub mean: [f32; 3],
    pub gx: [f32; 3],
    pub gy: [f32; 3],
    pub cx: f32,
    pub cy: f32,
}

impl RegionModel {
    #[inline]
    pub fn at(&self, x: f32, y: f32) -> [f32; 3] {
        let dx = x - self.cx;
        let dy = y - self.cy;
        [
            self.mean[0] + self.gx[0] * dx + self.gy[0] * dy,
            self.mean[1] + self.gx[1] * dx + self.gy[1] * dy,
            self.mean[2] + self.gx[2] * dx + self.gy[2] * dy,
        ]
    }
}

pub struct Segmentation {
    pub w: usize,
    pub h: usize,
    pub labels: Vec<u32>,
    pub regions: Vec<RegionModel>,
    /// Number of patches after phase 1 (diagnostics).
    pub initial_regions: usize,
}

// ---------------------------------------------------------------------------
// tiny fast hasher for u64 keys

#[derive(Default)]
pub struct KeyHasher(u64);
impl Hasher for KeyHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    #[inline]
    fn write_u64(&mut self, v: u64) {
        let x = v.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = x ^ (x >> 29);
    }
}
pub type KeyMap<V> = HashMap<u64, V, BuildHasherDefault<KeyHasher>>;

#[inline]
fn pair_key(a: u32, b: u32) -> u64 {
    if a < b {
        ((a as u64) << 32) | b as u64
    } else {
        ((b as u64) << 32) | a as u64
    }
}

// ---------------------------------------------------------------------------
// Phase 1

#[inline]
fn find(parent: &mut [u32], mut i: u32) -> u32 {
    loop {
        let p = parent[i as usize];
        if p == i {
            return i;
        }
        let gp = parent[p as usize];
        parent[i as usize] = gp;
        i = gp;
    }
}

/// Marks pixels that sit on a color transition: their color is a blend of two
/// opposite neighbours that differ strongly (anti-aliasing or blur of an edge).
fn classify_transitions(img: &LabImage, t_edge: f32) -> Vec<bool> {
    use rayon::prelude::*;
    let (w, h) = (img.w, img.h);
    let lab = &img.lab;
    let alpha = &img.alpha;
    let has_alpha = img.has_alpha;
    let t2 = t_edge * t_edge;
    let mut out = vec![false; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        if y == 0 || y + 1 >= h {
            return;
        }
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            if has_alpha && alpha[i] < 128 {
                continue;
            }
            let c = lab[i];
            for (o1, o2) in [(i - 1, i + 1), (i - w, i + w), (i - w - 1, i + w + 1), (i - w + 1, i + w - 1)] {
                if has_alpha && (alpha[o1] < 128 || alpha[o2] < 128) {
                    continue;
                }
                let n1 = lab[o1];
                let n2 = lab[o2];
                let v = [n2[0] - n1[0], n2[1] - n1[1], n2[2] - n1[2]];
                let v2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
                if v2 < t2 {
                    continue;
                }
                let d = [c[0] - n1[0], c[1] - n1[1], c[2] - n1[2]];
                let t = (d[0] * v[0] + d[1] * v[1] + d[2] * v[2]) / v2;
                if !(0.12..=0.88).contains(&t) {
                    continue;
                }
                let r = [d[0] - t * v[0], d[1] - t * v[1], d[2] - t * v[2]];
                let r2 = r[0] * r[0] + r[1] * r[1] + r[2] * r[2];
                if r2 <= 0.1 * v2 {
                    row[x] = true;
                    break;
                }
            }
        }
    });
    out
}

struct Presegmentation {
    labels: Vec<u32>,
    count: usize,
    transparent: Vec<bool>,
    /// For every pixel the index of the flat ("core") pixel its label grew from.
    origin: Vec<u32>,
    /// True for edge-transition pixels (their color is not representative).
    transition: Vec<bool>,
}

fn phase1(img: &LabImage, p: &SegParams) -> Presegmentation {
    let (w, h) = (img.w, img.h);
    let n = w * h;
    let transition = classify_transitions(img, p.edge_t);
    let mut parent: Vec<u32> = (0..n as u32).collect();
    let mut cnt: Vec<u32> = vec![1; n];
    let mut mean: Vec<[f32; 3]> = img.lab.clone();
    let lab = &img.lab;
    let alpha = &img.alpha;
    let has_alpha = img.has_alpha;
    let tm2 = p.tau_mean * p.tau_mean;

    let mut try_union = |i: usize, j: usize, t2: f32, parent: &mut Vec<u32>| {
        if has_alpha {
            let oi = alpha[i] >= 128;
            let oj = alpha[j] >= 128;
            if oi != oj {
                return;
            }
            if !oi {
                let ra = find(parent, i as u32);
                let rb = find(parent, j as u32);
                if ra != rb {
                    parent[rb as usize] = ra;
                }
                return;
            }
        }
        if transition[i] || transition[j] {
            return;
        }
        if dist2(&lab[i], &lab[j]) >= t2 {
            return;
        }
        let ra = find(parent, i as u32) as usize;
        let rb = find(parent, j as u32) as usize;
        if ra == rb {
            return;
        }
        if dist2(&mean[ra], &mean[rb]) >= tm2 {
            return;
        }
        let (big, small) = if cnt[ra] >= cnt[rb] { (ra, rb) } else { (rb, ra) };
        let nb = cnt[big] as f32;
        let ns = cnt[small] as f32;
        let inv = 1.0 / (nb + ns);
        for k in 0..3 {
            mean[big][k] = (mean[big][k] * nb + mean[small][k] * ns) * inv;
        }
        cnt[big] += cnt[small];
        parent[small] = big as u32;
    };

    for frac in [0.4f32, 0.7, 1.0] {
        let t = p.tau_pix * frac;
        let t2 = t * t;
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                let i = row + x;
                if x + 1 < w {
                    try_union(i, i + 1, t2, &mut parent);
                }
                if y + 1 < h {
                    try_union(i, i + w, t2, &mut parent);
                }
            }
        }
    }
    drop(mean);

    // grow the flat patches into the transition pixels: every transition pixel
    // joins the neighbouring patch whose color it resembles most, layer by layer.
    // Opposite sides of an edge therefore meet in the middle of the blur.
    let mut origin: Vec<u32> = (0..n as u32).collect();
    let mut done: Vec<bool> = transition.iter().map(|&t| !t).collect();
    let mut frontier: Vec<u32> = Vec::new();
    let mut queued = vec![false; n];
    let neighbours = |i: usize, f: &mut dyn FnMut(usize)| {
        let x = i % w;
        if x > 0 {
            f(i - 1);
        }
        if x + 1 < w {
            f(i + 1);
        }
        if i >= w {
            f(i - w);
        }
        if i + w < n {
            f(i + w);
        }
    };
    for i in 0..n {
        if !transition[i] {
            continue;
        }
        let mut touch = false;
        neighbours(i, &mut |j| touch |= done[j] && !(has_alpha && alpha[j] < 128));
        if touch {
            frontier.push(i as u32);
            queued[i] = true;
        }
    }
    let mut assign: Vec<(u32, u32)> = Vec::new();
    while !frontier.is_empty() {
        assign.clear();
        for &fi in &frontier {
            let i = fi as usize;
            let mut best = (f32::MAX, u32::MAX);
            neighbours(i, &mut |j| {
                if done[j] && !(has_alpha && alpha[j] < 128) {
                    let d = dist2(&lab[i], &lab[origin[j] as usize]);
                    if d < best.0 {
                        best = (d, j as u32);
                    }
                }
            });
            assign.push((fi, best.1));
        }
        let mut next: Vec<u32> = Vec::new();
        for &(fi, j) in &assign {
            let i = fi as usize;
            let r = find(&mut parent, j);
            parent[i] = r;
            origin[i] = origin[j as usize];
        }
        for &(fi, _) in &assign {
            done[fi as usize] = true;
        }
        for &(fi, _) in &assign {
            neighbours(fi as usize, &mut |j| {
                if !done[j] && !queued[j] {
                    queued[j] = true;
                    next.push(j as u32);
                }
            });
        }
        frontier = next;
    }
    drop(queued);
    drop(done);

    // compact
    let mut count = 0u32;
    let mut transparent = Vec::new();
    for i in 0..n {
        if parent[i] == i as u32 {
            cnt[i] = count;
            transparent.push(has_alpha && alpha[i] < 128);
            count += 1;
        }
    }
    let mut labels = vec![0u32; n];
    for i in 0..n {
        let r = find(&mut parent, i as u32);
        labels[i] = cnt[r as usize];
    }
    Presegmentation { labels, count: count as usize, transparent, origin, transition }
}

// ---------------------------------------------------------------------------
// Region adjacency graph

#[derive(Clone, Copy)]
struct Edge {
    a: u32,
    b: u32,
    len: f32,
    /// Sum over boundary pixel pairs of (color on b side - color on a side).
    d: [f32; 3],
    stamp: u32,
    va: u32,
    vb: u32,
    alive: bool,
}

#[derive(PartialEq)]
struct HeapItem {
    key: f32,
    e: u32,
    stamp: u32,
}
impl Eq for HeapItem {}
impl PartialOrd for HeapItem {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for HeapItem {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        // min-heap on key
        o.key.partial_cmp(&self.key).unwrap_or(std::cmp::Ordering::Equal).then(o.e.cmp(&self.e))
    }
}

struct Rag {
    /// True pixel count per region (the moments use reduced weights on edges).
    area: Vec<u32>,
    mom: Vec<Mom>,
    rss: Vec<f64>,
    perim: Vec<f32>,
    ver: Vec<u32>,
    alive: Vec<bool>,
    transparent: Vec<bool>,
    parent: Vec<u32>,
    adj: Vec<Vec<u32>>,
    edges: Vec<Edge>,
    map: KeyMap<u32>,
    linear: bool,
    ridge: f64,
    e0: f32,
    g0: f32,
}

impl Rag {
    #[inline]
    fn other(&self, e: u32, r: u32) -> u32 {
        let ed = &self.edges[e as usize];
        if ed.a == r {
            ed.b
        } else {
            ed.a
        }
    }

    #[inline]
    fn mean(&self, r: u32) -> [f32; 3] {
        let m = &self.mom[r as usize];
        let inv = 1.0 / m.n;
        [(m.c[0] * inv) as f32, (m.c[1] * inv) as f32, (m.c[2] * inv) as f32]
    }

    /// Increase of the model residual when merging the two regions of edge `e`.
    #[inline]
    fn delta(&self, e: u32) -> f64 {
        let ed = &self.edges[e as usize];
        let mut m = self.mom[ed.a as usize];
        m.add(&self.mom[ed.b as usize]);
        (m.rss(self.linear, self.ridge) - self.rss[ed.a as usize] - self.rss[ed.b as usize]).max(0.0)
    }

    #[inline]
    fn key(&self, e: u32) -> f32 {
        let ed = &self.edges[e as usize];
        let len = ed.len.max(1.0);
        let contrast = (ed.d[0] * ed.d[0] + ed.d[1] * ed.d[1] + ed.d[2] * ed.d[2]).sqrt() / len;
        let q = contrast / self.e0;
        (self.delta(e) as f32 / len) * (self.g0 + q * q)
    }

    fn refresh(&mut self, e: u32) -> f32 {
        let k = self.key(e);
        let ed = &mut self.edges[e as usize];
        ed.stamp = ed.stamp.wrapping_add(1);
        ed.va = self.ver[ed.a as usize];
        ed.vb = self.ver[ed.b as usize];
        k
    }

    /// Merge the two regions joined by edge `e`. Returns the survivor; edges that
    /// were moved or combined are appended to `touched`.
    fn merge(&mut self, e: u32, touched: &mut Vec<u32>) -> u32 {
        let (ea, eb, elen) = {
            let ed = &self.edges[e as usize];
            (ed.a, ed.b, ed.len)
        };
        let (a, b) = if self.adj[ea as usize].len() >= self.adj[eb as usize].len() { (ea, eb) } else { (eb, ea) };
        let mb = self.mom[b as usize];
        self.mom[a as usize].add(&mb);
        self.area[a as usize] += self.area[b as usize];
        self.rss[a as usize] = self.mom[a as usize].rss(self.linear, self.ridge);
        self.perim[a as usize] = (self.perim[a as usize] + self.perim[b as usize] - 2.0 * elen).max(0.0);
        self.ver[a as usize] = self.ver[a as usize].wrapping_add(1);
        self.alive[b as usize] = false;
        self.parent[b as usize] = a;

        let list = std::mem::take(&mut self.adj[b as usize]);
        for &f in &list {
            if !self.edges[f as usize].alive {
                continue;
            }
            let n = self.other(f, b);
            self.map.remove(&pair_key(b, n));
            if n == a {
                self.edges[f as usize].alive = false;
                continue;
            }
            let fe = self.edges[f as usize];
            // orientation of f's contrast vector seen from the merged region
            let sign_f = if fe.a == b { 1.0 } else { -1.0 };
            match self.map.get(&pair_key(a, n)).copied() {
                Some(g) => {
                    let ge = &mut self.edges[g as usize];
                    let sign_g = if ge.a == a { 1.0 } else { -1.0 };
                    let s = sign_f * sign_g;
                    ge.len += fe.len;
                    for k in 0..3 {
                        ge.d[k] += s * fe.d[k];
                    }
                    self.edges[f as usize].alive = false;
                    touched.push(g);
                }
                None => {
                    let fm = &mut self.edges[f as usize];
                    if fm.a == b {
                        fm.a = a;
                    } else {
                        fm.b = a;
                    }
                    self.map.insert(pair_key(a, n), f);
                    self.adj[a as usize].push(f);
                    touched.push(f);
                }
            }
        }
        // drop dead edges from the survivor's list now and then
        let la = &mut self.adj[a as usize];
        if la.len() > 16 {
            let edges = &self.edges;
            la.retain(|&f| edges[f as usize].alive);
        }
        a
    }

    fn find(&mut self, i: u32) -> u32 {
        find(&mut self.parent, i)
    }
}

fn build_rag(img: &LabImage, pre: Presegmentation, p: &SegParams) -> (Rag, Vec<u32>) {
    let Presegmentation { labels, count, transparent, origin, transition } = pre;
    let (w, h) = (img.w, img.h);
    let s = p.grad_scale.max(1.0) as f64;
    let cx = w as f64 * 0.5;
    let cy = h as f64 * 0.5;
    let mut mom = vec![Mom::default(); count];
    let mut area = vec![0u32; count];
    let mut perim = vec![0f32; count];
    let mut edges: Vec<Edge> = Vec::new();
    let mut map: KeyMap<u32> = KeyMap::default();
    let lab = &img.lab;

    let mut add_pair = |i: usize, j: usize, la: u32, lb: u32, perim: &mut Vec<f32>| {
        perim[la as usize] += 1.0;
        perim[lb as usize] += 1.0;
        if transparent[la as usize] || transparent[lb as usize] {
            return;
        }
        // orient from smaller id (a) to larger id (b)
        // contrast between the flat colors on both sides of the edge
        let (a, b, ia, ib) = if la < lb { (la, lb, origin[i] as usize, origin[j] as usize) } else { (lb, la, origin[j] as usize, origin[i] as usize) };
        let d = [lab[ib][0] - lab[ia][0], lab[ib][1] - lab[ia][1], lab[ib][2] - lab[ia][2]];
        let key = pair_key(a, b);
        match map.get(&key) {
            Some(&e) => {
                let ed = &mut edges[e as usize];
                ed.len += 1.0;
                ed.d[0] += d[0];
                ed.d[1] += d[1];
                ed.d[2] += d[2];
            }
            None => {
                map.insert(key, edges.len() as u32);
                edges.push(Edge { a, b, len: 1.0, d, stamp: 0, va: 0, vb: 0, alive: true });
            }
        }
    };

    for y in 0..h {
        let v = (y as f64 + 0.5 - cy) / s;
        let row = y * w;
        for x in 0..w {
            let i = row + x;
            let l = labels[i];
            let u = (x as f64 + 0.5 - cx) / s;
            let c = lab[i];
            let wgt = if transition[i] { 0.05 } else { 1.0 };
            mom[l as usize].push(u, v, [c[0] as f64, c[1] as f64, c[2] as f64], wgt);
            area[l as usize] += 1;
            if x + 1 < w {
                let r = labels[i + 1];
                if r != l {
                    add_pair(i, i + 1, l, r, &mut perim);
                }
            }
            if y + 1 < h {
                let r = labels[i + w];
                if r != l {
                    add_pair(i, i + w, l, r, &mut perim);
                }
            }
            if x == 0 || x + 1 == w {
                perim[l as usize] += 1.0;
            }
            if y == 0 || y + 1 == h {
                perim[l as usize] += 1.0;
            }
        }
    }

    let mut deg = vec![0u32; count];
    for e in &edges {
        deg[e.a as usize] += 1;
        deg[e.b as usize] += 1;
    }
    let mut adj: Vec<Vec<u32>> = deg.iter().map(|&d| Vec::with_capacity(d as usize)).collect();
    for (i, e) in edges.iter().enumerate() {
        adj[e.a as usize].push(i as u32);
        adj[e.b as usize].push(i as u32);
    }
    let ridge = 1.0;
    let rss: Vec<f64> = mom.iter().map(|m| m.rss(p.linear, ridge)).collect();
    let rag = Rag {
        area,
        mom,
        rss,
        perim,
        ver: vec![0; count],
        alive: vec![true; count],
        transparent,
        parent: (0..count as u32).collect(),
        adj,
        edges,
        map,
        linear: p.linear,
        ridge,
        e0: p.e0,
        g0: p.g0,
    };
    (rag, labels)
}

/// Dissolve anti-aliasing slivers: thin regions whose color lies between the
/// colors of two neighbours are merged into the neighbour they resemble more.
fn dissolve_slivers(rag: &mut Rag, p: &SegParams) -> usize {
    let count = rag.alive.len();
    let mut touched = Vec::new();
    let mut merged = 0usize;
    let mut nb: Vec<(u32, u32, f32, [f32; 3], f64)> = Vec::new(); // (edge, region, len, mean, n)
    for (pass, tmax) in [0.30f32, 0.42, 0.56, 0.56].into_iter().enumerate() {
        let mut any = false;
        for r in 0..count as u32 {
            if !rag.alive[r as usize] || rag.transparent[r as usize] {
                continue;
            }
            let n = rag.area[r as usize] as f32;
            let per = rag.perim[r as usize].max(1.0);
            let width = 2.0 * n / per;
            if width > p.sliver_width {
                continue;
            }
            nb.clear();
            for &e in &rag.adj[r as usize] {
                if !rag.edges[e as usize].alive {
                    continue;
                }
                let o = rag.other(e, r);
                nb.push((e, o, rag.edges[e as usize].len, rag.mean(o), rag.mom[o as usize].n));
            }
            if nb.len() < 2 {
                continue;
            }
            let cb = rag.mean(r);
            // best blend pair (a, c): r lies between a and c in color space
            let mut best: Option<(u32, f32)> = None; // (edge to merge along, score)
            for i in 0..nb.len() {
                let (ea, _, la, ca, na) = nb[i];
                if la < 0.15 * per {
                    continue;
                }
                for (j, &(_, _, lc, cc, _)) in nb.iter().enumerate() {
                    if i == j || lc < 0.15 * per {
                        continue;
                    }
                    let ac = [cc[0] - ca[0], cc[1] - ca[1], cc[2] - ca[2]];
                    let ac2 = ac[0] * ac[0] + ac[1] * ac[1] + ac[2] * ac[2];
                    if ac2 < 0.09 * 0.09 {
                        continue;
                    }
                    let ab = [cb[0] - ca[0], cb[1] - ca[1], cb[2] - ca[2]];
                    let t = (ab[0] * ac[0] + ab[1] * ac[1] + ab[2] * ac[2]) / ac2;
                    if !(-0.05..=tmax).contains(&t) {
                        continue;
                    }
                    let res = [ab[0] - t * ac[0], ab[1] - t * ac[1], ab[2] - t * ac[2]];
                    let res2 = res[0] * res[0] + res[1] * res[1] + res[2] * res[2];
                    let lim = 0.25 * ac2.sqrt() + 0.01;
                    if res2 > lim * lim {
                        continue;
                    }
                    // prefer the closest color; on near ties the larger region
                    let score = t.max(0.0) * ac2.sqrt() - 1e-9 * (na as f32).min(1e6);
                    if best.map_or(true, |(_, s)| score < s) {
                        best = Some((ea, score));
                    }
                }
            }
            if let Some((e, _)) = best {
                touched.clear();
                rag.merge(e, &mut touched);
                merged += 1;
                any = true;
            }
        }
        if !any && pass >= 2 {
            break;
        }
    }
    merged
}

/// Edge masking: a thin region that hugs a strong edge and barely differs from
/// its other neighbour is not perceivable as a shape of its own (sharpening
/// halos, ringing). It is merged into the similar neighbour.
fn merge_rims(rag: &mut Rag, max_width: f32) -> usize {
    let count = rag.alive.len();
    let mut touched = Vec::new();
    let mut merged = 0usize;
    for _ in 0..2 {
        let mut any = false;
        for r in 0..count as u32 {
            if !rag.alive[r as usize] || rag.transparent[r as usize] {
                continue;
            }
            let per = rag.perim[r as usize].max(1.0);
            let width = 2.0 * rag.area[r as usize] as f32 / per;
            if width > max_width {
                continue;
            }
            let cb = rag.mean(r);
            // most similar neighbour and strongest-contrast neighbour
            let mut near: Option<(u32, f32)> = None;
            let mut far = 0f32;
            for &e in &rag.adj[r as usize] {
                let ed = &rag.edges[e as usize];
                if !ed.alive || ed.len < 0.12 * per {
                    continue;
                }
                let o = rag.other(e, r);
                let d = dist2(&cb, &rag.mean(o)).sqrt();
                if near.map_or(true, |(_, nd)| d < nd) {
                    near = Some((e, d));
                }
                far = far.max(d);
            }
            if let Some((e, d)) = near {
                if d < 0.06 && far > (3.0 * d).max(0.1) {
                    touched.clear();
                    rag.merge(e, &mut touched);
                    merged += 1;
                    any = true;
                }
            }
        }
        if !any {
            break;
        }
    }
    merged
}

fn merge_loop(rag: &mut Rag, lambda: f32, cancel: &mut dyn FnMut() -> bool) -> Result<usize, ()> {
    let mut heap: BinaryHeap<HeapItem> = BinaryHeap::new();
    for e in 0..rag.edges.len() as u32 {
        if !rag.edges[e as usize].alive {
            continue;
        }
        let k = rag.refresh(e);
        if k <= lambda {
            heap.push(HeapItem { key: k, e, stamp: rag.edges[e as usize].stamp });
        }
    }
    let mut touched: Vec<u32> = Vec::new();
    let mut merges = 0usize;
    let mut ticks = 0u32;
    while let Some(it) = heap.pop() {
        let ed = rag.edges[it.e as usize];
        if !ed.alive || ed.stamp != it.stamp {
            continue;
        }
        if ed.va != rag.ver[ed.a as usize] || ed.vb != rag.ver[ed.b as usize] {
            let k = rag.refresh(it.e);
            if k <= lambda {
                heap.push(HeapItem { key: k, e: it.e, stamp: rag.edges[it.e as usize].stamp });
            }
            continue;
        }
        touched.clear();
        let a = rag.merge(it.e, &mut touched);
        merges += 1;
        if rag.adj[a as usize].len() <= 48 {
            // small neighbourhood: refresh everything around the merged region
            touched.clear();
            touched.extend(rag.adj[a as usize].iter().copied());
        }
        for &f in &touched {
            if !rag.edges[f as usize].alive {
                continue;
            }
            let k = rag.refresh(f);
            if k <= lambda {
                heap.push(HeapItem { key: k, e: f, stamp: rag.edges[f as usize].stamp });
            }
        }
        ticks += 1;
        if ticks & 0xFFFF == 0 && cancel() {
            return Err(());
        }
    }
    Ok(merges)
}

/// Merge regions below `min_area` into their best neighbour.
fn remove_small(rag: &mut Rag, min_area: u32) -> usize {
    if min_area <= 1 {
        return 0;
    }
    let mut heap: BinaryHeap<(std::cmp::Reverse<u32>, u32)> = BinaryHeap::new();
    for r in 0..rag.alive.len() as u32 {
        if rag.alive[r as usize] && !rag.transparent[r as usize] && rag.area[r as usize] < min_area {
            heap.push((std::cmp::Reverse(rag.area[r as usize]), r));
        }
    }
    let mut touched = Vec::new();
    let mut merges = 0;
    while let Some((std::cmp::Reverse(n), r)) = heap.pop() {
        if !rag.alive[r as usize] || rag.area[r as usize] != n {
            continue;
        }
        let mut best: Option<(u32, f32)> = None;
        for &e in &rag.adj[r as usize] {
            if !rag.edges[e as usize].alive {
                continue;
            }
            let k = rag.key(e);
            if best.map_or(true, |(_, bk)| k < bk) {
                best = Some((e, k));
            }
        }
        if let Some((e, _)) = best {
            touched.clear();
            let a = rag.merge(e, &mut touched);
            merges += 1;
            let na = rag.area[a as usize];
            if na < min_area {
                heap.push((std::cmp::Reverse(na), a));
            }
        }
    }
    merges
}

pub fn segment(img: &LabImage, p: &SegParams, progress: &mut dyn FnMut(f32) -> bool) -> Result<Segmentation, ()> {
    let (w, h) = (img.w, img.h);
    let pre = phase1(img, p);
    let count = pre.count;
    if !progress(0.25) {
        return Err(());
    }
    let (mut rag, mut labels) = build_rag(img, pre, p);
    if !progress(0.45) {
        return Err(());
    }
    let verbose = std::env::var_os("VEKTOR_VERBOSE").is_some();
    let alive_count = |rag: &Rag| rag.alive.iter().filter(|&&a| a).count();
    if verbose {
        eprintln!("    patches {}  edges {}", count, rag.edges.len());
    }
    if !progress(0.55) {
        return Err(());
    }
    let mut cancelled = false;
    {
        let mut cancel = || {
            if !progress(0.7) {
                cancelled = true;
            }
            cancelled
        };
        merge_loop(&mut rag, p.lambda, &mut cancel)?;
    }
    if verbose {
        eprintln!("    after merge (lambda {:.5}) -> {}", p.lambda, alive_count(&rag));
    }
    remove_small(&mut rag, p.min_area);
    if verbose {
        eprintln!("    after min area {} -> {}", p.min_area, alive_count(&rag));
    }
    // leftover blur fringes: thin regions whose color is a blend of the regions on
    // both sides are absorbed by the side they resemble more
    if p.sliver_width > 0.0 {
        let d = dissolve_slivers(&mut rag, p);
        if verbose {
            eprintln!("    fringes dissolved {} -> {}", d, alive_count(&rag));
        }
    }
    if p.rim_width > 0.0 {
        let m = merge_rims(&mut rag, p.rim_width);
        if verbose {
            eprintln!("    rims merged {} -> {}", m, alive_count(&rag));
        }
    }
    if verbose {
        eprintln!("    after 2nd sliver pass -> {}", alive_count(&rag));
    }
    if !progress(0.85) {
        return Err(());
    }

    // final compact labels + models
    let mut newid = vec![NONE; count];
    let mut regions: Vec<RegionModel> = Vec::new();
    let s = p.grad_scale.max(1.0) as f64;
    let cx = w as f64 * 0.5;
    let cy = h as f64 * 0.5;
    for r in 0..count {
        if rag.alive[r] {
            newid[r] = regions.len() as u32;
            let m = &rag.mom[r];
            let (mean, gx, gy, mu, mv) = m.fit(p.linear, rag.ridge);
            regions.push(RegionModel {
                n: rag.area[r],
                transparent: rag.transparent[r],
                mean: [mean[0] as f32, mean[1] as f32, mean[2] as f32],
                gx: [(gx[0] / s) as f32, (gx[1] / s) as f32, (gx[2] / s) as f32],
                gy: [(gy[0] / s) as f32, (gy[1] / s) as f32, (gy[2] / s) as f32],
                cx: (mu * s + cx) as f32,
                cy: (mv * s + cy) as f32,
            });
        }
    }
    for l in labels.iter_mut() {
        let r = rag.find(*l);
        *l = newid[r as usize];
    }
    Ok(Segmentation { w, h, labels, regions, initial_regions: count })
}
