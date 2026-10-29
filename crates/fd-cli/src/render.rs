//! `fd render`: compute samples and write a `.fds` file. No colour happens here.
use crate::args::Args;
use fd_kernel::{
    render_bla, render_refined, render_with, zone_covers, BlaStats, Params, Refinement, Stats,
    StripeParams, Tier, Zone, FINAL,
};
use fd_samples::{write, Column, ColumnSet, View};
use std::io::BufWriter;
use std::time::Instant;

/// Flags shared by `fd render` and `fd bench`.
pub(crate) const FLAGS: [&str; 16] = [
    "re",
    "im",
    "width",
    "size",
    "ss",
    "iter",
    "columns",
    "threads",
    "rotation",
    "kernel",
    "o",
    "stripe-window",
    "stripe-freq",
    "trap-point",
    "trap-angle",
    "trap-offset",
];

pub(crate) fn run(argv: &[String]) -> Result<(), String> {
    let known: Vec<&str> = FLAGS
        .iter()
        .copied()
        .chain([
            "store",
            "orbit",
            "bla",
            "refine",
            "max-px",
            "zone",
            "gpu-kernel",
            "gpu-perturb",
        ])
        .collect();
    let a = Args::parse(argv, &known)?;
    // The wgpu zone kernel (CLEA-04), chosen by zone_gpu::choose unless named. f32only
    // is the only GPU kernel for extended-range zones.
    let kernel_flag = a.str("gpu-kernel");
    if let Some(value) = kernel_flag {
        crate::zone_gpu::Kernel::parse(value)?;
    }
    if kernel_flag.is_some() && a.str("zone").is_none() {
        return Err("--gpu-kernel requires --zone".into());
    }
    let gpu_perturb = crate::perturb_gpu::enabled(a.str("gpu-perturb"))?;
    let out = a.need("o")?;
    let (view, p) = job(&a)?;
    if (p.columns.has(Column::Stripe) || p.columns.needs_trap())
        && (gpu_perturb || a.str("zone").is_some() || a.str("refine").is_some())
    {
        return Err(
            "the stripe column comes from the CPU perturbation kernel: not with --zone, --refine or --gpu-perturb"
                .into(),
        );
    }
    // `--orbit ID`: a stored reference orbit for this exact centre instead of computing it.
    let orbit = match a.str("orbit") {
        Some(id) => Some(crate::orbit::load(&crate::chunk::store(&a)?, id, &view)?),
        None => None,
    };
    // `--bla ID`: a stored BLA table and the orbit it names (ATLAS.md "BLA tables"),
    // loaded (verified and decoded) before the render clock starts, like `--orbit`.
    let load = Instant::now();
    let table = match a.str("bla") {
        Some(_) if a.str("refine").is_some() => return Err("--refine does not take --bla".into()),
        Some(id) => {
            let (r, bits, table, oid) =
                crate::orbit::load_bla(&crate::chunk::store(&a)?, id, &view)?;
            if a.str("orbit").is_some_and(|o| o != oid.to_string()) {
                return Err(format!(
                    "BLA table {id} was built over orbit {oid}, not --orbit"
                ));
            }
            Some(((r, bits), table))
        }
        None => None,
    };
    // `--zone FILE` (KERN-01): the minibrot-band fast path on the wgpu zone kernel when
    // the zone covers the view, otherwise the perturbation kernel as without it.
    let zone = match a.str("zone") {
        Some(_)
            if a.str("bla").is_some() || a.str("orbit").is_some() || a.str("refine").is_some() =>
        {
            return Err("--zone does not take --bla, --orbit or --refine".into())
        }
        Some(f) => {
            let z = Zone::load(f)?;
            if zone_covers(&view, &p, &z)? {
                Some(z)
            } else {
                eprintln!(
                    "fd: the zone does not cover this view; rendering with the perturbation kernel"
                );
                None
            }
        }
        None => None,
    };
    let load_seconds = load.elapsed().as_secs_f64();
    let threads = p.threads;
    let t = Instant::now();
    let mut bla = None;
    // A frame the wgpu zone kernel declines renders with the perturbation kernel.
    let zone_frame = match &zone {
        Some(z) => {
            let mut gpu = Some(crate::zone_gpu::Renderer::new(crate::zone_gpu::choose(
                kernel_flag,
                z,
            )?));
            crate::zone_gpu::render_zone_frame(&mut gpu, &view, &p, z)
        }
        None => None,
    };
    let perturb_frame = if gpu_perturb
        && zone_frame.is_none()
        && a.str("refine").is_none()
        && table.is_none()
        && a.str("zone").is_none()
    {
        Some(if a.str("gpu-perturb") == Some("bla") {
            crate::perturb_gpu::render_bla(&view, &p, orbit.clone())?
        } else {
            crate::perturb_gpu::render(&view, &p, orbit.clone())?
        })
    } else {
        if gpu_perturb {
            eprintln!("fd gpu-perturb: explicit zone/BLA/refine route takes precedence");
        }
        None
    };
    // `--refine B`: progressive refinement in B x B pixel blocks (docs/spec/LOD.md).
    let (header, samples, refined) = match (a.str("refine"), table) {
        _ if zone_frame.is_some() => {
            let (h, s) = zone_frame.unwrap();
            (h, s, None)
        }
        _ if perturb_frame.is_some() => {
            let (h, s, _) = perturb_frame.unwrap();
            (h, s, None)
        }
        (None, Some((orbit, table))) => {
            let (h, s, st, b) = render_bla(&view, &p, orbit, &table)?;
            bla = Some((st, b));
            (h, s, None)
        }
        (None, None) => render_with(&view, &p, orbit).map(|(h, s, _)| (h, s, None))?,
        (Some(_), _) if orbit.is_some() => return Err("--refine does not take --orbit".into()),
        (Some(_), _) => {
            let max_px = a.num("max-px", fd_samples::lod::FINAL_PX)?;
            let (h, s, st, r) = render_refined(&view, &p, a.num("refine", 0)?, max_px)?;
            (h, s, Some((st.iterations, max_px, r)))
        }
    };
    let secs = t.elapsed().as_secs_f64();
    let file = std::fs::File::create(out).map_err(|e| format!("{out}: {e}"))?;
    write(BufWriter::new(file), &header, &samples).map_err(|e| format!("{out}: {e}"))?;
    let bytes = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
    println!(
        "{out}: {}x{} samples, {}, {threads} threads, {secs:.3} s, {bytes} bytes",
        p.nx, p.ny, header.kernel
    );
    if let Some((iterations, max_px, r)) = refined {
        report(&r, max_px, iterations, samples.class.len() as u64);
    }
    if let Some((st, b)) = bla {
        report_bla(&st, &b, samples.class.len() as u64, load_seconds);
    }
    Ok(())
}

/// BLA work: blocks taken, steps they replaced, how much stayed on the plain per-step
/// fallback, and the first-order shift estimate (DEC-10; ATLAS.md "BLA tables").
fn report_bla(st: &Stats, b: &BlaStats, samples: u64, load_seconds: f64) {
    let equivalent = st.iterations - b.blocks + b.skipped;
    let frac = |x: u64, of: u64| if of == 0 { 0.0 } else { x as f64 / of as f64 };
    println!("bla.load_seconds {load_seconds:.6}");
    println!("bla.blocks {}", b.blocks);
    println!("bla.skipped {}", b.skipped);
    println!("iterations {}", st.iterations);
    println!("iterations.equivalent {equivalent}");
    println!("skip_fraction {:.6}", frac(b.skipped, equivalent));
    println!("speedup.iterations {:.3}", frac(equivalent, st.iterations));
    println!(
        "fallback.iteration_fraction {:.6}",
        frac(equivalent - b.skipped, equivalent)
    );
    // Closed-form interior samples ran no iteration: neither BLA nor fallback.
    println!("closed_form.samples {}", b.closed_form_samples);
    println!("fallback.samples {}", b.fallback_samples);
    println!(
        "fallback.sample_fraction {:.6}",
        frac(b.fallback_samples, samples - b.closed_form_samples)
    );
    match b.shift_px {
        Some(px) => println!("bla.shift_px.max {px:e}"),
        None => println!("bla.shift_px.max untracked"),
    }
}

/// Work per phase and each block's phase mask (final or fallback).
fn report(r: &Refinement, max_px: f64, iterations: u64, full: u64) {
    let finals = r.mask.iter().filter(|&&m| m & FINAL != 0).count();
    println!(
        "refine block_px {} max_px {max_px} blocks {}",
        r.block_px,
        r.mask.len()
    );
    for (name, ph) in [
        ("preview", r.preview),
        ("sparse", r.sparse),
        ("dense", r.dense),
    ] {
        println!(
            "phase {name} blocks {} samples {} iterations {}",
            ph.blocks, ph.samples, ph.iterations
        );
    }
    let samples = r.preview.samples + r.sparse.samples + r.dense.samples;
    println!(
        "blocks.final {finals}
blocks.fallback {}",
        r.mask.len() - finals
    );
    println!(
        "samples {samples}
full_samples {full}
skipped_samples {}
iterations {iterations}",
        full - samples
    );
    for (k, m) in r.mask.iter().enumerate() {
        let end = if m & FINAL != 0 { "final" } else { "fallback" };
        println!("block {} {} mask {m} {end}", k % r.blocks_x, k / r.blocks_x);
    }
}

/// The view and render parameters named by the shared flags.
pub(crate) fn job(a: &Args) -> Result<(View, Params), String> {
    let (re, im) = match a.positional.as_slice() {
        [re, im] if a.str("re").is_none() && a.str("im").is_none() => (re.as_str(), im.as_str()),
        [] => (a.need("re")?, a.need("im")?),
        _ => return Err("supply RE IM or --re RE --im IM".into()),
    };
    let view = View {
        center_re: re.into(),
        center_im: im.into(),
        width: a.need("width")?.into(),
        rotation: a.num("rotation", 0.0)?,
    };
    Ok((view, params(a)?))
}

/// The render parameters named by the shared flags other than the view's.
pub(crate) fn params(a: &Args) -> Result<Params, String> {
    let (w, h) = size(a.str("size").unwrap_or("640x360"))?;
    let ss: u32 = a.num("ss", 1)?;
    let threads = a.num(
        "threads",
        std::thread::available_parallelism().map_or(1, |n| n.get()),
    )?;
    Ok(Params {
        nx: w * ss,
        ny: h * ss,
        ss,
        max_iter: a.num("iter", 100_000)?,
        escape_radius: 1e10,
        columns: columns(a.str("columns").unwrap_or("nu,de,normal"))?,
        threads,
        tier: tier(a.str("kernel").unwrap_or("auto"))?,
        trap: trap(a)?,

        stripe: stripe(a)?,
    })
}

/// `--stripe-window K --stripe-freq k` (STYL-09; defaults 16 and 5).
pub(crate) fn stripe(a: &Args) -> Result<StripeParams, String> {
    let d = StripeParams::default();
    Ok(StripeParams {
        window: a.num("stripe-window", d.window)?,
        freq: a.num("stripe-freq", d.freq)?,
    })
}

pub(crate) fn trap(a: &Args) -> Result<fd_kernel::TrapParams, String> {
    let point = a
        .str("trap-point")
        .unwrap_or("0.5,0.5")
        .split(',')
        .map(|v| {
            v.parse::<f64>()
                .map_err(|_| "--trap-point expects RE,IM".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    if point.len() != 2 {
        return Err("--trap-point expects RE,IM".into());
    }
    let p = fd_kernel::TrapParams {
        point: [point[0], point[1]],
        angle: a.num("trap-angle", 0.)?,
        offset: a.num("trap-offset", 0.)?,
    };
    if !p.valid() {
        return Err("orbit-trap parameters must be finite".into());
    }
    Ok(p)
}

pub(crate) fn size(s: &str) -> Result<(u32, u32), String> {
    let bad = || format!("--size: expected WxH, got {s:?}");
    let (w, h) = s.split_once('x').ok_or_else(bad)?;
    match (w.parse(), h.parse()) {
        (Ok(w), Ok(h)) if w > 0 && h > 0 => Ok((w, h)),
        _ => Err(bad()),
    }
}

fn tier(s: &str) -> Result<Option<Tier>, String> {
    match s {
        "auto" => Ok(None),
        "f64" => Ok(Some(Tier::F64)),
        "fx" => Ok(Some(Tier::Fixed)),
        "scaled" => Ok(Some(Tier::Scaled)),
        _ => Err(format!(
            "--kernel: expected auto, f64, fx or scaled, got {s:?}"
        )),
    }
}

/// `--columns a,b,...`; a leading `+` adds to the default `nu,de,normal`.
pub(crate) fn columns(s: &str) -> Result<ColumnSet, String> {
    let (start, list) = match s.strip_prefix('+') {
        Some(rest) => (columns("nu,de,normal")?, rest),
        None => (ColumnSet::of(&[Column::Class]), s),
    };
    list.split(',')
        .filter(|c| !c.is_empty())
        .try_fold(start, |set, c| {
            if c == "trap" {
                return Ok(set.with(Column::TrapPoint).with(Column::TrapLine));
            }
            let col = match c {
                "nu" => Column::Nu,
                "de" => Column::De,
                "normal" => Column::Normal,
                "bound" => Column::Bound,
                "stripe" => Column::Stripe,
                "trap_point" => Column::TrapPoint,
                "trap_line" => Column::TrapLine,
                _ => {
                    return Err(format!(
                        "--columns: unknown column {c:?} (nu, de, normal, bound, stripe)"
                    ))
                }
            };
            Ok(set.with(col))
        })
}
