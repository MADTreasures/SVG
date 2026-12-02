//! Desktop command line front end, used for development and testing.

use std::path::PathBuf;
use vektor::{vectorize, Params};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: vektor-cli <input> <output.svg> [--detail f] [--smooth f] [--denoise f] [--no-gradients] [--cutout] [--gap f] [--max-side n] [--lambda f] [--e0 f] [--tol f] [--min-area n] [--corner deg]");
        std::process::exit(2);
    }
    let input = PathBuf::from(&args[0]);
    let output = PathBuf::from(&args[1]);
    let mut p = Params::default();
    let mut max_side = 3500u32;
    let mut i = 2;
    let val = |i: &mut usize| -> f32 {
        *i += 1;
        args[*i].parse().expect("number expected")
    };
    while i < args.len() {
        match args[i].as_str() {
            "--detail" => p.detail = val(&mut i),
            "--smooth" => p.smoothness = val(&mut i),
            "--denoise" => p.denoise = val(&mut i),
            "--no-gradients" => p.gradients = false,
            "--cutout" => p.stacked = false,
            "--gap" => p.gap = val(&mut i),
            "--max-side" => max_side = val(&mut i) as u32,
            "--lambda" => p.lambda = val(&mut i),
            "--e0" => p.e0 = val(&mut i),
            "--tol" => p.tol = val(&mut i),
            "--min-area" => p.min_area = val(&mut i) as i32,
            "--corner" => p.corner_deg = val(&mut i),
            "--sliver" => p.sliver = val(&mut i),
            "--g0" => p.g0 = val(&mut i),
            "--rim" => p.rim = val(&mut i),
            "--corner-radius" => p.corner_radius = val(&mut i),
            "--edge-t" => p.edge_t = val(&mut i),
            other => {
                eprintln!("unknown option {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let img = image::open(&input).expect("cannot read image").to_rgba8();
    let (ow, oh) = (img.width(), img.height());
    let img = if ow.max(oh) > max_side {
        let s = max_side as f32 / ow.max(oh) as f32;
        image::imageops::resize(&img, (ow as f32 * s).round() as u32, (oh as f32 * s).round() as u32, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    p.out_w = ow;
    p.out_h = oh;
    // small images are enlarged inside the engine, up to the same limit
    p.upscale_to = max_side;
    let (w, h) = (img.width() as usize, img.height() as usize);
    let (svg, st) = vectorize(img.as_raw(), w, h, &p, &mut |_| true).expect("vectorize failed");
    std::fs::write(&output, &svg).expect("cannot write output");
    println!(
        "{}x{} (work {}x{})  patches {}  paths {}  nodes {}  gradients {}  {:.2} MB  {} ms",
        ow,
        oh,
        st.work_w,
        st.work_h,
        st.initial_regions,
        st.paths,
        st.nodes,
        st.gradients,
        st.bytes as f64 / 1e6,
        st.millis
    );
}
