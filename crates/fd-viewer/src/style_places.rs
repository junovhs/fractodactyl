//! Sample generation for the styling workspace, using the shared CPU renderer.
use fd_fixed::{bits_for_digits, Float};
use fd_kernel::{Bla, Params, StripeParams};
use fd_samples::{Header, Samples, View};
use fd_shade::style::{render::columns, Compiled};
use std::{collections::BTreeMap, time::Instant};

pub const PATH: &str = include_str!("../../../docs/2026-10-20/series-frames/results/frames.txt");
pub const SIZE: [u32; 2] = [320, 180];

pub fn cameras(text: &str) -> Result<Vec<View>, String> {
    let mut views = Vec::new();
    for line in text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.trim().starts_with('#'))
    {
        let f: Vec<_> = line.split_whitespace().collect();
        if f.len() != 3 {
            return Err("camera path needs re im width on each line".into());
        }
        let bits = bits_for_digits(f[0].len().max(f[1].len()).max(f[2].len()));
        Float::parse(f[0], bits)?;
        Float::parse(f[1], bits)?;
        let width: f64 = f[2].parse().map_err(|_| "invalid camera width")?;
        if !width.is_finite() || width <= 0. {
            return Err("preview camera width must be positive and in f64 range".into());
        }
        views.push(View {
            center_re: f[0].into(),
            center_im: f[1].into(),
            width: f[2].into(),
            rotation: 0.,
        });
    }
    if views.is_empty() {
        return Err("camera path is empty".into());
    }
    Ok(views)
}

// SplitMix64: reproducible sampling without an additional dependency.
fn random(state: &mut u64) -> f64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut x = *state;
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

pub fn choose(path: &[View], mut seed: u64) -> View {
    let index = (random(&mut seed) * path.len() as f64) as usize;
    let start = &path[index];
    let end = &path[(index + 1).min(path.len() - 1)];
    let a: f64 = start.width.parse().expect("validated camera width");
    let b: f64 = end.width.parse().expect("validated camera width");
    let t = random(&mut seed);
    let width = (a.ln() * (1. - t) + b.ln() * t).exp();
    let digits = start
        .center_re
        .len()
        .max(start.center_im.len())
        .max((-width.log10()).ceil().max(0.) as usize + 24);
    let bits = bits_for_digits(digits);
    let offset = |coordinate: &str, delta: f64| {
        Float::parse(coordinate, bits)
            .expect("validated coordinate")
            .add(&Float::from_f64(width, bits).mul(&Float::from_f64(delta, bits)))
            .to_decimal(digits)
    };
    View {
        center_re: offset(&start.center_re, (random(&mut seed) - 0.5) * 0.5),
        center_im: offset(&start.center_im, (random(&mut seed) - 0.5) * 0.5),
        width: format!("{width:.17e}"),
        rotation: 0.,
    }
}

pub struct Preview {
    pub header: Header,
    pub samples: Samples,
    pub seconds: f64,
    pub settings: BTreeMap<String, f32>,
}
pub fn sampling_values(
    graph: &str,
    values: &BTreeMap<String, f32>,
) -> Result<BTreeMap<String, f32>, String> {
    Ok(fd_shade::style::Graph::parse(graph)?
        .inputs()?
        .into_iter()
        .filter_map(|(name, input)| {
            if ![
                "stripe_window",
                "stripe_freq",
                "trap_point_re",
                "trap_point_im",
                "trap_angle",
                "trap_offset",
            ]
            .contains(&name.as_str())
            {
                return None;
            }
            if let fd_shade::style::InputValue::Parameter { value, .. } = input {
                Some((name.clone(), values.get(&name).copied().unwrap_or(value)))
            } else {
                None
            }
        })
        .collect())
}
pub fn render(
    view: &View,
    graph: &Compiled,
    settings: BTreeMap<String, f32>,
) -> Result<Preview, String> {
    let started = Instant::now();
    let parameter =
        |name: &str, default: f64| settings.get(name).map_or(default, |v| f64::from(*v));
    let p = Params {
        nx: SIZE[0] * 2,
        ny: SIZE[1] * 2,
        ss: 2,
        max_iter: 100_000,
        escape_radius: 1e10,
        columns: columns(graph),
        threads: std::thread::available_parallelism().map_or(1, |n| n.get().min(4)),
        tier: None,
        trap: fd_kernel::TrapParams {
            point: [
                parameter("trap_point_re", 0.5),
                parameter("trap_point_im", 0.5),
            ],
            angle: parameter("trap_angle", 0.),
            offset: parameter("trap_offset", 0.),
        },

        stripe: StripeParams {
            window: parameter("stripe_window", 16.) as u32,
            freq: parameter("stripe_freq", 5.),
        },
    };
    let orbit = fd_kernel::reference(view, &p)?;
    let (dc, exp) = fd_kernel::bla_dc_bound(view, &p)?;
    let bla = Bla::build_scaled(&orbit.0, fd_kernel::BLA_EPS_MAX, dc, exp)?;
    let (header, samples, _, _) = if let Some((series, use_bla)) =
        fd_kernel::Series::prepare(view, &p, &orbit, Some(&bla), None)?
    {
        fd_kernel::render_series(view, &p, orbit, &series, use_bla.then_some(&bla))?
    } else {
        fd_kernel::render_bla(view, &p, orbit, &bla)?
    };
    Ok(Preview {
        header,
        samples,
        seconds: started.elapsed().as_secs_f64(),
        settings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn random_camera_retains_deep_offsets_and_stays_within_path_frame() {
        let path = cameras(PATH).unwrap();
        for seed in 0..32 {
            let view = choose(&path, seed);
            assert_eq!(view, choose(&path, seed));
            let bits = bits_for_digits(100);
            let re = Float::parse(&view.center_re, bits).unwrap();
            let im = Float::parse(&view.center_im, bits).unwrap();
            let nearest = path.iter().any(|p| {
                let width: f64 = view.width.parse().unwrap();
                let dx = re.sub(&Float::parse(&p.center_re, bits).unwrap()).to_f64();
                let dy = im.sub(&Float::parse(&p.center_im, bits).unwrap()).to_f64();
                dx.abs() <= width * 0.251 && dy.abs() <= width * 0.251
            });
            assert!(nearest);
        }
        assert!(cameras("0 0 0").is_err());
        assert!(cameras("# empty").is_err());
    }
}
