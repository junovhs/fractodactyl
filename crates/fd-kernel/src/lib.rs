//! Sample kernels: perturbation against one reference orbit, with rebasing, writing
//! palette-independent results straight into `fd_samples::Samples` columns.
//!
//! Three numeric tiers, cheapest first; `render` picks the cheapest one whose contract
//! holds for the view (see `view::Tier`):
//! - `pert-f64/1`: f64 reference at the f64-rounded centre, f64 deltas. Only while
//!   rounding the centre moves it by under 1/1024 of a sample.
//! - `pert-fx/1`: fixed-point reference at the exact decimal centre, f64 deltas, down
//!   to sample spacings of 2^-900.
//! - `pert-fx-scaled/1`: fixed-point reference, deltas and derivative carried as f64
//!   times an exact power of two: any depth.
//!
//! Results carry `Evidence::Heuristic`, except escaped samples of the f64/fx tiers when
//! the `Bound` column is requested (`Bounded`, docs/spec/LOD.md). `render_bla` skips runs
//! of steps with a stored BLA table (ACC-01, f64/fx tiers, `bla.rs`). `render_refined`
//! skips supersamples in blocks the screen-space error rule accepts from one sample per
//! pixel (LOD-02). `zone.rs` holds the CPU side of the minibrot-band fast path for views
//! inside a zone (KERN-01): parsing, the coverage gate and the GPU constants; its pixel
//! stages run only as WGSL in fd-cli (CLEA-04).
mod bla;
mod grid;
mod interior;
mod number;
mod reference;
mod refine;
mod sample;
mod series;
mod store;
mod stripe;
mod trap;
pub use trap::TrapParams;
mod view;
mod zone;

pub use bla::{
    Bla, Block, GuardedBla, GuardedBlock, EPS_LIMIT as BLA_EPS_LIMIT, EPS_MAX as BLA_EPS_MAX,
};
pub use grid::{
    bla_dc_bound, bla_dc_max, overlay_escaped, reference, reference_bits, render, render_bla,
    render_bla_masked, render_series, render_stats, render_with, render_with_masked, BlaStats,
    EscapedState, Params, Stats,
};
pub use reference::Reference;
pub use refine::{render_refined, Phase, Refinement, DENSE, FALLBACK, FINAL, PREVIEW, SPARSE};
pub use series::{Series, SeriesConfig};
pub use store::external_escape_ok;
pub use stripe::{StripeParams, MAX_WINDOW as STRIPE_MAX_WINDOW};
pub use view::{Plane, Tier};
pub use zone::{zone_covers, Zone};
