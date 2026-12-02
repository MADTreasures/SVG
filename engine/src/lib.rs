//! Vektor engine: converts raster images into clean SVG made of filled shapes
//! with smooth Bezier outlines.

pub mod color;
pub mod filter;
pub mod fit;
pub mod paint;
pub mod resize;
pub mod segment;
pub mod svg;
pub mod topo;

#[cfg(feature = "jni")]
mod jni_api;

use std::time::Instant;

#[derive(Clone, Debug)]
pub struct Params {
    /// 0 (few large shapes) .. 1 (every detail).
    pub detail: f32,
    /// 0 (follow every pixel) .. 1 (very smooth curves).
    pub smoothness: f32,
    /// 0 (off) .. 1 (strong) edge-preserving noise filter before tracing.
    pub denoise: f32,
    /// Fill shapes with linear gradients where the source is shaded.
    pub gradients: bool,
    /// Stack shapes instead of cutting holes.
    pub stacked: bool,
    /// Width in screen pixels of the gap-filler strokes under the shapes (0 = off).
    pub gap: f32,
    /// Turning angle (degrees) treated as a sharp corner.
    pub corner_deg: f32,
    /// Output coordinate system size; 0 = same as the input buffer.
    pub out_w: u32,
    pub out_h: u32,
    /// Input has premultiplied alpha (Android bitmaps).
    pub premultiplied: bool,
    /// Images whose longer side is smaller than this are enlarged (at most 2x)
    /// before tracing, which gives smoother outlines. 0 = never.
    pub upscale_to: u32,
    /// Expert overrides (negative = automatic).
    pub lambda: f32,
    pub e0: f32,
    pub tol: f32,
    pub min_area: i32,
    pub sliver: f32,
    pub edge_t: f32,
    pub g0: f32,
    /// Width (px at 2 MP) of low-contrast rims along strong edges that are merged away.
    pub rim: f32,
    /// Blurred corners are rebuilt as sharp points within this distance (px at 2 MP).
    pub corner_radius: f32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            detail: 0.7,
            smoothness: 0.5,
            denoise: 0.3,
            gradients: true,
            stacked: true,
            gap: 2.0,
            corner_deg: 55.0,
            out_w: 0,
            out_h: 0,
            premultiplied: false,
            upscale_to: 0,
            lambda: -1.0,
            e0: -1.0,
            tol: -1.0,
            min_area: -1,
            sliver: 2.2,
            edge_t: 0.04,
            g0: -1.0,
            rim: 2.4,
            corner_radius: 1.6,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub paths: u32,
    pub nodes: u32,
    pub gradients: u32,
    pub bytes: u32,
    pub millis: u32,
    pub work_w: u32,
    pub work_h: u32,
    pub initial_regions: u32,
}

#[derive(Debug)]
pub enum Error {
    Cancelled,
    BadInput(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Cancelled => write!(f, "cancelled"),
            Error::BadInput(m) => write!(f, "bad input: {m}"),
        }
    }
}

/// Vectorize an RGBA8 image. `progress` receives 0..1 and returns `false` to cancel.
pub fn vectorize(rgba: &[u8], w: usize, h: usize, params: &Params, progress: &mut dyn FnMut(f32) -> bool) -> Result<(String, Stats), Error> {
    if w == 0 || h == 0 || w > 32000 || h > 32000 {
        return Err(Error::BadInput("unsupported image size"));
    }
    if rgba.len() < w * h * 4 {
        return Err(Error::BadInput("pixel buffer too small"));
    }
    let verbose = std::env::var_os("VEKTOR_VERBOSE").is_some();
    let t0 = Instant::now();
    let mut last = Instant::now();
    let mut lap = |name: &str| {
        if verbose {
            eprintln!("  {:<12} {:>6} ms", name, last.elapsed().as_millis());
        }
        last = Instant::now();
    };
    if !progress(0.02) {
        return Err(Error::Cancelled);
    }

    // the SVG keeps the coordinate system of the image that was passed in
    let out_w = if params.out_w > 0 { params.out_w } else { w as u32 };
    let out_h = if params.out_h > 0 { params.out_h } else { h as u32 };
    let factor = if params.upscale_to > 0 { (params.upscale_to as f32 / w.max(h) as f32).min(2.0) } else { 1.0 };
    let enlarged: Option<Vec<u8>> = if factor >= 1.2 {
        let nw = ((w as f32 * factor).round() as usize).max(w);
        let nh = ((h as f32 * factor).round() as usize).max(h);
        let buf = resize::upscale(&rgba[..w * h * 4], w, h, nw, nh);
        Some(buf)
    } else {
        None
    };
    let (rgba, w, h): (&[u8], usize, usize) = match &enlarged {
        Some(buf) => {
            let nw = ((w as f32 * factor).round() as usize).max(w);
            let nh = ((h as f32 * factor).round() as usize).max(h);
            (&buf[..], nw, nh)
        }
        None => (rgba, w, h),
    };
    lap("upscale");

    let mut img = color::to_lab(rgba, w, h, params.premultiplied);
    lap("lab");
    if params.denoise > 0.01 {
        filter::bilateral(&mut img, params.denoise);
        lap("denoise");
    }
    if !progress(0.12) {
        return Err(Error::Cancelled);
    }

    // resolution-independent scale: 1.0 for a 2 megapixel image
    let res = ((w * h) as f32 / 2.0e6).sqrt().clamp(0.25, 4.0);
    let detail = params.detail.clamp(0.0, 1.0);
    // lambda from 0.03 (coarse) down to 0.0004 (fine), log scale
    let lambda = if params.lambda >= 0.0 { params.lambda } else { 0.03 * (0.0004f32 / 0.03).powf(detail) * res };
    let min_area = if params.min_area >= 0 { params.min_area as u32 } else { ((2.0 + 30.0 * (1.0 - detail).powi(2)) * res * res).round().max(2.0) as u32 };
    let sp = segment::SegParams {
        tau_pix: 0.012,
        tau_mean: 0.02,
        lambda,
        e0: if params.e0 > 0.0 { params.e0 } else { 0.04 },
        g0: if params.g0 > 0.0 { params.g0 } else if params.gradients { 0.3 } else { 1.0 },
        rim_width: params.rim * res.max(1.0),
        linear: params.gradients,
        grad_scale: 24.0 * res,
        min_area,
        sliver_width: params.sliver * res.max(1.0),
        edge_t: params.edge_t,
    };
    let seg = {
        let mut sub = |f: f32| progress(0.12 + 0.5 * f);
        segment::segment(&img, &sp, &mut sub).map_err(|_| Error::Cancelled)?
    };
    lap("segment");
    if !progress(0.64) {
        return Err(Error::Cancelled);
    }

    let topo = topo::build(&seg.labels, w, h);
    lap("topology");
    if !progress(0.72) {
        return Err(Error::Cancelled);
    }

    // smoothness: tighter or looser curve fit, more or fewer corners
    let smooth = params.smoothness.clamp(0.0, 1.0);
    let tol = if params.tol > 0.0 { params.tol } else { 0.2 + 1.0 * smooth };
    let corner_deg = if params.corner_deg >= 179.0 { params.corner_deg } else { (params.corner_deg + 30.0 * (smooth - 0.5)).clamp(30.0, 120.0) };
    let fp = fit::FitParams {
        tol,
        line_tol: (tol * 0.6).min(0.5),
        corner_deg,
        subpixel: true,
        smooth: 0.15 + 0.35 * smooth,
        corner_radius: params.corner_radius * res.max(1.0),
        corners: params.corner_deg < 179.0,
        smooth_passes: 1 + (smooth * 2.5) as u32,
    };
    let geoms = fit::fit_chains(&topo, &seg.labels, &seg.regions, &img, &fp);
    lap("fit");
    if !progress(0.86) {
        return Err(Error::Cancelled);
    }

    let paints = paint::compute_paints(rgba, params.premultiplied, w, h, &seg.labels, seg.regions.len(), params.gradients, sp.grad_scale);
    lap("paint");
    if let Some(path) = std::env::var_os("VEKTOR_DEBUG_SEG") {
        // development aid: dump the segmentation painted with the fitted fills (binary PPM)
        let mut buf = format!("P6\n{} {}\n255\n", w, h).into_bytes();
        for y in 0..h {
            for x in 0..w {
                let c = svg::paint_at(&paints[seg.labels[y * w + x] as usize], x as f32 + 0.5, y as f32 + 0.5);
                buf.extend_from_slice(&[c[0].round() as u8, c[1].round() as u8, c[2].round() as u8]);
            }
        }
        let _ = std::fs::write(path, buf);
    }
    let precision = if out_w.max(out_h) as f32 / w.max(h) as f32 > 1.5 { 1 } else { 2 };
    let svgp = svg::SvgParams { out_w, out_h, precision, stacked: params.stacked, gap: params.gap };
    let (text, st) = svg::write_svg(&topo, &geoms, &seg.regions, &paints, &svgp);
    lap("svg");
    progress(1.0);
    let stats = Stats {
        paths: st.paths,
        nodes: st.nodes,
        gradients: st.gradients,
        bytes: text.len() as u32,
        millis: t0.elapsed().as_millis() as u32,
        work_w: w as u32,
        work_h: h as u32,
        initial_regions: seg.initial_regions as u32,
    };
    Ok((text, stats))
}
