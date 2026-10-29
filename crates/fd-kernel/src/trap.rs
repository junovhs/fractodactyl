//! Full-orbit minima from every actual perturbation iterate. BLA/series
//! shortcuts decline for these columns: a visually equivalent escape can still
//! have a materially different late-orbit minimum.
use crate::stripe::{Snap, Trace};

#[derive(Clone, Copy, Debug)]
pub struct TrapParams {
    pub point: [f64; 2],
    /// Line heading in radians; zero is the real axis.
    pub angle: f64,
    /// Signed perpendicular offset from the origin.
    pub offset: f64,
}
impl Default for TrapParams {
    fn default() -> Self {
        Self {
            point: [0.5, 0.5],
            angle: 0.,
            offset: 0.,
        }
    }
}
impl TrapParams {
    pub fn valid(self) -> bool {
        self.point
            .into_iter()
            .chain([self.angle, self.offset])
            .all(f64::is_finite)
    }
    #[cfg(test)]
    fn distances(self, re: f64, im: f64) -> [f64; 2] {
        [
            (re - self.point[0]).hypot(im - self.point[1]),
            (-self.angle.sin() * re + self.angle.cos() * im - self.offset).abs(),
        ]
    }
}
pub(crate) struct OrbitTrace<S> {
    p: TrapParams,
    normal: [f64; 2],
    stripe: S,
    min: [f64; 2],
    at: [u64; 2],
    result: [[f32; 2]; 2],
    last: [f64; 2],
    lower: [f64; 2],
    upper: [f64; 2],
}
impl<S: Trace> OrbitTrace<S> {
    pub(crate) fn new(p: TrapParams, stripe: S) -> Self {
        Self {
            p,
            normal: [-p.angle.sin(), p.angle.cos()],
            stripe,
            min: [f64::INFINITY; 2],
            at: [0; 2],
            result: [[0.; 2]; 2],
            last: [0.; 2],
            lower: [f64::INFINITY; 2],
            upper: [f64::INFINITY; 2],
        }
    }
}
impl<S: Trace> Trace for OrbitTrace<S> {
    const ON: bool = true;
    const ERROR: bool = true;
    #[inline(always)]
    fn uncertainty(&mut self, e: f64) {
        if self.last[0] <= (self.lower[0] + e) * (self.lower[0] + e)
            || self.last[0] <= (self.upper[0] + e) * (self.upper[0] + e)
        {
            let d = self.last[0].sqrt();
            self.lower[0] = self.lower[0].min((d - e).max(0.));
            self.upper[0] = self.upper[0].min(d + e);
        }
        self.lower[1] = self.lower[1].min((self.last[1] - e).max(0.));
        self.upper[1] = self.upper[1].min(self.last[1] + e);
    }
    fn needs_refinement(&self) -> bool {
        (0..2).any(|i| {
            !self.upper[i].is_finite() || self.upper[i] - self.lower[i] > 0.005 * self.lower[i]
        })
    }
    #[inline(always)]
    fn start(&mut self, n: u64) {
        self.stripe.start(n);
    }
    #[inline(always)]
    fn begin(&mut self) {
        self.min = [f64::INFINITY; 2];
        self.at = [0; 2];
        self.result = [[0.; 2]; 2];
        self.lower = [f64::INFINITY; 2];
        self.upper = [f64::INFINITY; 2];
        self.stripe.begin();
    }
    #[inline(always)]
    fn record(&mut self, n: u64, re: f64, im: f64) {
        let dx = re - self.p.point[0];
        let dy = im - self.p.point[1];
        let d2 = dx * dx + dy * dy;
        if d2 < self.min[0] {
            self.min[0] = d2;
            self.at[0] = n;
        }
        let line = (self.normal[0] * re + self.normal[1] * im - self.p.offset).abs();
        self.last = [d2, line];
        if line < self.min[1] {
            self.min[1] = line;
            self.at[1] = n;
        }
        self.stripe.record(n, re, im);
    }
    fn snap(&mut self, s: Snap, landed: u64) {
        self.stripe.snap(s, landed);
    }
    fn rewind(&mut self, n: u64) -> Option<Snap> {
        self.stripe.rewind(n)
    }
    fn finish(&mut self, n: u64, re: f64, im: f64, r2: f64) {
        for i in 0..2 {
            self.result[i] = [
                if i == 0 {
                    self.min[i].sqrt() as f32
                } else {
                    self.min[i] as f32
                },
                self.at[i] as f32 / n.max(1) as f32,
            ];
        }
        self.stripe.finish(n, re, im, r2);
    }
    fn value(&self) -> f32 {
        self.stripe.value()
    }
    fn traps(&self) -> [[f32; 2]; 2] {
        self.result
    }
}

/// Retry only ambiguous minima, using the existing fixed-point orbit engine.
#[allow(clippy::too_many_arguments)]
pub(crate) fn refine(
    view: &fd_samples::View,
    plane: &crate::Plane,
    i: usize,
    j: usize,
    nx: usize,
    max_iter: u64,
    r2: f64,
    p: TrapParams,
) -> [[f32; 2]; 2] {
    use fd_fixed::{limbs_for, Fixed, Float};
    let bits = plane.bits as usize + 128;
    let digits = (bits as f64 * std::f64::consts::LOG10_2).ceil() as usize + 8;
    let h = Float::parse(&view.width, bits)
        .expect("validated width")
        .div(&Float::from_f64(nx as f64, bits));
    let (x, y) = plane.unit_offset(i, j);
    let coordinate = |centre: &str, offset: f64| {
        let c = Float::parse(centre, bits)
            .expect("validated centre")
            .add(&h.mul(&Float::from_f64(offset, bits)));
        Fixed::parse(&c.to_decimal(digits), limbs_for(bits as u64))
            .expect("Mandelbrot coordinate fits fixed point")
    };
    let (cr, ci) = (
        coordinate(&view.center_re, x),
        coordinate(&view.center_im, y),
    );
    let mut trace = OrbitTrace::new(p, crate::stripe::NoTrace);
    trace.begin();
    let (mut n, mut re, mut im) = (0, 0., 0.);
    fd_fixed::orbit(&cr, &ci, max_iter, r2.min(4294967296.), |x, y| {
        n += 1;
        re = x;
        im = y;
        trace.record(n, re, im)
    });
    while n < max_iter && re * re + im * im <= r2 && re * re + im * im > 4294967296. {
        let (x, y) = (re * re - im * im + cr.to_f64(), 2. * re * im + ci.to_f64());
        n += 1;
        re = x;
        im = y;
        trace.record(n, re, im);
    }
    if re * re + im * im > r2 {
        trace.finish(n, re, im, r2);
        trace.traps()
    } else {
        [[0.; 2]; 2]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fd_samples::{Column, ColumnSet, View};
    #[test]
    fn full_orbit_traps_match_direct_iteration_and_decline_incomplete_routes() {
        let view = View {
            center_re: "-0.7".into(),
            center_im: "0.2".into(),
            width: "0.15".into(),
            rotation: 0.,
        };
        let p = crate::Params {
            nx: 16,
            ny: 12,
            ss: 1,
            max_iter: 3000,
            escape_radius: 1e10,
            threads: 2,
            tier: None,
            columns: ColumnSet::of(&[Column::Nu, Column::TrapPoint, Column::TrapLine]),
            stripe: Default::default(),
            trap: TrapParams {
                angle: 0.37,
                offset: 0.12,
                ..Default::default()
            },
        };
        let (header, samples) = crate::render(&view, &p).unwrap();
        let mut escaped = 0;
        for j in 0..p.ny {
            for i in 0..p.nx {
                let k = (j * p.nx + i) as usize;
                if !samples.class[k].escaped() {
                    continue;
                }
                escaped += 1;
                // Independent high-precision recurrence; f64 itself loses the
                // late minimum on some of these chaotic boundary samples.
                let bits = 256;
                let f = |x| fd_fixed::Float::from_f64(x, bits);
                let h = fd_fixed::Float::parse(&view.width, bits)
                    .unwrap()
                    .div(&f(f64::from(p.nx)));
                let c = fd_fixed::Complex::new(
                    fd_fixed::Float::parse(&view.center_re, bits)
                        .unwrap()
                        .add(&h.mul(&f(f64::from(i) + 0.5 - f64::from(p.nx) / 2.))),
                    fd_fixed::Float::parse(&view.center_im, bits)
                        .unwrap()
                        .add(&h.mul(&f(f64::from(p.ny) / 2. - f64::from(j) - 0.5))),
                );
                let mut z = fd_fixed::Complex::zero(bits);
                let mut min = [f64::INFINITY; 2];
                let mut at = [0; 2];
                let mut n = 0;
                loop {
                    n += 1;
                    z = z.sqr().add(&c);
                    let (re, im) = (z.re.to_f64(), z.im.to_f64());
                    for (axis, d) in p.trap.distances(re, im).into_iter().enumerate() {
                        if d < min[axis] {
                            min[axis] = d;
                            at[axis] = n;
                        }
                    }
                    if re * re + im * im > 1e20 || n == p.max_iter {
                        break;
                    }
                }
                for (axis, column) in [
                    samples.trap_point.as_ref().unwrap(),
                    samples.trap_line.as_ref().unwrap(),
                ]
                .into_iter()
                .enumerate()
                {
                    assert!((f64::from(column[k][0]) - min[axis]).abs() < min[axis] * 0.02 + 1e-7);
                    assert!((f64::from(column[k][1]) - at[axis] as f64 / n as f64).abs() < 1e-5);
                }
            }
        }
        assert!(escaped > 20);
        assert_eq!(header.columns, samples.columns());
        // Deep BLA blocks must preserve full-orbit minima, rather than just
        // recording their landing points or the last escape window.
        let row = include_str!("../../../docs/2026-10-20/series-frames/results/frames.txt")
            .lines()
            .find(|l| !l.starts_with('#') && !l.is_empty())
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>();
        let view = View {
            center_re: row[0].into(),
            center_im: row[1].into(),
            width: "1e-17".into(),
            rotation: 0.,
        };
        let p = crate::Params {
            trap: TrapParams::default(),
            ..p
        };
        let plain = crate::render(&view, &p).unwrap().1;
        let orbit = crate::reference(&view, &p).unwrap();
        let dc = crate::bla_dc_max(&view, &p).unwrap();
        let bla = crate::Bla::build(&orbit.0, 1.0 / (1u64 << 50) as f64, dc).unwrap();
        let (_, fast, _, _) = crate::render_bla(&view, &p, orbit, &bla).unwrap();
        for (a, b) in [
            (&plain.trap_point, &fast.trap_point),
            (&plain.trap_line, &fast.trap_line),
        ] {
            for (x, y) in a.as_ref().unwrap().iter().zip(b.as_ref().unwrap()) {
                assert!(
                    (x[0] - y[0]).abs() <= x[0] * 0.02 + 1e-7,
                    "plain {x:?} fast {y:?}"
                );
                assert!((0.0..=1.0).contains(&y[1]));
            }
        }
    }
}
