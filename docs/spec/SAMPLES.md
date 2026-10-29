# Sample file format (`.fds`) — v1.2

Palette-independent renderer output (BASE-01, DEC-07). A render writes mathematical
results once; any number of appearance passes read them without recomputing anything.
Code: `crates/fd-samples` (schema + codec, no dependencies).

## Design rules

- **Math only.** No colour, palette, lighting or gamma ever enters this file.
- **Structure-of-arrays.** One dense array per quantity. A consumer reads only the
  columns it uses (the reader seeks straight to them); a producer computes and stores
  only the columns requested. Example: `--columns de,normal` skips `nu` entirely, and
  `--columns nu` also lets the kernel skip the `dz/dc` derivative.
- **Canonical bytes.** Little-endian, fixed field order, explicit zero padding, no host
  struct layout. The same samples always encode to the same bytes, so a later
  content-addressed store (ATLA-01) can hash them directly.
- **Uncertainty is explicit.** "Ran out of iterations" is never written as "inside".
- **Exact view.** Coordinates are kept as the decimal strings given, never rounded
  through a float, because a deep reference may need thousands of bits.

## Layout

All sections start on an 8-byte boundary; padding bytes are zero.

| Offset | Type | Field |
|---:|---|---|
| 0 | `[u8; 8]` | magic `FDSAMPLE` |
| 8 | `u16` | major version (`1`) — a reader refuses other majors |
| 10 | `u16` | minor version (`2`; `1` added stripe, `2` added orbit traps) — additive changes only |
| 12 | `u32` | column bitmask (below); bit 0 must be set |
| 16 | `u32` | `nx`: samples per row |
| 20 | `u32` | `ny`: rows |
| 24 | `u32` | `ss`: samples per output pixel per axis; `nx`, `ny` divisible by it |
| 28 | `u32` | reserved, 0 |
| 32 | `u64` | `max_iter` |
| 40 | `f64` | escape radius |
| 48 | `f64` | rotation, radians counter-clockwise |
| 56 | str | centre real part (decimal) |
| … | str | centre imaginary part (decimal) |
| … | str | grid width in the complex plane (decimal) |
| … | str | kernel id and numeric contract, e.g. `pert-f64/1` |

`str` = `u16` byte length + UTF-8 bytes. The header is then padded to 8 bytes, and the
columns follow in bit order, each `nx * ny` elements padded to 8 bytes. Sample `k` is
row `j = k / nx`, column `i = k % nx`. Column offsets are implied by the bitmask, so
there is no directory to keep consistent. New columns always take higher bits, so
older readers still find every column they know at the same offset.

## Sample positions

Sample `(i, j)` is at `c = centre + e^{i·rotation} · h · (x − i·y)` with
`x = i + 0.5 − nx/2`, `y = j + 0.5 − ny/2`, `h = width / nx`. Row `j` grows downward on
screen and the imaginary axis points up. Output pixel `(px, py)` is the `ss × ss` block
of samples starting at `(px·ss, py·ss)`. Exact dyadic tile addresses (ADDR-01) are a
separate, axis-aligned form: see ADDRESS.md.

## Columns

| Bit | Name | Type | Bytes | Meaning |
|---:|---|---|---:|---|
| 0 | `class` | `u8` | 1 | always present; see below |
| 1 | `nu` | `f64` | 8 | smooth escape value `n + 1 − log2(log2 |z_n|)` |
| 2 | `de` | `f32` | 4 | exterior distance estimate `2|z_n| ln|z_n| / |∂z_n/∂c|`, in output pixels |
| 3 | `normal` | `u16` | 2 | screen-space angle of `z_n / (∂z_n/∂c)`, in turns × 65536 (x right, y down) |
| 4 | `bound` | `f32` | 4 | absolute error bound on `nu`; only with evidence ≥ Bounded (0 otherwise; LOD.md) |
| 5 | `stripe` | `f32` | 4 | stripe average: mean of `0.5 + 0.5 sin(k arg z_i)` over the last `K` iterates up to `z_n`, interpolated with `1 − log2(ln|z_n| / ln R)` from the window ending at `z_{n−1}` (minor 1; STYL-09) |
| 6 | `trap_point` | `[f32; 2]` | 8 | full-orbit minimum distance to the configured point, and its iteration fraction `n_min/n_escape` |
| 7 | `trap_line` | `[f32; 2]` | 8 | full-orbit minimum perpendicular distance to the configured line, and its iteration fraction |

`--columns +trap` requests both trap channels. Iterates run from `z_1` through the
escape iterate, excluding the trivial `z_0=0`. Non-escaped samples contain zeros.
Defaults: point `(0.5,0.5)`, line the real axis. `--trap-point RE,IM`,
`--trap-angle RADIANS` and `--trap-offset DISTANCE` configure them; the line distance
is `abs(-sin(angle)*Re(z) + cos(angle)*Im(z) - offset)`. Traps currently require
full CPU perturbation: series and BLA stepping decline rather than omit iterates.
An interval guard tracks uncertainty in the minima and retries sensitive samples
through the shared fixed-point orbit engine. This can cost substantially more than
rendering without traps; a visually correct escape alone does not validate its
minimum over the entire orbit.
The trap values are mathematical orbit coordinates, not distances in output pixels.

`n` is the number of iterations taken when `|z_n|` first exceeds the escape radius.
`nu`, `de` and `normal` are meaningful only for `Escaped` samples; writers store 0
for the others. `nu` is `f64` because deep zooms reach millions of iterations, where
`f32` would leave too few bits for the fractional part. `de` and `normal` drive shading
only, so `f32` and a 16-bit angle (≈1e-4 rad) are well below what a pixel can show.
The v0 columns together cost 15 bytes per sample (19 with `stripe`); omitted columns cost nothing.

The `de` value is the standard derivative estimate. Asymptotically the true distance
lies within `[de/4, de]`, but in floating point it is a **heuristic**: it may guide
refinement, never certify that a pixel misses the set (docs/research/10-6-26/02).

### Class byte

| Bits | Field | Values |
|---|---|---|
| 0–1 | kind | 0 `Escaped`, 1 `Interior`, 2 `Unresolved` (budget ran out), 3 invalid |
| 2–3 | evidence | 0 `Heuristic` (plain floating point, no bound), 1 `Bounded` (see `bound`), 2 `Certified` (classification proven), 3 invalid |
| 4–7 | reserved | 0 |

Evidence follows the certification hierarchy in docs/research/10-6-26/02. A reader rejects
invalid class bytes.

## Producers

| Kernel id | Contract |
|---|---|
| `pert-f64/1` | Perturbation with rebasing against one f64 reference orbit at the f64-rounded centre (at most 2^20 points; past the end a sample rebases to `Z_0`). Used only while rounding the centre moves it by under 1/1024 of a sample. Interior: closed-form main cardioid/period-2 bulb test, then a Brent near-return check. A save point that falls where the delta is below `RESOLVABLE |z|` (inside a deep minibrot only the iterates just after a rebase are judgeable) is taken at the next judgeable iterate. A near-return (within 1e-3) over which the tracked return multiplier `mu = dz_n/dz_s` (each step's `2z`, each BLA block's `A`) has `|mu| < 1` gives a Newton prediction of the cycle point; two consecutive returns of the same period predicting it to within 1e-2 of the Newton step make the sample Interior (PERF-08). An exterior orbit shadowing a repelling cycle expands (FIX-02), and one drifting past a near-parabolic ghost cycle gives wandering predictions. |
| `pert-fx/1 bits=B` | Same perturbation, but the reference orbit is iterated in `B`-bit fixed point from the exact decimal centre (`B` = 128 + depth in bits). f64 deltas; used down to sample spacings of 2^-900. No closed-form shortcut (f64 cannot place the sample). |
| `pert-fx-scaled/1 bits=B` | Fixed-point reference; the delta and `dz/dc` are f64 values times exact powers of two, so no depth underflows. Interior only by exact cycle return (no Newton yet): deep interior samples may stay `Unresolved`. BLA blocks apply here too (FIX-03): the table's `dc_max` carries an exponent, the radius test uses the physical delta, and the delta and `dz/dc` are renormalised around each block. |
| `... bla/1` | `pert-f64/1` or `pert-fx/1` with a stored BLA table (`fd render --bla`, ATLAS.md "BLA tables"): affine blocks replace runs of steps where their validity radius holds; a block never jumps over an escape or rebase; values differ from plain perturbation by the stated remainder. `Heuristic` evidence. |

All three write `Heuristic` evidence. Periodicity checks run only once a sample's
delta is resolvable next to the reference point in f64; before that `z == Z` in f64
and a periodic reference (e.g. the Misiurewicz point `i`) would fake a cycle.
`fd render` picks the cheapest valid kernel; `--kernel f64|fx|scaled` forces one where
its contract holds (deeper kernels are valid at any depth, for cross-checking).

Correctness is checked by `tools/oracle.py` (direct mpmath iteration at depth + 128
bits, no perturbation) over the locations in `bench/locations.txt`; see
`scripts/locations.sh`.

### Oracle tolerances

A kernel computes each value at an effective point that may sit slightly off the
sample's nominal point: the f64 tier rounds the centre (by contract under 1/1024 of a
sample) and iterates an f64 reference orbit, so on `pert-f64/1` every sample is placed
with an error of order `ε|c| / h` samples. Near the set a sub-pixel shift moves the
values arbitrarily far, so the oracle measures errors as an **equivalent displacement in
output pixels**, held to `--px` (default `1e-3`, about the f64 tier's 1/1024-sample
contract). Rates come from exact c-gradients: for holomorphic `f`,
`|∇ Re f| = |∇ Im f| = |f'|` (Cauchy–Riemann), and the oracle iterates
`z'' ← 2(z'² + z z'')` alongside `z'`. `px` is the output-pixel width in `c`.

- `nu` is gated on displacement only: `nu_px_err = |Δnu| / |∇nu|`,
  `|∇nu| = 2 / (de ln 2)` per pixel.
- `de` keeps its relative tolerance `--de` (default `1e-2`); a sample that misses it
  fails only if `de_px_err = (|Δde| − 2⁻²⁴ de) / |∇de|` also exceeds `--px`, where
  `2⁻²⁴ de` is the `f32` rounding and, from `ln de = ln 2 + ln|z| + ln ln|z| − ln|z'|`,
  `|∇de| = de · px · |(z'/z)(1 + 1/ln|z|) − z''/z'|`.
- `normal` keeps its angle tolerance `--normal` (default `1e-3` rad); a sample that
  misses it fails only if `normal_px_err = (|Δθ| − π/65536) / |dθ/dpx|` also exceeds
  `--px`. `θ = arg(S w)` with `w = z/z'` and `S` the plane-to-screen isometry, so
  `|dθ/dpx| = px · |w'/w| = px · |z'/z − z''/z'|`; `π/65536` is the `u16` encoding's
  round-to-nearest half-step.

The raw `nu_err`, `de_rel_err` and `normal_err` are still reported (FIX-01). Two cases
that fail raw tolerances but are placement, not kernel, errors:

- The `1e-9` frame of `bench/path-valley.txt` at `32x18`, `--iter 20000`, `--k 2`:
  sample `(24, 13)` lies `1.4e-4` px from the set, where the normal turns ~8000 rad per
  pixel; the centre's f64 rounding alone shifts samples by `1.2e-6` px. Result:
  `normal_err = 3.9e-3` rad but `normal_px_err = 4.8e-7` px. The `fx` tier, at the exact
  centre, gives `normal_err = 3.6e-5` rad (under the encoding step).
- Frame 150 of `bench/path-atlas-v0.txt` at `960x540`, `--iter 100000`, `--k 8` (f64
  tier, centre rounding `2e-5` px): sample `(660, 236)` has oracle `de = 7.5e-8` px and
  kernel `de = 1.4e-5` px (`de_rel_err = 181`), `de_px_err = 9.6e-6` px; `nu_px_err` and
  `normal_px_err` are both ≈ `5e-5` px, one common shift. The `fx` tier passes the raw
  tolerances there too.

## Benchmark report

`fd bench` takes the `fd render` flags plus `--runs N` (default 3), renders the view
`N` times in one process and prints one JSON line (schema `fd-bench/1`): per-run
seconds and reference-orbit seconds with an explicit `cold`/`warm` state, cold and
median-warm seconds (`warm_seconds` and `warm_statistic` null with `--runs 1`), run 1's
peak RSS (Linux `VmHWM`, else null; see "Peak RSS" below), sample and reference bytes,
iterations (total, per output pixel, reference length), `.fds` bytes, fallback
(`pixel_fraction` 1: with no atlas every sample takes the perturbation path), class
counts, depth, and whether all runs were byte-identical. Cache state is stated, not
implied: `"atlas":"none"`, no cross-frame reuse; warm runs recompute everything.
With `-o out.fds --oracle tools/oracle.py [--k K]` it embeds the oracle's report as
the error-vs-oracle metrics and exits 1 when the oracle (or determinism) fails.
`scripts/bench.sh` runs it on named `bench/locations.txt` entries and fails on any
null metric; CI runs it on `seahorse` and `i-1e-300`.

## Independent-frame control (VIDE-03)

`fd control PATH` renders every frame of a camera path (PLAN.md "Path file") as an
independent render: the control that the atlas player is measured against (SPEC.md
success criterion 5, BENC-01). Each frame is exactly `fd render` / `fd bench` of its
view (same `.fds` bytes): its own reference orbit computed fresh, the cheapest valid
kernel (`--kernel auto` by default, or the one forced), no stored orbit, BLA table or
atlas (`--store`, `--orbit`, `--bla` are refused), nothing kept from one frame for the
next. It takes the `fd render` flags other than the view (`--re --im --width
--rotation`, which come from the path), plus `--runs N` (default 1), `-o DIR` (writes
`DIR/frame-NNNNN.fds`, `NNNNN` = frame index) and `--oracle tools/oracle.py [--k K]
[--python P]` (needs `-o`; checks every frame, or every `--every N`-th from frame 0).
It is not optimised beyond the normal renderer: it is the honest baseline, not a
competitor.

**`--bla per-frame`** (BENC-01 arm B) is the stronger independent control: what a
competent independent renderer does. Inside each frame's clock it computes the frame's
reference orbit (`fd_kernel::reference`, as plain control), builds a BLA table over it
for the frame's own largest `|dc|` (`Bla::build` with `eps = 2^-50`, every level up to
the first with no valid block: the `fd compile --bla frame` contract), and renders with
it (`render_bla`). A table with no valid block is skipped and the frame renders with its
orbit alone, as `fd play` skips one (so those frames are byte-identical to plain
control). On the scaled tier the table is built for `|dc| <= dc_max 2^dc_exp` (FIX-03: the
bound is below f64's range there) and blocks apply in the delta's own units. Nothing is kept for the next frame.
Each frame record gains `"bla":{"mode":"per-frame","use":"used|skipped_empty|none",
"eps","dc_max","dc_exp","levels","valid_blocks","table_bytes","reference_seconds",
"operator_seconds","render_seconds","blocks","skipped_steps","iterations_equivalent",
"fallback_samples","closed_form_samples","shift_px_max"}`; `fallback` and
`atlas_work.macro_operators_per_pixel` then count the applied blocks as `fd play` does
(`iterations.total` counts a block as one iterate). The totals gain `cache.bla
"per-frame"` and a `bla` object (frames per use, `operator_seconds`, `render_seconds`,
`table_bytes` total/max, `blocks`, `skipped_steps`, `iterations_equivalent`,
`shift_px_max`). `--bla none` (default) is the plain control.

**`fd compare A_DIR B_DIR [--px P] [--frames A..B]`** compares two frame directories
(`frame-NNNNN.fds`, as `fd control -o` and `fd play -o` write them) sample by sample:
grids and views must match (width compared as f64); class kinds must be equal for
every sample (counts per transition reported); over samples both class as escaped, `nu`
is compared as the oracle gates it, an equivalent displacement `|dnu| de ln2 / 2` output
pixels (`de` from `A`), held to `--px` (default `1e-3`). Also reported: samples with
bit-equal `nu`, the largest raw `|dnu|`, samples whose integer escape count changed,
and whether the files are byte-identical. One fd-compare/1 line per frame, then totals;
exit 1 if any class differs, any displacement exceeds `--px`, or a frame is missing.

Output is JSON lines, schema `fd-control/1`: one `"record":"frame"` line per frame in
path order, then one `"record":"totals"` line. Exit status: 2 for a usage error found
before the first frame (flags, unreadable path file, unusable `-o DIR`); 1 when a frame
fails the oracle or determinism, or a runtime failure (render, I/O, oracle run) stops the
path part-way. Then the totals line still covers the frames already done and `error`
names the failing frame; 0 otherwise.

**Frame record.** `frame` (0-based index), `line` (path file line), then the fd-bench/1
fields with the same names and meaning (`view`, `grid`, `kernel`, `threads`, `depth`,
`cache`, `runs`, `timing`, `memory`, `iterations`, `bytes`, `atlas_work`, `fallback`,
`classes`, `oracle`, `oracle_seconds`, `ok`), so a BENC-01 report can diff a player
frame against it key by key. Differences from fd-bench/1:

| Field | Control meaning |
|---|---|
| `runs[0].state` | `cold`: no mathematical work reused. The process (allocator, CPU caches) is warm after frame 0; that is not reuse. |
| `runs[1..].state` | `repeat`: re-renders used only to check determinism, never timed as warm |
| `timing.warm_seconds` | always `null`: a control frame has no warm state (`warm_statistic` `null` too) |
| `deterministic` | runs byte-identical with equal iterations; `null` with `--runs 1` (not checked) |
| `memory.peak_rss_bytes` | run 1's peak, as in fd-bench/1 ("Peak RSS" below) |
| `fds` | path of the written `.fds`, or `null` without `-o` |

**Totals record.** `path`, `frames`, `cache`; `timing.cold_seconds` (sum of run-1
seconds) and `cold_seconds_per_frame` (mean), `warm_seconds` `null`;
`reference_seconds.total`/`per_frame`; `iterations.total`, `per_pixel` and `per_sample`
over all frames, `reference_length_max`; `bytes.fds_bytes` (sum), `atlas_bytes_read` 0;
`atlas_work` zeros; `fallback.pixel_fraction` 1, `iterations_per_pixel`,
`unresolved_fraction`; `memory.peak_rss_bytes` (max over frames), `sample_bytes` (sum),
`device` `cpu`, `peak_vram_bytes` 0; `classes` (sums); `depth.log10_width_min`/`max`,
`precision_bits_max`; `deterministic` (all frames; `null` unchecked), `oracle_frames`,
`oracle_failures`, `error` (`null`, or the runtime failure that stopped the path), `ok`.
Ratios over zero completed frames are `null`.

**Not-applicable metrics are explicit, never absent.** Shared by fd-bench/1 and
fd-control/1: `depth.precision_bits` (reference precision the frame needs,
`fd_kernel::reference_bits`), `memory.device` `cpu` with `peak_vram_bytes` 0 (CPU
renderer), and `atlas_work.tiles_touched`, `microblocks_touched`,
`macro_operators_per_pixel` 0 (no atlas is consulted, so these are zero by construction,
not unmeasured). `sample_bytes` counts every computed column, `bound` included. `device` and
`peak_vram_bytes` are constants because every kernel is CPU-only today; they must come
from the kernel once a GPU kernel lands.

**Peak RSS (both schemas).** `memory.peak_rss_bytes` is run 1's peak alone: before each
run the high-water mark is reset (Linux `/proc/self/clear_refs` 5) and the previous
run's samples are already freed (only run 1's encoded bytes are kept, for the
determinism check). `memory.peak_rss_scope` is `run` when the reset worked, else
`process` (high-water mark since process start). A reset sets the mark to the current
RSS, so it still includes memory the allocator retained from earlier runs and frames.
Peak RSS is measured only on Linux; other platforms report `peak_rss_bytes: null`
and `peak_rss_scope: "process"` because neither measurement nor reset is available.

## Command surface

```text
fd render --re X --im Y --width W [--size WxH] [--ss N] [--iter N]
          [--columns nu,de,normal] [--threads N] [--rotation R]
          [--stripe-window K] [--stripe-freq k]
          [--kernel auto|f64|fx|scaled] -o out.fds
fd bench <render flags> [--runs N] [-o out.fds] [--oracle tools/oracle.py [--k K]]
fd control PATH <render flags but the view> [--bla none|per-frame] [--runs N] [-o DIR] [--oracle tools/oracle.py [--every N] [--k K]]
fd compare A_DIR B_DIR [--px P] [--frames A..B]
fd shade IN.fds|DIR [--look umber,palette,relief] -o OUTDIR
fd shade <umber|palette|relief> in.fds out.png
fd info in.fds
```

## Looks (SHAD-01)

A look is a late pass over stored samples (DEC-07): it reads columns and writes pixels,
and never computes fractal math. `fd-shade` depends on `fd-samples` alone, so it cannot
link a kernel; a unit test fails if that dependency list grows. PNGs are outputs, never
atlas data (DEC-04).

| Look | Reads | Appearance |
|---|---|---|
| `umber` (default) | class, nu, de, normal | muted umber bands from `ln nu`, soft high-sun relief from the normal, gently darkened near the set by `de` |
| `palette` | class, nu | cyclic cosine hue over `ln nu` (BASE-01 proof pass) |
| `relief` | class, de, normal | grey-warm lit relief (BASE-01 proof pass) |

Interior is near-black; unresolved samples stay visibly magenta in every look.

`fd shade IN -o OUTDIR` takes one `.fds` or a directory of them (every `*.fds`, sorted,
e.g. the frames `fd control -o DIR` writes), reads each input once (the union of the
columns its looks need) and applies every `--look` to that one in-memory result,
writing `OUTDIR/<stem>.<look>.png`. Report, one line each:

```text
input PATH sha256 HEX samples NXxNY ss N kernel K max_iter N columns C read_seconds S
look NAME input_sha256 HEX out PNG px WxH shade_seconds S write_seconds S iterations 0
totals frames F looks L images I read_seconds S shade_seconds S write_seconds S iterations 0 kernel_calls 0
```

`sha256` is the input file's bytes, repeated on every look line, so a report shows which
stored result each image came from. `iterations` and `kernel_calls` are 0 by construction
(see above), not measured. The input is opened read-only and never rewritten. Timing is
single-threaded and separate from the hash. The three-positional form writes one image
and is kept for compatibility.
