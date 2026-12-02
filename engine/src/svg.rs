//! SVG serialisation of the fitted planar map.

use crate::fit::{ChainGeom, Pt, Seg};
use crate::paint::Paint;
use crate::segment::RegionModel;
use crate::topo::Topo;
use rayon::prelude::*;
use std::fmt::Write;

#[derive(Clone, Debug)]
pub struct SvgParams {
    /// Size of the output coordinate system (normally the source image size).
    pub out_w: u32,
    pub out_h: u32,
    /// Decimal places of path coordinates.
    pub precision: u8,
    /// Stack shapes (holes are covered by the shapes drawn later) instead of cutting holes.
    pub stacked: bool,
    /// Width (screen px) of the gap-filler strokes drawn underneath the shapes.
    /// They hide the hairline seams renderers produce between abutting shapes. 0 = none.
    pub gap: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SvgStats {
    pub paths: u32,
    pub nodes: u32,
    pub gradients: u32,
}

struct PathWriter {
    s: String,
    cx: i64,
    cy: i64,
    /// Start of the current sub-path.
    sx: i64,
    sy: i64,
    /// A straight segment that has not been written yet: lets collinear runs
    /// merge and drops the closing segment that `z` draws anyway.
    pending: Option<(i64, i64)>,
    cmd: u8,
    div: i64,
    nodes: u32,
}

impl PathWriter {
    fn new(prec: u8) -> Self {
        PathWriter { s: String::with_capacity(256), cx: 0, cy: 0, sx: 0, sy: 0, pending: None, cmd: 0, div: 10i64.pow(prec as u32), nodes: 0 }
    }

    fn num(&mut self, v: i64, first: bool) {
        if v < 0 {
            self.s.push('-');
        } else if !first {
            self.s.push(' ');
        }
        let a = v.abs();
        let ip = a / self.div;
        let mut fp = a % self.div;
        if ip != 0 || fp == 0 {
            let _ = write!(self.s, "{}", ip);
        }
        if fp != 0 {
            self.s.push('.');
            let mut d = self.div / 10;
            while fp != 0 && d != 0 {
                self.s.push((b'0' + (fp / d) as u8) as char);
                fp %= d;
                d /= 10;
            }
        }
    }

    fn op(&mut self, c: u8) -> bool {
        if self.cmd != c {
            self.s.push(c as char);
            self.cmd = c;
            true
        } else {
            false
        }
    }

    fn move_to(&mut self, x: i64, y: i64) {
        self.flush();
        self.s.push('M');
        self.cmd = b'M';
        self.num(x, true);
        self.num(y, false);
        self.cx = x;
        self.cy = y;
        self.sx = x;
        self.sy = y;
    }

    fn line_to(&mut self, x: i64, y: i64) {
        match self.pending {
            Some((px, py)) => {
                // extend the pending segment when the new one continues it straight on
                let (ax, ay) = (px - self.cx, py - self.cy);
                let (bx, by) = (x - px, y - py);
                if ax * by - ay * bx == 0 && ax * bx + ay * by > 0 {
                    self.pending = Some((x, y));
                } else {
                    self.flush();
                    if x != self.cx || y != self.cy {
                        self.pending = Some((x, y));
                    }
                }
            }
            None => {
                if x != self.cx || y != self.cy {
                    self.pending = Some((x, y));
                }
            }
        }
    }

    fn flush(&mut self) {
        let Some((x, y)) = self.pending.take() else { return };
        let dx = x - self.cx;
        let dy = y - self.cy;
        if dy == 0 {
            let f = self.op(b'h');
            self.num(dx, f);
        } else if dx == 0 {
            let f = self.op(b'v');
            self.num(dy, f);
        } else {
            let f = self.op(b'l');
            self.num(dx, f);
            self.num(dy, false);
        }
        self.cx = x;
        self.cy = y;
        self.nodes += 1;
    }

    fn cubic_to(&mut self, c1: (i64, i64), c2: (i64, i64), p: (i64, i64)) {
        self.flush();
        if p.0 == self.cx && p.1 == self.cy && c1 == p && c2 == p {
            return;
        }
        let f = self.op(b'c');
        self.num(c1.0 - self.cx, f);
        self.num(c1.1 - self.cy, false);
        self.num(c2.0 - self.cx, false);
        self.num(c2.1 - self.cy, false);
        self.num(p.0 - self.cx, false);
        self.num(p.1 - self.cy, false);
        self.cx = p.0;
        self.cy = p.1;
        self.nodes += 1;
    }

    fn close(&mut self) {
        // a final straight segment back to the start is implied by `z`
        if self.pending == Some((self.sx, self.sy)) {
            self.pending = None;
            self.nodes += 1;
        }
        self.flush();
        self.s.push('z');
        self.cmd = b'z';
        self.cx = self.sx;
        self.cy = self.sy;
    }

    /// Finishes an open sub-path.
    fn end(&mut self) {
        self.flush();
    }
}

fn hex(c: [u8; 3]) -> String {
    if c[0] % 17 == 0 && c[1] % 17 == 0 && c[2] % 17 == 0 {
        format!("#{:x}{:x}{:x}", c[0] / 17, c[1] / 17, c[2] / 17)
    } else {
        format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
    }
}

fn fmt_f(v: f32) -> String {
    let s = format!("{:.1}", v);
    s.strip_suffix(".0").map(|x| x.to_string()).unwrap_or(s)
}

/// sRGB color of a paint at a working-pixel position.
pub fn paint_at(p: &Paint, x: f32, y: f32) -> [f32; 3] {
    match *p {
        Paint::Flat(c) => [c[0] as f32, c[1] as f32, c[2] as f32],
        Paint::Linear { x1, y1, x2, y2, c1, c2 } => {
            let dx = x2 - x1;
            let dy = y2 - y1;
            let l2 = dx * dx + dy * dy;
            let t = if l2 > 0.0 { (((x - x1) * dx + (y - y1) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
            [
                c1[0] as f32 + (c2[0] as f32 - c1[0] as f32) * t,
                c1[1] as f32 + (c2[1] as f32 - c1[1] as f32) * t,
                c1[2] as f32 + (c2[2] as f32 - c1[2] as f32) * t,
            ]
        }
    }
}

fn seg_end(s: &Seg) -> Pt {
    match *s {
        Seg::Line(e) => e,
        Seg::Cubic(_, _, e) => e,
    }
}

pub fn write_svg(topo: &Topo, geoms: &[ChainGeom], regions: &[RegionModel], paints: &[Paint], p: &SvgParams) -> (String, SvgStats) {
    let sx = p.out_w as f32 / topo.w as f32;
    let sy = p.out_h as f32 / topo.h as f32;
    let mul = 10f32.powi(p.precision as i32);
    let q = |pt: Pt| -> (i64, i64) { ((pt.x * sx * mul).round() as i64, (pt.y * sy * mul).round() as i64) };

    // group contours per region
    let nreg = regions.len();
    let mut outer: Vec<Option<usize>> = vec![None; nreg];
    let mut holes: Vec<Vec<usize>> = vec![Vec::new(); nreg];
    for (ci, c) in topo.contours.iter().enumerate() {
        let r = c.region as usize;
        if regions[r].transparent {
            continue;
        }
        if c.area > 0.0 {
            match outer[r] {
                Some(o) if topo.contours[o].area >= c.area => holes[r].push(ci),
                Some(o) => {
                    holes[r].push(o);
                    outer[r] = Some(ci);
                }
                None => outer[r] = Some(ci),
            }
        } else {
            holes[r].push(ci);
        }
    }
    // paint order: big shapes first
    let mut order: Vec<usize> = (0..nreg).filter(|&r| outer[r].is_some()).collect();
    order.sort_by(|&a, &b| {
        let aa = topo.contours[outer[a].unwrap()].area;
        let ab = topo.contours[outer[b].unwrap()].area;
        ab.partial_cmp(&aa).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(&b))
    });

    let emit_contour = |pw: &mut PathWriter, ci: usize| {
        let c = &topo.contours[ci];
        let mut started = false;
        for &hc in &c.halves {
            let g = &geoms[(hc >> 1) as usize];
            if g.segs.is_empty() {
                continue;
            }
            let back = hc & 1 == 1;
            if !back {
                if !started {
                    let (x, y) = q(g.start);
                    pw.move_to(x, y);
                    started = true;
                }
                for s in &g.segs {
                    match *s {
                        Seg::Line(e) => {
                            let (x, y) = q(e);
                            pw.line_to(x, y);
                        }
                        Seg::Cubic(c1, c2, e) => pw.cubic_to(q(c1), q(c2), q(e)),
                    }
                }
            } else {
                if !started {
                    let (x, y) = q(seg_end(&g.segs[g.segs.len() - 1]));
                    pw.move_to(x, y);
                    started = true;
                }
                for i in (0..g.segs.len()).rev() {
                    let prev = if i == 0 { g.start } else { seg_end(&g.segs[i - 1]) };
                    match g.segs[i] {
                        Seg::Line(_) => {
                            let (x, y) = q(prev);
                            pw.line_to(x, y);
                        }
                        Seg::Cubic(c1, c2, _) => pw.cubic_to(q(c2), q(c1), q(prev)),
                    }
                }
            }
        }
        if started {
            pw.close();
        }
    };

    // a hole must be cut out when something transparent lies inside it
    let hole_needs_cut = |ci: usize| -> bool {
        topo.contours[ci].halves.iter().any(|&hc| {
            let ch = &topo.chains[(hc >> 1) as usize];
            let other = if hc & 1 == 1 { ch.right } else { ch.left };
            other == crate::topo::OUTSIDE || regions[other as usize].transparent
        })
    };

    let pieces: Vec<(String, u32)> = order
        .par_iter()
        .map(|&r| {
            let mut pw = PathWriter::new(p.precision);
            emit_contour(&mut pw, outer[r].unwrap());
            for &hci in &holes[r] {
                if !p.stacked || hole_needs_cut(hci) {
                    emit_contour(&mut pw, hci);
                }
            }
            (pw.s, pw.nodes)
        })
        .collect();

    let mut stats = SvgStats::default();
    let total: usize = pieces.iter().map(|x| x.0.len() + 48).sum();
    let mut out = String::with_capacity(total + 1024);
    let _ = writeln!(out, "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">", w = p.out_w, h = p.out_h);
    // gradients
    let mut grad_id: Vec<u32> = vec![u32::MAX; nreg];
    let mut defs = String::new();
    for &r in &order {
        if let Paint::Linear { x1, y1, x2, y2, c1, c2 } = paints[r] {
            let id = stats.gradients;
            grad_id[r] = id;
            stats.gradients += 1;
            let _ = writeln!(
                defs,
                "<linearGradient id=\"g{}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"><stop stop-color=\"{}\"/><stop offset=\"1\" stop-color=\"{}\"/></linearGradient>",
                id,
                fmt_f(x1 * sx),
                fmt_f(y1 * sy),
                fmt_f(x2 * sx),
                fmt_f(y2 * sy),
                hex(c1),
                hex(c2)
            );
        }
    }
    if !defs.is_empty() {
        out.push_str("<defs>\n");
        out.push_str(&defs);
        out.push_str("</defs>\n");
    }
    // gap filler: every boundary shared by two side-by-side shapes is stroked
    // underneath in the mixed color of both, so seams never show the background
    if p.gap > 0.0 {
        let nchains = topo.chains.len();
        let mut covered = vec![false; nchains];
        if p.stacked {
            for r in 0..nreg {
                for &hci in &holes[r] {
                    if !hole_needs_cut(hci) {
                        for &hc in &topo.contours[hci].halves {
                            covered[(hc >> 1) as usize] = true;
                        }
                    }
                }
            }
        }
        let uprec = p.precision.saturating_sub(1);
        let umul = 10f32.powi(uprec as i32);
        let uq = |pt: Pt| -> (i64, i64) { ((pt.x * sx * umul).round() as i64, (pt.y * sy * umul).round() as i64) };
        let mut buckets: Vec<Option<PathWriter>> = (0..4096).map(|_| None).collect();
        for (c, ch) in topo.chains.iter().enumerate() {
            if covered[c] || ch.left == crate::topo::OUTSIDE || ch.right == crate::topo::OUTSIDE {
                continue;
            }
            if regions[ch.left as usize].transparent || regions[ch.right as usize].transparent {
                continue;
            }
            let g = &geoms[c];
            if g.segs.is_empty() {
                continue;
            }
            let mid = seg_end(&g.segs[g.segs.len() / 2]);
            let ca = paint_at(&paints[ch.left as usize], mid.x, mid.y);
            let cb = paint_at(&paints[ch.right as usize], mid.x, mid.y);
            let k = |i: usize| -> usize { (((ca[i] + cb[i]) * 0.5 / 17.0).round() as usize).min(15) };
            let key = (k(0) << 8) | (k(1) << 4) | k(2);
            let pw = buckets[key].get_or_insert_with(|| PathWriter::new(uprec));
            let (x, y) = uq(g.start);
            pw.move_to(x, y);
            for sgm in &g.segs {
                match *sgm {
                    Seg::Line(e) => {
                        let (x, y) = uq(e);
                        pw.line_to(x, y);
                    }
                    Seg::Cubic(c1, c2, e) => pw.cubic_to(uq(c1), uq(c2), uq(e)),
                }
            }
            pw.end();
        }
        let wtxt = format!("{:.2}", p.gap);
        let wtxt = wtxt.trim_end_matches('0').trim_end_matches('.');
        if buckets.iter().any(|b| b.is_some()) {
            // Viewers that understand the style rule draw the strokes at a constant
            // screen width at every zoom. All others fall back to the attribute on the
            // group, a width in user units that still covers the seams at 1:1.
            let fallback = format!("{:.2}", p.gap * sx.max(1.0));
            let fallback = fallback.trim_end_matches('0').trim_end_matches('.');
            let _ = writeln!(
                out,
                "<style>@supports (vector-effect:non-scaling-stroke){{#gap path{{vector-effect:non-scaling-stroke;stroke-width:{}px}}}}</style>",
                wtxt
            );
            let _ = writeln!(out, "<g id=\"gap\" fill=\"none\" stroke-width=\"{}\" stroke-linejoin=\"round\">", fallback);
            for (key, b) in buckets.iter().enumerate() {
                if let Some(pw) = b {
                    let _ = writeln!(out, "<path stroke=\"#{:03x}\" d=\"{}\"/>", key, pw.s);
                }
            }
            out.push_str("</g>\n");
        }
    }
    out.push_str("<g id=\"shapes\">\n");
    for (k, &r) in order.iter().enumerate() {
        let (d, nodes) = &pieces[k];
        if d.is_empty() {
            continue;
        }
        stats.paths += 1;
        stats.nodes += nodes;
        let fill = if grad_id[r] != u32::MAX {
            format!("url(#g{})", grad_id[r])
        } else {
            hex(match paints[r] {
                Paint::Flat(c) => c,
                Paint::Linear { c1, .. } => c1,
            })
        };
        let _ = writeln!(out, "<path fill=\"{f}\" d=\"{d}\"/>", f = fill, d = d);
    }
    out.push_str("</g>\n</svg>\n");
    (out, stats)
}
