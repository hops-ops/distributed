//! Seeded directional sea spectrum and inverse Fourier reference. The four
//! bands separate swell, wind waves, short gravity waves and capillary detail.
//! Coefficients use the Fourier-series convention (the inverse is unscaled).
//!
//! The gravity/capillary dispersion, JONSWAP density, signed-mode random
//! pairs, packed real fields, and wave Jacobian are adapted from the water
//! spectra of WateryJS and AnyWater (see renderer/ports/water.md).

use std::f32::consts::TAU;

pub const N: usize = 32;
pub const CASCADES: usize = 4;
pub const AREA: usize = N * N;
pub const CELLS: usize = CASCADES * AREA;
/// Width and height of a cascade with its one-texel periodic border.
pub const PADDED_SIZE: usize = N + 2;
/// Byte length of the RGBA8 atlas of vertically stacked padded cascades.
pub const RGBA8_BYTES: usize = CASCADES * PADDED_SIZE * PADDED_SIZE * 4;
/// Signed channel gains in normalized texture units for each cascade.
pub const RGBA8_GAINS: [f32; CASCADES] = [2., 2., 1., 0.5];
/// All tiles divide the game's 1280 m floating-origin period exactly.
pub const LENGTHS: [f32; CASCADES] = [80., 20., 5., 1.25];
const G: f32 = 9.81;
const CAPILLARY: f32 = 7.3e-5;
/// Period in seconds of the repeating spectral phases.
pub const LOOP: f32 = 300.;
/// Principal swell heading in horizontal spectrum coordinates.
pub const SWELL_HEADING: [f32; 2] = [0.48, 0.8773];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Complex {
    re: f32,
    im: f32,
}

impl Complex {
    fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }
    fn phase(theta: f32) -> Self {
        let (im, re) = theta.sin_cos();
        Self { re, im }
    }
    fn scale(self, gain: f32) -> Self {
        Self::new(self.re * gain, self.im * gain)
    }
    fn conj(self) -> Self {
        Self::new(self.re, -self.im)
    }
    fn times_i(self) -> Self {
        Self::new(-self.im, self.re)
    }
    fn norm2(self) -> f32 {
        self.re * self.re + self.im * self.im
    }
}

impl std::ops::Add for Complex {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.re + rhs.re, self.im + rhs.im)
    }
}
impl std::ops::Sub for Complex {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.re - rhs.re, self.im - rhs.im)
    }
}
impl std::ops::Mul for Complex {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        Self::new(
            self.re * rhs.re - self.im * rhs.im,
            self.re * rhs.im + self.im * rhs.re,
        )
    }
}

// Signed bins, stable when the caller changes spectral resolution or appends
// another band. Each travelling mode receives its own Gaussian pair.
fn gaussian(seed: u32, band: usize, i: i32, j: i32, stream: u32) -> Complex {
    let mode = seed
        ^ (i as u32).wrapping_mul(0x9e3779b9)
        ^ (j as u32).wrapping_mul(0x85ebca6b)
        ^ (band as u32).wrapping_mul(0x27d4eb2d);
    let u = |salt| ((crate::variation(mode ^ salt) >> 8) as f32 + 0.5) / 16_777_216.;
    Complex::phase(TAU * u(stream ^ 0x546fe221)).scale((-2. * u(stream).ln()).sqrt())
}

/// Finite-depth gravity/capillary angular wave frequency in rad/s.
pub fn frequency(k: f32, depth: f32) -> f32 {
    ((G * k + CAPILLARY * k * k * k) * (k * depth).tanh())
        .max(0.)
        .sqrt()
}

/// Solve the finite-depth gravity dispersion equation and the associated
/// group-velocity shoaling gain from a deep-water wavenumber.
pub fn shoaling(depth: f32, deep_k: f32) -> (f32, f32) {
    let target = depth.max(0.0001) * deep_k.max(0.0001);
    let mut y = target.max(target.sqrt());
    for _ in 0..12 {
        let h = y.tanh();
        y -= (y * h - target) / (h + y * (1. - h * h)).max(1e-6);
    }
    let h = y.tanh();
    (
        y / depth.max(0.0001),
        (h + y * (1. - h * h)).max(1e-6).sqrt().recip(),
    )
}

/// Pressure attenuation under finite-depth waves; stable even for large kH.
pub fn pressure(k: f32, submergence: f32, depth: f32) -> f32 {
    let y = submergence.clamp(0., depth.max(0.));
    ((-k * y).exp() + (-k * (2. * depth - y)).exp()) / (1. + (-2. * k * depth).exp())
}

#[derive(Clone, Copy, Debug)]
pub struct SeaState {
    pub swell: f32,
    pub wind: f32,
    pub chop: f32,
    pub foam: f32,
    pub foam_lifetime: f32,
    pub rain: f32,
    pub frost: f32,
    pub rate: f32,
}

impl SeaState {
    // AnyWater's Harbor / Windsea / Squall controls, adapted to small lagoons.
    pub const HARBOR: Self = Self {
        swell: 0.32,
        wind: 0.28,
        chop: 0.64,
        foam: 0.09,
        foam_lifetime: 2.28,
        rain: 0.,
        frost: 0.,
        rate: 0.81,
    };
    pub const WINDSEA: Self = Self {
        swell: 0.72,
        wind: 0.83,
        chop: 0.95,
        foam: 0.84,
        foam_lifetime: 3.2,
        rain: 0.18,
        frost: 0.,
        rate: 1.0,
    };
    pub const SQUALL: Self = Self {
        swell: 1.0,
        wind: 1.0,
        chop: 1.0,
        foam: 1.18,
        foam_lifetime: 3.6,
        rain: 1.,
        frost: 0.,
        rate: 1.0,
    };
    pub fn weather(wind: f32, rain: f32, frost: f32) -> Self {
        let wind = wind.clamp(0., 1.);
        Self {
            swell: 0.45 + wind * 0.55,
            wind: 0.36 + wind * 0.64,
            chop: 0.64 + wind * 0.36,
            foam: 0.26 + wind * 0.83,
            foam_lifetime: 2.28 + wind * 1.1,
            rain,
            frost,
            rate: 0.82 + wind * 0.18,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Mode {
    swell: Complex,
    wind: Complex,
    kx: f32,
    kz: f32,
    omega: f32,
}

#[derive(Clone, Copy)]
struct Train {
    period: f32,
    direction: [f32; 2],
    spread: f32,
    gamma: f32,
}

impl Train {
    fn density(self, omega: f32, ux: f32, uz: f32) -> f32 {
        let peak = TAU / self.period;
        let sigma = if omega < peak { 0.07 } else { 0.09 };
        let r = (-0.5 * ((omega - peak) / (peak * sigma)).powi(2)).exp();
        omega.powi(-5)
            * (-1.25 * (peak / omega).powi(4)).exp()
            * self.gamma.powf(r)
            * (0.5 + 0.5 * (ux * self.direction[0] + uz * self.direction[1]))
                .max(0.)
                .powf(self.spread)
    }
}

/// A reusable immutable spectrum. The same coefficients drive GPU FFTs and
/// the synchronous CPU FFT/probes, with no frame-to-frame random resampling.
pub struct Spectrum {
    modes: Vec<Mode>,
    strongest: Vec<usize>,
}

impl Spectrum {
    pub fn new(seed: u32) -> Self {
        let swell = Train {
            period: 2.65,
            direction: SWELL_HEADING,
            spread: 12.,
            gamma: 4.9,
        };
        let wind = Train {
            period: 1.05,
            direction: [-0.8, 0.6],
            spread: 4.,
            gamma: 3.3,
        };
        let mut modes = vec![Mode::default(); CELLS];
        let mut power = [0.; 2];
        let mut low = 0.;
        for (band, length) in LENGTHS.iter().enumerate() {
            let dk = TAU / length;
            let high = dk * (N / 2) as f32 * 0.84;
            for z in 0..N {
                for x in 0..N {
                    let i = signed(x);
                    let j = signed(z);
                    let (kx, kz) = (i as f32 * dk, j as f32 * dk);
                    let k = kx.hypot(kz);
                    if k <= low || k >= high {
                        continue;
                    }
                    let omega = frequency(k, 2.5);
                    let f = (k * 2.5).tanh();
                    // Jacobian from frequency-angle density to Cartesian k-space.
                    let derivative = ((G + 3. * CAPILLARY * k * k) * f
                        + (G * k + CAPILLARY * k * k * k) * 2.5 * (1. - f * f))
                        / (2. * omega);
                    let jac = derivative / k * dk * dk;
                    let mut field = [Complex::default(); 2];
                    for (channel, train) in [swell, wind].into_iter().enumerate() {
                        let density = train.density(omega, kx / k, kz / k);
                        // Extra capillary slope variance belongs to an independent
                        // short-wave train, never a phase-locked copy of the swell.
                        let ripples = if channel == 1 && band >= 2 {
                            0.000_003 * (-0.5 * ((k / 28.).ln() / 0.72).powi(2)).exp() / (k * k)
                        } else {
                            0.
                        };
                        field[channel] =
                            gaussian(seed, band, i, j, 0x1235a721 ^ (channel as u32 * 0x1999))
                                .scale((0.5 * (density * jac + ripples)).sqrt());
                        power[channel] += 2. * field[channel].norm2();
                    }
                    modes[band * AREA + z * N + x] = Mode {
                        swell: field[0],
                        wind: field[1],
                        kx,
                        kz,
                        omega: (omega * LOOP / TAU).round() * TAU / LOOP,
                    };
                }
            }
            low = high;
        }
        // Significant sea heights in metres, before shallow-water attenuation.
        let gains = [
            0.24 / (4. * power[0].sqrt()),
            0.145 / (4. * power[1].sqrt()),
        ];
        for mode in &mut modes {
            mode.swell = mode.swell.scale(gains[0]);
            mode.wind = mode.wind.scale(gains[1]);
        }
        let mut strongest: Vec<_> = (0..CELLS).filter(|&i| modes[i].omega > 0.).collect();
        strongest.sort_by(|&a, &b| {
            let power = |i: usize| modes[i].swell.norm2() + modes[i].wind.norm2();
            power(b).total_cmp(&power(a))
        });
        Self { modes, strongest }
    }

    /// Two vec4s per Fourier cell, matching the WebGPU evolution kernel.
    pub fn coefficients(&self) -> impl Iterator<Item = [f32; 8]> + '_ {
        self.modes.iter().map(|m| {
            [
                m.swell.re, m.swell.im, m.wind.re, m.wind.im, m.kx, m.kz, m.omega, 0.,
            ]
        })
    }

    fn amplitude(mode: Mode, time: f32, state: SeaState) -> Complex {
        (mode.swell.scale(state.swell) + mode.wind.scale(state.wind))
            * Complex::phase(-mode.omega * time.rem_euclid(LOOP))
    }

    /// Mirror only the three cascades and transforms used to position the
    /// drawn surface. No shading, foam or fourth-band update is needed.
    /// Hosts can prepare this lazily once per uploaded frame and reuse it
    /// for every waterline and camera probe without a GPU readback.
    pub fn geometry_frame(&self, time: f32, state: SeaState) -> GeometryFrame {
        let mut working = vec![[Complex::default(); 2]; AREA];
        let mut cells = Vec::with_capacity(3 * AREA);
        for band in 0..3 {
            let offset = band * AREA;
            for (i, value) in working.iter_mut().enumerate() {
                let [a, b, _, _] = self.evolved(offset + i, time, state);
                *value = [a, b];
            }
            inverse_grid(&mut working);
            for &[a, b] in &working {
                cells.push([a.re, a.im * state.chop, b.re * state.chop]);
            }
        }
        GeometryFrame { cells }
    }

    fn evolved(&self, i: usize, time: f32, state: SeaState) -> [Complex; 4] {
        let mode = self.modes[i];
        let j = conjugate(i);
        let h =
            Self::amplitude(mode, time, state) + Self::amplitude(self.modes[j], time, state).conj();
        // k is defined by the grid even when the travelling coefficient is
        // outside a spectral band (the counter-propagating mode can be nonzero).
        let band = i / AREA;
        let dk = TAU / LENGTHS[band];
        let kx = signed(i % N) as f32 * dk;
        let kz = signed((i % AREA) / N) as f32 * dk;
        let k = kx.hypot(kz);
        let inv = if k > 0. { k.recip() } else { 0. };
        let ih = h.times_i();
        let pack = |a: Complex, b: Complex| a + b.times_i();
        [
            pack(h, ih.scale(kx * inv)),
            pack(ih.scale(kz * inv), h.scale(-kx * kz * inv)),
            pack(ih.scale(kx), ih.scale(kz)),
            pack(h.scale(-kx * kx * inv), h.scale(-kz * kz * inv)),
        ]
    }

    /// Bounded direct Fourier probe. Invert the horizontal choppy map for
    /// a physically positioned sample, as in WateryJS's offshore spectrum.
    pub fn probe(&self, x: f32, z: f32, time: f32, state: SeaState) -> Wave {
        self.probe_modes(x, z, time, state, 192)
    }

    fn probe_modes(&self, x: f32, z: f32, time: f32, state: SeaState, count: usize) -> Wave {
        let mut label = [x, z];
        let mut wave = Wave::default();
        for _ in 0..4 {
            wave = Wave::default();
            for &i in self.strongest.iter().take(count) {
                let m = self.modes[i];
                let k = m.kx.hypot(m.kz);
                let a = Self::amplitude(m, time, state)
                    * Complex::phase(m.kx * label[0] + m.kz * label[1]);
                let (h, v) = (2. * a.re, 2. * a.im);
                wave.height += h;
                wave.dx -= state.chop * v * m.kx / k;
                wave.dz -= state.chop * v * m.kz / k;
                wave.slope_x -= v * m.kx;
                wave.slope_z -= v * m.kz;
                wave.velocity_y += m.omega * v;
                wave.xx -= state.chop * h * m.kx * m.kx / k;
                wave.zz -= state.chop * h * m.kz * m.kz / k;
                wave.xz -= state.chop * h * m.kx * m.kz / k;
            }
            let err = [label[0] - x + wave.dx, label[1] - z + wave.dz];
            if err[0].hypot(err[1]) < 0.0001 {
                break;
            }
            let det = (1. + wave.xx) * (1. + wave.zz) - wave.xz * wave.xz;
            label[0] -= ((1. + wave.zz) * err[0] - wave.xz * err[1]) / det.max(0.3);
            label[1] -= ((1. + wave.xx) * err[1] - wave.xz * err[0]) / det.max(0.3);
        }
        wave
    }
}

fn signed(i: usize) -> i32 {
    if i < N / 2 {
        i as i32
    } else {
        i as i32 - N as i32
    }
}
fn conjugate(i: usize) -> usize {
    i / AREA * AREA + ((N - (i % AREA) / N) % N) * N + (N - i % N) % N
}

/// Eight independent real fields are packed in four complex transforms.
fn inverse_1d<const CHANNELS: usize>(values: &mut [[Complex; CHANNELS]; N]) {
    for i in 0..N {
        let j = i.reverse_bits() >> (usize::BITS - N.ilog2());
        if j > i {
            values.swap(i, j);
        }
    }
    let mut span = 2;
    while span <= N {
        let half = span / 2;
        for j in 0..half {
            let twiddle = Complex::phase(TAU * j as f32 / span as f32);
            for start in (0..N).step_by(span) {
                let low = values[start + j];
                let high = values[start + j + half].map(|v| v * twiddle);
                for channel in 0..CHANNELS {
                    values[start + j][channel] = low[channel] + high[channel];
                    values[start + j + half][channel] = low[channel] - high[channel];
                }
            }
        }
        span *= 2;
    }
}

fn inverse_grid<const CHANNELS: usize>(grid: &mut [[Complex; CHANNELS]]) {
    for row in grid.as_chunks_mut::<N>().0 {
        inverse_1d(row);
    }
    for x in 0..N {
        let mut column = std::array::from_fn(|z| grid[z * N + x]);
        inverse_1d(&mut column);
        for z in 0..N {
            grid[z * N + x] = column[z];
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Wave {
    pub height: f32,
    pub dx: f32,
    pub dz: f32,
    pub slope_x: f32,
    pub slope_z: f32,
    pub velocity_y: f32,
    pub xx: f32,
    pub zz: f32,
    pub xz: f32,
}

// These are the geometric displacement weights in water/surface.wgsl.
// The shader uses a smaller horizontal displacement and shallow-water ice
// attenuation, while the standalone offshore probe keeps its full spectrum.
const GEOMETRY_WEIGHTS: [f32; 3] = [1., 1., 0.4];
const GEOMETRY_CHOP: f32 = 0.58;

/// Immutable geometry-only mirror of one uploaded spectral grid. The
/// bilinear lookup and inverse horizontal displacement are shared with the
/// CPU-rendered fallback.
pub struct GeometryFrame {
    cells: Vec<[f32; 3]>,
}

impl GeometryFrame {
    pub fn height(&self, point: [f32; 2], depth: f32, ice: f32) -> f32 {
        drawn_height(point, depth, ice, |p| {
            geometry_displacement(p, |i, axis| self.cells[i][axis])
        })
    }
}

fn geometry_displacement(point: [f32; 2], cell: impl Fn(usize, usize) -> f32) -> [f32; 3] {
    let mut sum = [0.; 3];
    for (band, &weight) in GEOMETRY_WEIGHTS.iter().enumerate() {
        let scale = N as f32 / LENGTHS[band];
        let grid = point.map(|v| v.rem_euclid(LENGTHS[band]) * scale);
        for (axis, value) in sum.iter_mut().enumerate() {
            *value += weight * bilinear(grid[0], grid[1], |i| cell(band * AREA + i, axis));
        }
    }
    sum
}

fn drawn_height(
    point: [f32; 2],
    depth: f32,
    ice: f32,
    mut sample: impl FnMut([f32; 2]) -> [f32; 3],
) -> f32 {
    let u = (depth / 0.24).clamp(0., 1.);
    let ice = ice.clamp(0., 1.);
    let shoal = u * u * (3. - 2. * u) * (1. - 0.95 * ice);
    if shoal <= 0. {
        return 0.;
    }
    let mut label = point;
    let mut wave = sample(label);
    // Invert the gently displaced drawn grid. This map is much less choppy
    // than the offshore spectrum and converges with a few fixed-point steps.
    for _ in 0..3 {
        let next = [
            point[0] - wave[1] * GEOMETRY_CHOP * shoal,
            point[1] - wave[2] * GEOMETRY_CHOP * shoal,
        ];
        if (label[0] - next[0]).hypot(label[1] - next[1]) < 0.0001 {
            break;
        }
        label = next;
        wave = sample(label);
    }
    wave[0] * shoal * (1. - 0.8 * ice)
}

/// Exact bilinear geometry probe when the host already has the CPU fallback
/// FFT cells. It reuses the existing grid, with no extra spectral update.
pub fn geometry_grid_height(cells: &[Cell], point: [f32; 2], depth: f32, ice: f32) -> f32 {
    if cells.len() != CELLS {
        return 0.;
    }
    drawn_height(point, depth, ice, |p| {
        geometry_displacement(p, |i, axis| cells[i].displacement[axis])
    })
}

/// Height, horizontal displacement, coverage history and slopes/roughness.
/// C layout corresponds to two vec4s in the GPU buffer.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cell {
    pub displacement: [f32; 4], // h, dx, dz, foam
    pub shading: [f32; 4],      // slope x, slope z, Jacobian, roughness
}

pub struct Ocean {
    pub spectrum: Spectrum,
    cells: Vec<Cell>,
    working: Vec<[Complex; 4]>,
    previous: Vec<f32>,
}

impl Ocean {
    pub fn new(seed: u32) -> Self {
        Self {
            spectrum: Spectrum::new(seed),
            cells: vec![Cell::default(); CELLS],
            working: vec![[Complex::default(); 4]; AREA],
            previous: vec![0.; CELLS],
        }
    }

    /// Advance every cascade's surface and advected foam accumulation. Foam
    /// leaves the instantaneous fold, drifts and dissolves over several seconds.
    pub fn update(&mut self, time: f32, dt: f32, state: SeaState) -> &[Cell] {
        let dt = dt.clamp(0., 0.25);
        for (band, length) in LENGTHS.iter().enumerate() {
            let offset = band * AREA;
            for i in 0..AREA {
                self.working[i] = self.spectrum.evolved(offset + i, time, state);
            }
            inverse_grid(&mut self.working);
            for i in 0..AREA {
                let [a, b, c, d] = self.working[i];
                let xx = state.chop * d.re;
                let zz = state.chop * d.im;
                let xz = state.chop * b.im;
                let jac = (1. + xx) * (1. + zz) - xz * xz;
                let sx = c.re / (1. + xx).max(0.2);
                let sz = c.im / (1. + zz).max(0.2);
                let source = ((0.84 - jac) * 2.8).clamp(0., 1.) * state.foam;
                let scale = N as f32 / length;
                let advect_x = (i % N) as f32 - dt * 0.19 * scale;
                let advect_z = (i / N) as f32 - dt * 0.12 * scale;
                let old = bilinear(advect_x, advect_z, |j| self.previous[offset + j]);
                let foam = old * (-dt / state.foam_lifetime.max(0.1)).exp();
                let foam = foam + (1. - foam) * (1. - (-source * dt * 3.4).exp());
                self.cells[offset + i] = Cell {
                    displacement: [a.re, a.im * state.chop, b.re * state.chop, foam],
                    shading: [sx, sz, jac, sx * sx + sz * sz],
                };
            }
        }
        for (old, cell) in self.previous.iter_mut().zip(&self.cells) {
            *old = cell.displacement[3];
        }
        &self.cells
    }

    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// Pack the current ocean into a compact texture atlas for CPU-driven
    /// renderers. Each cascade is a row-major tile with a periodic border
    /// for bilinear sampling. RGB encode the two slopes and signed Jacobian
    /// compression, decoded as `(byte - 128) / (255 * RGBA8_GAINS[band])`.
    /// Alpha is foam coverage in UNORM8.
    pub fn pack_rgba8(&self, destination: &mut [u8; RGBA8_BYTES]) {
        for (band, tile) in destination
            .as_chunks_mut::<{ PADDED_SIZE * PADDED_SIZE * 4 }>()
            .0
            .iter_mut()
            .enumerate()
        {
            let scale = 255. * RGBA8_GAINS[band];
            let signed = |value: f32| (128. + value * scale).clamp(0., 255.).round() as u8;
            for (z, row) in tile
                .as_chunks_mut::<{ PADDED_SIZE * 4 }>()
                .0
                .iter_mut()
                .enumerate()
            {
                let source_z = (z + N - 1) % N;
                for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let source_x = (x + N - 1) % N;
                    let cell = &self.cells[band * AREA + source_z * N + source_x];
                    pixel.copy_from_slice(&[
                        signed(cell.shading[0]),
                        signed(cell.shading[1]),
                        signed(1. - cell.shading[2]),
                        (cell.displacement[3].clamp(0., 1.) * 255.).round() as u8,
                    ]);
                }
            }
        }
    }
}

fn bilinear(x: f32, z: f32, at: impl Fn(usize) -> f32) -> f32 {
    let ix = x.floor() as i32;
    let iz = z.floor() as i32;
    let (fx, fz) = (x - x.floor(), z - z.floor());
    let i =
        |a: i32, b: i32| (b.rem_euclid(N as i32) as usize) * N + a.rem_euclid(N as i32) as usize;
    let a = at(i(ix, iz)) * (1. - fx) + at(i(ix + 1, iz)) * fx;
    let b = at(i(ix, iz + 1)) * (1. - fx) + at(i(ix + 1, iz + 1)) * fx;
    a * (1. - fz) + b * fz
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometric_fft_matches_the_drawn_grid_and_uploaded_phase() {
        let mut timing = std::time::Duration::ZERO;
        for seed in [17, 91, 2125] {
            let mut ocean = Ocean::new(seed);
            for (time, state) in [
                (3.4, SeaState::HARBOR),
                (17.92, SeaState::SQUALL),
                (289.9, SeaState::WINDSEA),
            ] {
                let start = std::time::Instant::now();
                let visible = ocean.spectrum.geometry_frame(time, state);
                timing += start.elapsed();
                ocean.update(time, 1. / 30., state);
                for i in 0..36 {
                    let at = [-42.7 + i as f32 * 3.23, 77.5 - i as f32 * 1.71];
                    for (depth, ice) in [(1.2, 0.), (0.10, 0.), (0.22, 0.4), (0.7, 1.)] {
                        let exact = geometry_grid_height(ocean.cells(), at, depth, ice);
                        let mirror = visible.height(at, depth, ice);
                        assert!(
                            (exact - mirror).abs() < 0.00001,
                            "{seed} {time} {at:?}: exact={exact} probe={mirror}"
                        );
                        let wrap = visible.height([at[0] + 1280., at[1] - 1280.], depth, ice);
                        assert!((wrap - mirror).abs() < 0.00015);
                    }
                }
                let p = [91.25, 31.5];
                let held = visible.height(p, 0.5, 0.);
                let _later = ocean.spectrum.geometry_frame(time + 0.08, state);
                assert_eq!(held, visible.height(p, 0.5, 0.));
                assert_eq!(visible.height(p, -0.03, 0.), 0.);
            }
        }
        eprintln!("Geometry-only FFT mean preparation time: {:?}", timing / 9);
        assert_eq!(geometry_grid_height(&[], [0., 0.], 1., 0.), 0.);
    }

    #[test]
    fn inverse_fft_matches_direct_fourier_sum() {
        let spectrum = Spectrum::new(6138);
        let state = SeaState::WINDSEA;
        let time = 3.72;
        let mut grid: Vec<_> = (0..AREA)
            .map(|i| spectrum.evolved(i, time, state))
            .collect();
        let original = grid.clone();
        inverse_grid(&mut grid);
        for (x, z) in [(0, 0), (7, 12), (31, 23)] {
            let mut expected = [Complex::default(); 4];
            for (i, packed) in original.iter().enumerate() {
                let phase = Complex::phase(TAU * ((i % N * x + i / N * z) as f32) / N as f32);
                for c in 0..4 {
                    expected[c] = expected[c] + packed[c] * phase;
                }
            }
            for c in 0..4 {
                assert!((grid[z * N + x][c] - expected[c]).norm2().sqrt() < 2e-5);
            }
        }
    }

    #[test]
    fn seeded_fields_loop_and_four_bands_have_energy() {
        let mut sea = Ocean::new(6138);
        let first = sea.update(4.0, 0.05, SeaState::SQUALL).to_vec();
        let next = sea.update(304.0, 0.05, SeaState::SQUALL);
        for band in 0..CASCADES {
            let r = band * AREA..(band + 1) * AREA;
            let energy: f32 = first[r.clone()]
                .iter()
                .map(|v| v.displacement[0].powi(2))
                .sum();
            assert!(energy > 1e-8, "band {band}: {energy}");
            for i in r {
                assert!((first[i].displacement[0] - next[i].displacement[0]).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn packed_ocean_tiles_wrap_every_edge_and_corner() {
        let mut sea = Ocean::new(6138);
        for (i, cell) in sea.cells.iter_mut().enumerate() {
            let scale = [510., 510., 255., 127.5][i / AREA];
            cell.shading = [
                (i % N) as f32 / scale,
                ((i % AREA) / N) as f32 / scale,
                1.,
                0.,
            ];
            cell.displacement[3] = (i / AREA) as f32 / 255.;
        }
        let mut atlas = [0; RGBA8_BYTES];
        sea.pack_rgba8(&mut atlas);
        for band in 0..CASCADES {
            for z in 0..PADDED_SIZE {
                for x in 0..PADDED_SIZE {
                    let offset = ((band * PADDED_SIZE + z) * PADDED_SIZE + x) * 4;
                    let wrapped_x = (x + N - 1) % N;
                    let wrapped_z = (z + N - 1) % N;
                    assert_eq!(
                        atlas[offset..offset + 4],
                        [
                            128 + wrapped_x as u8,
                            128 + wrapped_z as u8,
                            128,
                            band as u8
                        ]
                    );
                }
            }
        }
    }

    #[test]
    fn packed_ocean_channels_preserve_neutral_and_saturate() {
        let mut sea = Ocean::new(6138);
        let mut atlas = [0; RGBA8_BYTES];
        for (shading, foam, expected) in [
            ([0., 0., 1., 0.], 0., [[128, 128, 128, 0]; CASCADES]),
            (
                [-0.125, 0.125, 1.125, 0.],
                0.5,
                [
                    [64, 192, 64, 128],
                    [64, 192, 64, 128],
                    [96, 160, 96, 128],
                    [112, 144, 112, 128],
                ],
            ),
            ([3., -3., -2., 0.], 1.5, [[255, 0, 255, 255]; CASCADES]),
            ([-3., 3., 4., 0.], -1., [[0, 255, 0, 0]; CASCADES]),
        ] {
            for band in 0..CASCADES {
                sea.cells[band * AREA].shading = shading;
                sea.cells[band * AREA].displacement[3] = foam;
            }
            sea.pack_rgba8(&mut atlas);
            for (band, pixel) in expected.into_iter().enumerate() {
                let offset = ((band * PADDED_SIZE + 1) * PADDED_SIZE + 1) * 4;
                assert_eq!(atlas[offset..offset + 4], pixel);
            }
        }
    }

    #[test]
    fn packed_ocean_tracks_the_seeded_native_surface_over_time() {
        let mut sea = Ocean::new(6138);
        let mut atlas = [0; RGBA8_BYTES];
        let mut first = [0; RGBA8_BYTES];
        let state = SeaState::weather(0.8, 0.3, 0.);
        for time in [0., 0.2, 0.4] {
            sea.update(time, if time == 0. { 0. } else { 0.2 }, state);
            sea.pack_rgba8(&mut atlas);
            for (i, cell) in sea.cells().iter().enumerate() {
                let scale = [510., 510., 255., 127.5][i / AREA];
                let row = i / AREA * PADDED_SIZE + i % AREA / N + 1;
                let col = i % N + 1;
                let offset = (row * PADDED_SIZE + col) * 4;
                for (channel, source) in [cell.shading[0], cell.shading[1], 1. - cell.shading[2]]
                    .into_iter()
                    .enumerate()
                {
                    let decoded = (atlas[offset + channel] as f32 - 128.) / scale;
                    let clamped = source.clamp(-128. / scale, 127. / scale);
                    assert!((decoded - clamped).abs() <= 0.501 / scale);
                }
                let decoded_foam = atlas[offset + 3] as f32 / 255.;
                assert!((decoded_foam - cell.displacement[3]).abs() <= 0.501 / 255.);
            }
            if time == 0. {
                first = atlas;
            } else {
                assert_ne!(first, atlas);
            }
        }
    }

    #[test]
    fn gravity_dispersion_and_pressure_are_finite() {
        let (k, gain) = shoaling(0.4, 0.6);
        assert!((k * (k * 0.4).tanh() - 0.6).abs() < 1e-5 && gain > 1.);
        assert_eq!(pressure(1.2, 0., 3.), 1.);
        assert!(pressure(3., 1., 3.) < 0.1);
    }
}
