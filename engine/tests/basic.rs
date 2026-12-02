//! Robustness tests: degenerate inputs must never panic and always yield valid SVG.

use vektor::{vectorize, Params};

fn run(rgba: &[u8], w: usize, h: usize, p: &Params) -> (String, vektor::Stats) {
    let (svg, st) = vectorize(rgba, w, h, p, &mut |_| true).expect("vectorize");
    assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""), "header");
    assert!(svg.trim_end().ends_with("</svg>"), "footer");
    assert_eq!(svg.matches("<path").count() >= st.paths as usize, true);
    // every path is closed or a gap-filler stroke; no NaN ever reaches the output
    assert!(!svg.contains("NaN") && !svg.contains("inf"), "non-finite number in output");
    (svg, st)
}

fn solid(w: usize, h: usize, c: [u8; 4]) -> Vec<u8> {
    let mut v = Vec::with_capacity(w * h * 4);
    for _ in 0..w * h {
        v.extend_from_slice(&c);
    }
    v
}

#[test]
fn tiny_images() {
    for (w, h) in [(1, 1), (2, 1), (1, 3), (2, 2), (3, 3), (5, 4), (7, 1)] {
        let img = solid(w, h, [200, 30, 30, 255]);
        let (svg, st) = run(&img, w, h, &Params::default());
        assert_eq!(st.paths, 1, "{w}x{h}: {svg}");
    }
}

#[test]
fn checkerboard_pixels() {
    // worst case topology: every vertex is a 4-way junction
    let (w, h) = (16, 12);
    let mut img = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let c = if (x + y) % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] };
            img.extend_from_slice(&c);
        }
    }
    let p = Params { detail: 1.0, denoise: 0.0, min_area: 0, lambda: 0.0, ..Params::default() };
    let (_, st) = run(&img, w, h, &p);
    assert_eq!(st.paths as usize, w * h);
}

#[test]
fn two_halves_share_a_straight_edge() {
    let (w, h) = (64, 48);
    let mut img = Vec::new();
    for _y in 0..h {
        for x in 0..w {
            img.extend_from_slice(if x < 32 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
        }
    }
    for stacked in [true, false] {
        let p = Params { stacked, ..Params::default() };
        let (svg, st) = run(&img, w, h, &p);
        assert_eq!(st.paths, 2);
        assert!(svg.contains("fill=\"#f00\"") && svg.contains("fill=\"#00f\""), "{svg}");
        // straight edges come out as lines, not curves
        assert!(!svg.contains('c'.to_string().as_str()) || !svg.split("id=\"shapes\"").nth(1).unwrap().contains("c"), "{svg}");
    }
}

#[test]
fn circle_is_smooth_and_compact() {
    let (w, h) = (200, 200);
    let mut img = Vec::new();
    for y in 0..h {
        for x in 0..w {
            // anti-aliased disc, radius 70
            let d = (((x as f32 - 99.5).powi(2) + (y as f32 - 99.5).powi(2)).sqrt() - 70.0).clamp(-0.5, 0.5) + 0.5;
            let v = (255.0 * d) as u8;
            img.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let (svg, st) = run(&img, w, h, &Params { gradients: false, ..Params::default() });
    assert_eq!(st.paths, 2, "{svg}");
    // a circle needs only a handful of cubic segments
    assert!(st.nodes <= 24, "too many nodes: {}", st.nodes);
}

#[test]
fn transparency_is_preserved() {
    let (w, h) = (80, 60);
    let mut img = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let inside = x > 20 && x < 60 && y > 15 && y < 45;
            img.extend_from_slice(if inside { &[10, 160, 90, 255] } else { &[0, 0, 0, 0] });
        }
    }
    let (svg, st) = run(&img, w, h, &Params::default());
    // only the opaque square is drawn; the transparent surround produces no shape
    assert_eq!(st.paths, 1, "{svg}");
    assert!(svg.contains("fill=\"#0aa05a\""), "{svg}");
}

#[test]
fn transparent_hole_is_cut_out_even_when_stacking() {
    let (w, h) = (80, 80);
    let mut img = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let hole = x > 30 && x < 50 && y > 30 && y < 50;
            img.extend_from_slice(if hole { &[0, 0, 0, 0] } else { &[200, 200, 0, 255] });
        }
    }
    let (svg, st) = run(&img, w, h, &Params { stacked: true, ..Params::default() });
    assert_eq!(st.paths, 1);
    let shapes = svg.split("id=\"shapes\"").nth(1).unwrap();
    // outer contour + hole contour = two sub-paths
    assert_eq!(shapes.matches('M').count(), 2, "{svg}");
}

#[test]
fn noise_does_not_explode() {
    let (w, h) = (160, 120);
    let mut s = 12345u32;
    let mut img = Vec::new();
    for _ in 0..w * h {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        img.extend_from_slice(&[(s >> 24) as u8, (s >> 16) as u8, (s >> 8) as u8, 255]);
    }
    for detail in [0.0, 0.5, 1.0] {
        let (_, st) = run(&img, w, h, &Params { detail, ..Params::default() });
        assert!(st.paths >= 1);
    }
}

#[test]
fn cancellation_is_reported() {
    let img = solid(64, 64, [1, 2, 3, 255]);
    let r = vectorize(&img, 64, 64, &Params::default(), &mut |_| false);
    assert!(matches!(r, Err(vektor::Error::Cancelled)));
}

#[test]
fn output_size_scales_coordinates() {
    let img = solid(10, 10, [9, 9, 9, 255]);
    let p = Params { out_w: 1000, out_h: 1000, ..Params::default() };
    let (svg, _) = run(&img, 10, 10, &p);
    assert!(svg.contains("viewBox=\"0 0 1000 1000\""));
    assert!(svg.contains("d=\"M0 0h1000v1000h-1000z\""), "{svg}");
    assert!(!svg.contains("id=\"gap\""), "nothing to fill for a single shape: {svg}");
}

#[test]
fn small_images_are_enlarged_internally_but_keep_their_coordinates() {
    let (w, h) = (60, 40);
    let mut img = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let inside = (x as i32 - 30).pow(2) + (y as i32 - 20).pow(2) < 144;
            img.extend_from_slice(if inside { &[255, 255, 255, 255] } else { &[0, 0, 0, 255] });
        }
    }
    let p = Params { upscale_to: 1000, gradients: false, ..Params::default() };
    let (svg, st) = run(&img, w, h, &p);
    assert_eq!((st.work_w, st.work_h), (120, 80));
    assert!(svg.contains("viewBox=\"0 0 60 40\""), "{svg}");
    assert_eq!(st.paths, 2);
}

#[test]
fn enlarging_keeps_flat_colors_and_size() {
    let src = solid(7, 5, [10, 200, 30, 255]);
    let out = vektor::resize::upscale(&src, 7, 5, 13, 10);
    assert_eq!(out.len(), 13 * 10 * 4);
    assert!(out.chunks(4).all(|p| p == [10, 200, 30, 255]));
}
