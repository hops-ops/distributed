//! CPU equivalents of Caldera's wrapped noise, colour, patch and lattice GLSL.
use glam::{vec2, vec3, Vec2, Vec3, Vec3Swizzles};
use std::f32::consts::TAU;

pub(super) fn sat(value: f32) -> f32 {
    value.clamp(0., 1.)
}

pub(super) fn ss(a: f32, b: f32, value: f32) -> f32 {
    let t = sat((value - a) / (b - a));
    t * t * (3. - 2. * t)
}

pub(super) fn sq(value: f32) -> f32 {
    value * value
}
pub(super) fn bell(value: f32) -> f32 {
    (-value * value).exp()
}
pub(super) fn gauss(p: Vec2) -> f32 {
    (-p.length_squared()).exp()
}

pub(super) fn rect_dist(v: Vec2, r: Vec2, b: f32) -> f32 {
    let d = v.abs() - r + b;
    d.max(Vec2::ZERO).length() + d.x.max(d.y).min(0.) - b
}

// These small functions follow GLSL's scalar operations. Vector forms use
// glam methods, in particular fract_gl for negative coordinates.
pub(super) fn sin(v: f32) -> f32 {
    v.sin()
}
pub(super) fn cos(v: f32) -> f32 {
    v.cos()
}
pub(super) fn abs(v: f32) -> f32 {
    v.abs()
}
pub(super) fn min(a: f32, b: f32) -> f32 {
    a.min(b)
}
pub(super) fn max(a: f32, b: f32) -> f32 {
    a.max(b)
}
pub(super) fn pow(a: f32, b: f32) -> f32 {
    a.powf(b)
}
pub(super) fn sqrt(v: f32) -> f32 {
    v.sqrt()
}
pub(super) fn fract(v: f32) -> f32 {
    v - v.floor()
}
pub(super) fn floor(v: f32) -> f32 {
    v.floor()
}
pub(super) fn modulo(v: f32, n: f32) -> f32 {
    v - n * (v / n).floor()
}
pub(super) fn mod2(v: Vec2, n: Vec2) -> Vec2 {
    v - n * (v / n).floor()
}
pub(super) fn sign(v: f32) -> f32 {
    if v > 0. {
        1.
    } else if v < 0. {
        -1.
    } else {
        0.
    }
}
pub(super) fn dot(a: Vec2, b: Vec2) -> f32 {
    a.dot(b)
}
pub(super) fn length(v: Vec2) -> f32 {
    v.length()
}

pub(super) fn mix<T>(a: T, b: T, t: f32) -> T
where
    T: Copy + std::ops::Mul<f32, Output = T> + std::ops::Add<Output = T>,
{
    a * (1. - t) + b * t
}

// Exact PCG integer mixers from the original shader helpers. Every integer
// operation wraps modulo 2^32, including on debug native builds.
fn pcg_hash(v: u32) -> u32 {
    let state = v.wrapping_mul(747796405).wrapping_add(2891336453);
    let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277803737);
    (word >> 22) ^ word
}

fn pcg3d(mut v: [u32; 3]) -> [u32; 3] {
    for c in &mut v {
        *c = c.wrapping_mul(1664525).wrapping_add(1013904223);
    }
    v[0] = v[0].wrapping_add(v[1].wrapping_mul(v[2]));
    v[1] = v[1].wrapping_add(v[2].wrapping_mul(v[0]));
    v[2] = v[2].wrapping_add(v[0].wrapping_mul(v[1]));
    v = v.map(|v| v ^ (v >> 16));
    v[0] = v[0].wrapping_add(v[1].wrapping_mul(v[2]));
    v[1] = v[1].wrapping_add(v[2].wrapping_mul(v[0]));
    v[2] = v[2].wrapping_add(v[0].wrapping_mul(v[1]));
    v
}

fn uint_to_unit(h: u32) -> f32 {
    (h >> 8) as f32 * (1. / 16777216.)
}
fn integer(v: f32) -> u32 {
    v.floor() as i32 as u32
}
pub(super) fn hash11(p: f32) -> f32 {
    uint_to_unit(pcg_hash(integer(p)))
}
pub(super) fn hash12(p: Vec2) -> f32 {
    uint_to_unit(pcg_hash(integer(p.x).wrapping_add(pcg_hash(integer(p.y)))))
}
pub(super) fn hash32(p: Vec2) -> Vec3 {
    Vec3::from_array(pcg3d([integer(p.x), integer(p.y), 0x9e37]).map(uint_to_unit))
}

pub(super) trait Frequency {
    fn vector(self) -> Vec2;
}
impl Frequency for f32 {
    fn vector(self) -> Vec2 {
        Vec2::splat(self)
    }
}
impl Frequency for Vec2 {
    fn vector(self) -> Vec2 {
        self
    }
}

fn gradient(cell: Vec2) -> Vec2 {
    let a = TAU * hash12(cell);
    vec2(a.cos(), a.sin())
}

/// Wrapped gradient lattice on the unit torus, with integer frequencies.
pub(super) fn pn(uv: Vec2, frequency: impl Frequency) -> f32 {
    let f = frequency.vector();
    let q = uv * f;
    let i = q.floor();
    let s = q.fract_gl();
    let u = s * s * s * (s * (s * 6. - 15.) + 10.);
    let a = gradient(mod2(i, f)).dot(s);
    let b = gradient(mod2(i + Vec2::X, f)).dot(s - Vec2::X);
    let c = gradient(mod2(i + Vec2::Y, f)).dot(s - Vec2::Y);
    let d = gradient(mod2(i + 1., f)).dot(s - 1.);
    mix(mix(a, b, u.x), mix(c, d, u.x), u.y) * 1.57
}

pub(super) fn fb(u: Vec2, frequency: impl Frequency) -> f32 {
    let f = frequency.vector();
    pn(u, f) * 0.565
        + pn(u + 0.41, f * 2.) * 0.275
        + pn(u + 0.09, f * 4.) * 0.147
        + pn(u + 0.83, f * 8.) * 0.084
        + pn(u + 0.33, f * 16.) * 0.048
}

pub(super) fn drift(p: Vec2, f: f32) -> Vec2 {
    vec2(fb(p, f), fb(p + 0.475, f))
}

pub(super) struct Cell {
    pub r: f32,
    pub edge: f32,
    pub seed: f32,
    pub offset: Vec2,
}

pub(super) fn vor(p: Vec2, period: impl Frequency, jitter: f32) -> Cell {
    let period = period.vector();
    let z = p * period;
    let ip = z.floor();
    let fp = z.fract_gl();
    let (mut a, mut b, mut tag) = (10., 11., 0.);
    let mut v = Vec2::ZERO;
    for j in -1..=1 {
        for i in -1..=1 {
            let l = vec2(i as f32, j as f32);
            let t = hash32(mod2(ip + l, period));
            let d = fp - l - 0.5 - (t.xy() - 0.5) * jitter;
            let w = d.length_squared();
            if w < a {
                b = a;
                a = w;
                tag = t.z;
                v = d;
            } else {
                b = b.min(w);
            }
        }
    }
    a = a.sqrt();
    Cell {
        r: a,
        edge: b.sqrt() - a,
        seed: tag,
        offset: v,
    }
}

fn grit(p: Vec2) -> f32 {
    hash12(mod2((p * 2048.).floor(), Vec2::splat(2048.))) - 0.5
}

pub(super) fn srgb_to_linear(c: f32) -> f32 {
    let c = c.max(0.);
    if c < 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
pub(super) fn linear_to_srgb(c: f32) -> f32 {
    let c = c.max(0.);
    if c < 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1. / 2.4) - 0.055
    }
}

pub(super) fn ink(a: Vec3, b: Vec3, m: f32) -> Vec3 {
    let a = Vec3::from_array(a.to_array().map(srgb_to_linear));
    let b = Vec3::from_array(b.to_array().map(srgb_to_linear));
    Vec3::from_array(mix(a, b, sat(m)).to_array().map(linear_to_srgb))
}

#[derive(Clone, Copy)]
pub(super) struct Local {
    pub local: Vec3,
    pub pores: f32,
    pub sand: f32,
}

impl Local {
    pub fn new(p: Vec2, patch: Option<&super::ConceptPatch>) -> Self {
        let local = patch.map_or(Vec3::ZERO, |patch| {
            patch.focus(p) * 0.67
                + patch.focus(p * 2. + 0.23) * 0.24
                + patch.focus(p * 4. + 0.721) * 0.15
        });
        let pores = local.dot(vec3(0.3, 0.55, 0.15));
        let sand = grit(p) * 0.64 + pn(p, 512.) * 0.36;
        Self { local, pores, sand }
    }
}
