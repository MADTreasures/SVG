//! Planar map of region boundaries.
//!
//! Boundaries run along pixel edges. They are cut into *chains* at junction
//! vertices (where three or more regions meet). Every chain separates exactly two
//! regions and is shared by both, which makes the vector output watertight.
//! Region outlines (*contours*) are cycles of chains.

use crate::segment::KeyMap;

pub const OUTSIDE: u32 = u32::MAX;

/// Directions: 0 = east (+x), 1 = south (+y), 2 = west, 3 = north.
pub const DX: [i32; 4] = [1, 0, -1, 0];
pub const DY: [i32; 4] = [0, 1, 0, -1];

pub struct Chain {
    /// Offset of the first vertex in `Topo::verts`.
    pub start: u32,
    /// Number of vertices (unit edges = len - 1). Closed loops repeat the first vertex.
    pub len: u32,
    /// Region to the left / right when walking the chain forward.
    pub left: u32,
    pub right: u32,
    /// True for a loop without any junction.
    pub closed: bool,
    /// Signed shoelace sum of the open polyline (pixel units, y down).
    pub area2: f64,
}

pub struct Contour {
    pub region: u32,
    /// `chain << 1 | backward`.
    pub halves: Vec<u32>,
    /// Signed area; positive for outer contours, negative for holes.
    pub area: f64,
}

pub struct Topo {
    pub w: usize,
    pub h: usize,
    /// Packed grid vertices `x | y << 16`.
    pub verts: Vec<u32>,
    pub chains: Vec<Chain>,
    pub contours: Vec<Contour>,
}

#[inline]
pub fn pack(x: i32, y: i32) -> u32 {
    (x as u32) | ((y as u32) << 16)
}
#[inline]
pub fn unpack(v: u32) -> (i32, i32) {
    ((v & 0xFFFF) as i32, (v >> 16) as i32)
}

struct Grid<'a> {
    w: i32,
    h: i32,
    labels: &'a [u32],
}

impl<'a> Grid<'a> {
    #[inline]
    fn lab(&self, x: i32, y: i32) -> u32 {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            OUTSIDE
        } else {
            self.labels[(y * self.w + x) as usize]
        }
    }
    /// Labels right and left of the unit step from vertex (x, y) in direction d.
    #[inline]
    fn sides(&self, x: i32, y: i32, d: u8) -> (u32, u32) {
        match d {
            0 => (self.lab(x, y), self.lab(x, y - 1)),
            1 => (self.lab(x - 1, y), self.lab(x, y)),
            2 => (self.lab(x - 1, y - 1), self.lab(x - 1, y)),
            _ => (self.lab(x, y - 1), self.lab(x - 1, y - 1)),
        }
    }
    #[inline]
    fn is_boundary(&self, x: i32, y: i32, d: u8) -> bool {
        let (r, l) = self.sides(x, y, d);
        r != l
    }
    #[inline]
    fn degree(&self, x: i32, y: i32) -> u32 {
        let nw = self.lab(x - 1, y - 1);
        let ne = self.lab(x, y - 1);
        let sw = self.lab(x - 1, y);
        let se = self.lab(x, y);
        (nw != ne) as u32 + (sw != se) as u32 + (nw != sw) as u32 + (ne != se) as u32
    }
    /// Unique id of the unit edge leaving (x, y) in direction d, plus whether the
    /// step runs against the edge's canonical (east / south) orientation.
    #[inline]
    fn edge_id(&self, x: i32, y: i32, d: u8) -> (u64, bool) {
        let w = self.w as u64;
        match d {
            0 => ((y as u64) * (w + 1) + x as u64, false),
            2 => ((y as u64) * (w + 1) + (x - 1) as u64, true),
            1 => ((1u64 << 40) | ((y as u64) * (w + 1) + x as u64), false),
            _ => ((1u64 << 40) | (((y - 1) as u64) * (w + 1) + x as u64), true),
        }
    }
}

struct Bits(Vec<u64>);
impl Bits {
    fn new(n: usize) -> Self {
        Bits(vec![0; n / 64 + 1])
    }
    #[inline]
    fn get(&self, i: usize) -> bool {
        self.0[i >> 6] >> (i & 63) & 1 != 0
    }
    #[inline]
    fn set(&mut self, i: usize) {
        self.0[i >> 6] |= 1 << (i & 63);
    }
}

pub fn build(labels: &[u32], w: usize, h: usize) -> Topo {
    let g = Grid { w: w as i32, h: h as i32, labels };
    let stride = w + 1;
    // visited bit per unit edge: horizontal edges first, then vertical ones
    let hcount = stride * (h + 1);
    let mut visited = Bits::new(hcount * 2);
    let bit_of = |id: u64| -> usize {
        if id >> 40 != 0 {
            hcount + (id & ((1u64 << 40) - 1)) as usize
        } else {
            id as usize
        }
    };

    let mut verts: Vec<u32> = Vec::new();
    let mut chains: Vec<Chain> = Vec::new();
    // first / last unit edge of every open chain -> chain << 1 | (chain runs against canonical orientation)
    let mut ends: KeyMap<u32> = KeyMap::default();

    let trace = |x0: i32, y0: i32, d0: u8, closed: bool, visited: &mut Bits, verts: &mut Vec<u32>, chains: &mut Vec<Chain>, ends: &mut KeyMap<u32>| {
        let start = verts.len() as u32;
        let cid = chains.len() as u32;
        let (right, left) = g.sides(x0, y0, d0);
        let (mut x, mut y, mut d) = (x0, y0, d0);
        verts.push(pack(x, y));
        let mut area2 = 0f64;
        let mut first = true;
        loop {
            let (id, neg) = g.edge_id(x, y, d);
            visited.set(bit_of(id));
            let nx = x + DX[d as usize];
            let ny = y + DY[d as usize];
            area2 += (x as f64) * (ny as f64) - (nx as f64) * (y as f64);
            verts.push(pack(nx, ny));
            let at_end = if closed { nx == x0 && ny == y0 } else { g.degree(nx, ny) != 2 };
            if !closed && (first || at_end) {
                ends.insert(id, (cid << 1) | neg as u32);
            }
            first = false;
            x = nx;
            y = ny;
            if at_end {
                break;
            }
            // continue through a degree-2 vertex: left, straight or right (never back)
            let mut found = false;
            for cand in [(d + 3) & 3, d, (d + 1) & 3] {
                if g.is_boundary(x, y, cand) {
                    d = cand;
                    found = true;
                    break;
                }
            }
            debug_assert!(found);
            if !found {
                break;
            }
        }
        chains.push(Chain { start, len: verts.len() as u32 - start, left, right, closed, area2 });
    };

    // open chains start at junctions
    for y in 0..=h as i32 {
        for x in 0..=w as i32 {
            // quick reject: all four surrounding pixels equal
            let deg = g.degree(x, y);
            if deg < 3 {
                continue;
            }
            for d in 0..4u8 {
                if g.is_boundary(x, y, d) {
                    let (id, _) = g.edge_id(x, y, d);
                    if !visited.get(bit_of(id)) {
                        trace(x, y, d, false, &mut visited, &mut verts, &mut chains, &mut ends);
                    }
                }
            }
        }
    }
    // remaining boundary edges belong to junction-free loops
    for y in 0..=h as i32 {
        for x in 0..=w as i32 {
            for d in [0u8, 1u8] {
                if (d == 0 && x >= w as i32) || (d == 1 && y >= h as i32) {
                    continue;
                }
                if g.is_boundary(x, y, d) {
                    let (id, _) = g.edge_id(x, y, d);
                    if !visited.get(bit_of(id)) {
                        trace(x, y, d, true, &mut visited, &mut verts, &mut chains, &mut ends);
                    }
                }
            }
        }
    }
    drop(visited);

    // contours: cycles of half-chains keeping one region on the right
    let mut used = vec![false; chains.len() * 2];
    let mut contours: Vec<Contour> = Vec::new();
    for c in 0..chains.len() {
        for back in 0..2u32 {
            let start = ((c as u32) << 1) | back;
            if used[start as usize] {
                continue;
            }
            let ch = &chains[c];
            let region = if back == 0 { ch.right } else { ch.left };
            if region == OUTSIDE {
                used[start as usize] = true;
                continue;
            }
            let mut halves = Vec::new();
            let mut area2 = 0f64;
            let mut cur = start;
            loop {
                used[cur as usize] = true;
                halves.push(cur);
                let cc = &chains[(cur >> 1) as usize];
                let bw = cur & 1 == 1;
                area2 += if bw { -cc.area2 } else { cc.area2 };
                if cc.closed {
                    break;
                }
                // end vertex and incoming direction
                let s = cc.start as usize;
                let n = cc.len as usize;
                let (pv, ev) = if bw { (verts[s + 1], verts[s]) } else { (verts[s + n - 2], verts[s + n - 1]) };
                let (px, py) = unpack(pv);
                let (ex, ey) = unpack(ev);
                let din: u8 = if ex > px {
                    0
                } else if ey > py {
                    1
                } else if ex < px {
                    2
                } else {
                    3
                };
                let mut next = None;
                for cand in [(din + 1) & 3, din, (din + 3) & 3] {
                    let (r, l) = g.sides(ex, ey, cand);
                    if r == region && l != region {
                        next = Some(cand);
                        break;
                    }
                }
                let Some(cand) = next else { break };
                let (id, neg) = g.edge_id(ex, ey, cand);
                let Some(&val) = ends.get(&id) else { break };
                let chain_neg = val & 1 == 1;
                let nb = if neg == chain_neg { 0 } else { 1 };
                cur = (val & !1) | nb;
                if cur == start || used[cur as usize] {
                    break;
                }
            }
            contours.push(Contour { region, halves, area: area2 * 0.5 });
        }
    }

    Topo { w, h, verts, chains, contours }
}
