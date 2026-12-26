//! Material equations ported from Caldera scripts/forms.glsl (MIT).
//! Names, coefficients, field composition and operation order follow the
//! original shaders so that CPU authoring produces the same material family.
#![allow(clippy::approx_constant)] // preserve intentional shader literals
use super::{core::*, RawSurface};
use glam::{vec2, vec3, Mat2, Vec2, Vec2Swizzles, Vec3, Vec3Swizzles};
use std::f32::consts::{PI, TAU};
fn cos2(v: Vec2) -> Vec2 {
    vec2(v.x.cos(), v.y.cos())
}
fn sqrt2(v: Vec2) -> Vec2 {
    vec2(v.x.sqrt(), v.y.sqrt())
}

// Slipped breccia with secondary calcite veins and a flush polished face.
pub(super) fn marble(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let cut = vec2(p.x + 0.38 * sin(TAU * p.y) * 0.19, p.y);
    let v = cut + 0.097 * drift(cut, 3.) + 0.019 * drift(cut, 13.) + 0.005 * drift(p, 32.);
    let g = vor(v, vec2(4., 3.), 0.95);
    let cracks = vor(v + 0.025 * drift(v, 6.), vec2(10., 8.), 1.);
    let w = fb(v, 9.) + 0.32 * fb(p, 48.);
    let grain = fb(p, 125.);
    let calc = 1.
        - ss(
            0.009,
            0.032 + 0.023 * ss(-0.33, 0.36, w),
            g.edge + 0.008 * grain,
        );
    let glaze = 1. - ss(0.002, 0.013, cracks.edge + 0.003 * grain);
    let cirrus = bell((pn(v, vec2(5., 2.)) + 0.42 * w + 0.09 * grain) * 14.);
    let vein = max(calc, glaze * 0.68) * 0.93 + cirrus * 0.28;
    let vugs = ss(0.12, 0.42, fb(v, vec2(21., 10.)) - 0.22 * w);
    let mut pigment = ink(
        vec3(0.245, 0.063, 0.056),
        vec3(0.62, 0.271, 0.193),
        0.2 + g.seed * 0.36 + w * 0.52 + pores * 0.75,
    );
    pigment = ink(
        pigment,
        vec3(0.78, 0.505, 0.408),
        0.29 * bell(g.edge * 13.) + 0.14 * vugs,
    );
    pigment = ink(
        pigment,
        vec3(0.975, 0.878, 0.74),
        vein * (0.83 + 0.23 * w + 0.14 * grain),
    );
    RawSurface(
        pigment * (1. + local * 0.54 + 0.079 * grain + 0.022 * sand),
        0.5 + 0.055 * w + 0.023 * vein + 0.006 * sand + 0.035 * pores,
        0.22 + 0.058 * w - 0.09 * vein + 0.038 * sand + 0.14 * pores,
        0.,
    )
}
// Planishing depressions. Each tool impression has its own tilt and a raised shoulder.
pub(super) fn hammer(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let f = vec2(23., 25.);
    let q = p + 0.003 * drift(p, 31.);
    let z = q * f;
    let mut h = 0.;
    let mut peak = 0.;
    let mut tilt = 0.;
    let mut pressure = 0.;
    for j in -1..=1 {
        for i in -1..=1 {
            let k = vec2(i as f32, j as f32);
            let t = hash32(mod2(z.floor() + k, f));
            let d = z.fract_gl() - k - 0.5 - 0.75 * (t.xy() - 0.5);
            let r = length(d * vec2(1., 0.91)) / (0.51 + 0.21 * t.z);
            let footprint = sq(max(1. - r * r, 0.));
            h += footprint * (0.76 + 0.25 * t.y + 0.46 * dot(d, t.xz() - 0.5));
            peak += bell((r - 0.91) * 7.) * 0.65;
            tilt += footprint * (t.z - 0.5);
            pressure += footprint;
        }
    }
    let fine = fb(p, 53.) + 0.34 * pores;
    let soot = ss(0.12, 0.42, fb(p, 3.) + 0.31 * fine);
    let c = ink(
        vec3(0.69, 0.292, 0.159),
        vec3(1., 0.666, 0.448),
        0.71 + 0.27 * fine + 0.39 * tilt - 0.58 * soot,
    );
    RawSurface(
        c * (1. + local * 0.29 + 0.031 * sand),
        0.65 - 0.39 * h + 0.036 * peak + 0.027 * fine + 0.007 * sand + 0.05 * pores,
        0.25 + 0.073 * fine + 0.09 * soot - 0.046 * pressure + 0.03 * sand,
        0.994 - 0.14 * soot,
    )
}
pub(super) fn oxide(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let w = p + 0.086 * drift(p, 3.);
    let f = fb(w, vec2(6., 4.)) + 0.49 * fb(w, 20.) + 0.21 * fb(p, 93.);
    let streak = fb(w, vec2(87., 8.));
    let oxide = ss(-0.14, 0.024, f + 0.1 * streak + 0.21 * pores);
    let scale = fb(p, 115.) + 0.21 * sand;
    let azurite = ss(
        -0.02,
        0.39,
        fb(w + 0.711, 6.) + 0.32 * scale + 0.13 * streak,
    );
    let green = ink(
        vec3(0.09, 0.23, 0.203),
        vec3(0.415, 0.729, 0.617),
        0.26 + 0.44 * f + 0.46 * azurite + 0.25 * scale,
    );
    let cu = ink(
        vec3(0.274, 0.109, 0.068),
        vec3(0.937, 0.552, 0.336),
        ss(-0.32, -0.62 + 0.7, -f - 0.39 + scale * 0.15),
    );
    let c = ink(cu, green, oxide) * (1. + local * 0.36 + 0.13 * streak + 0.058 * sand);
    RawSurface(
        c,
        0.37 + 0.17 * oxide + 0.08 * f + 0.036 * scale + 0.011 * sand + 0.048 * pores,
        0.28 + 0.45 * oxide + 0.1 * scale + 0.09 * streak,
        1. - 0.99 * oxide,
    )
}
pub(super) fn tile(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let u = p + 0.006 * drift(p, 7.) + 0.0016 * drift(p, 54.);
    let g = u * 6.;
    let d = g.fract_gl() - 0.5;
    let t = hash32(mod2(g.floor(), Vec2::splat(6.)));
    let e = -rect_dist(d, Vec2::splat(0.484), 0.052);
    let face = ss(-0.004, 0.011, e);
    let bezel = ss(-0.013, 0.064, e);
    let pool = fb(p, 18.) + 0.27 * pn(p, 213.);
    let angle = dot(d, t.xy() - 0.5);
    let mut body = ink(
        vec3(0.02, 0.132, 0.174),
        vec3(0.124, 0.588, 0.593),
        0.055 + 0.58 * t.z + 0.17 * pool + 0.06 * pores,
    );
    body *= 1. - 0.21 * bell((e - 0.036) * 19.);
    let cement = vec3(0.507, 0.502, 0.433) * (0.86 + 0.31 * pool + 0.28 * sand);
    let h = mix(
        0.14 + 0.061 * sand,
        0.642 + angle * 0.24 + 0.032 * pool + 0.012 * pores,
        bezel,
    );
    RawSurface(
        mix(cement, body * (1. + local * 0.23 + 0.02 * sand), face),
        h,
        mix(0.83, 0.145 + 0.105 * pool + 0.056 * t.y, face),
        0.,
    )
}
pub(super) fn plaster(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let v = p + 0.034 * drift(p, 4.);
    let lime = fb(v, 4.) + 0.39 * fb(v, 16.);
    let trowel = fb(v, vec2(6., 17.));
    let sandgrains = fb(p, 64.) + 0.23 * sand;
    let pit = ss(0.39, 0.62, sandgrains - 0.13 * trowel + 0.32 * pores);
    let lip = bell(trowel * 14.) * 0.54 + ss(0.02, 0.10, trowel) * 0.33;
    let h = 0.44 + 0.16 * lime + 0.058 * lip + 0.11 * sandgrains - 0.14 * pit + 0.074 * pores;
    let c = ink(
        vec3(0.48, 0.208, 0.118),
        vec3(0.91, 0.589, 0.386),
        0.38 + lime * 0.48 + lip * 0.09,
    );
    RawSurface(
        c * (1. + local * 0.63 + 0.135 * sandgrains - 0.29 * pit),
        h,
        0.7 - 0.11 * lip + 0.09 * sandgrains + 0.056 * lime,
        0.,
    )
}
pub(super) fn cedar(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let t = p.x * 9. + 0.013 * fb(p, vec2(27., 3.));
    let board = hash11(modulo(floor(t), 9.));
    let joint = min(fract(t), 1. - fract(t));
    let width = ss(0.019, 0.07, joint);
    let q = p + vec2(0.006 * fb(p, vec2(9., 3.)) + 0.001 * fb(p, 25.), 0.);
    let fibre = fb(q, vec2(109., 8.)) + 0.24 * pn(q, vec2(440., 21.));
    let charred = ss(0.25, 0.62, fibre + 0.19 * fb(q, 7.));
    let shine = ss(0.17, 0.4, fb(q, vec2(45., 3.)));
    let mut c = ink(
        vec3(0.049, 0.042, 0.035),
        vec3(0.288, 0.245, 0.217),
        0.14 + 0.24 * board + 0.38 * fibre + 0.15 * shine,
    );
    c *= mix(0.21, 1., ss(0.01, 0.058, joint)) * (1. - 0.38 * charred);
    RawSurface(
        c * (1. + 0.28 * local),
        0.12 + 0.51 * width + 0.081 * fibre - 0.11 * charred + 0.016 * sand + 0.036 * pores,
        0.45 + 0.235 * charred + 0.15 * fibre - 0.14 * shine,
        0.,
    )
}
pub(super) fn brass(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, sand, .. } = fields;
    let brush = pn(p, vec2(4., 743.)) + 0.5 * pn(p, vec2(34., 968.));
    let wear = fb(p, 6.) + 0.43 * fb(p, 52.);
    let thin = ss(0.56, 0.77, pn(p, vec2(11., 515.)));
    let c = ink(
        vec3(0.715, 0.422, 0.157),
        vec3(1., 0.828, 0.435),
        0.72 + 0.35 * wear + 0.13 * brush,
    );
    RawSurface(
        c * (1. + 0.051 * local + 0.025 * sand),
        0.5 + 0.099 * brush + 0.042 * sand - 0.18 * thin + 0.032 * wear,
        0.302 + 0.104 * brush + 0.165 * wear + 0.17 * thin,
        0.986,
    )
}
pub(super) fn celadon(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let q = p + 0.0032 * drift(p, 31.) + 0.019 * drift(p, 6.);
    let a = vor(q, 14., 1.);
    let b = vor(q + 0.0012 * drift(p, 51.), 26., 0.98);
    let threads = 1. - ss(0.012, 0.036, a.edge);
    let fine = (1. - ss(0.002, 0.028, b.edge)) * (0.34 + 0.53 * ss(-0.01, 0.34, fb(p, 6.)));
    let cobweb = max(threads, fine);
    let mood = fb(p, 5.);
    let freckles = ss(0.45, 0.71, pn(p, 143.) + 0.35 * pn(p, 80.));
    let mut c = ink(
        vec3(0.128, 0.228, 0.166),
        vec3(0.482, 0.626, 0.457),
        0.275 + 0.097 * a.seed + 0.36 * mood + 0.09 * fb(p, 48.),
    );
    c = mix(
        c,
        vec3(0.108, 0.125, 0.074),
        cobweb * 0.71 + freckles * 0.23,
    );
    RawSurface(
        c * (1. + 0.28 * local),
        0.5 + 0.15 * mood + 0.011 * pn(p, 180.) - 0.062 * cobweb + 0.008 * pores,
        0.135 + 0.049 * mood + 0.055 * cobweb + 0.016 * sand,
        0.,
    )
}
// Cylindrical ribs. A small radius in the valleys keeps transmitted light continuous.
pub(super) fn glass(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let flow = vec2(p.x + 0.00028 * pn(p, vec2(8., 4.)), p.y);
    let t = fract(flow.x * 24.) * 2. - 1.;
    let lens = sqrt(max(0., 1. - 0.996 * t * t));
    let arc = mix(lens, 0.086 + 2.72 * (1. - abs(t)), ss(0.92, 1., abs(t)));
    let stria = fb(flow, vec2(110., 4.));
    let c = vec3(0.965, 0.915, 0.828) * (1. + 0.031 * local + 0.014 * stria);
    RawSurface(
        c,
        0.158 + 0.67 * arc + 0.017 * stria + 0.004 * pores,
        0.075 + 0.037 * stria + 0.008 * sand + 0.024 * pores,
        0.,
    )
}
pub(super) fn walnut(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let mut d = (p - vec2(0.343, 0.68) + 0.5).fract_gl() - 0.5;
    let mut e = (p - vec2(0.81, 0.18) + 0.5).fract_gl() - 0.5;
    d *= vec2(5., 9.);
    e *= vec2(7., 12.);
    let bed = gauss(d) + gauss(e);
    let curl = pn(p, vec2(2., 3.));
    let mut q = p;
    q.y += 0.029 * curl
        + 0.006 * pn(p, vec2(2., 11.))
        + 0.11 * d.y * gauss(d)
        + 0.068 * e.y * gauss(e);
    let fibre = fb(q, vec2(6., 105.));
    let ring = q.y * 23. + pn(q, vec2(2., 12.)) * 0.79 + 0.18 * fb(q, vec2(6., 40.)) + 0.35 * bed;
    let spring = 0.5 + 0.5 * cos(TAU * ring);
    let late = pow(spring, 4.);
    let annual = fb(q, vec2(3., 29.));
    let vessels = ss(
        0.32,
        0.75,
        pn(q, vec2(31., 489.)) + 0.44 * pn(q, vec2(5., 130.)),
    );
    let black = gauss(d * 3.4) + gauss(e * 4.);
    let mut c = ink(
        vec3(0.182, 0.072, 0.035),
        vec3(0.663, 0.348, 0.164),
        0.425 + 0.39 * annual + 0.17 * fibre + 0.08 * spring - 0.21 * late - 0.24 * bed
            + 0.08 * curl,
    );
    c *= 1. - 0.25 * vessels - 0.63 * black;
    RawSurface(
        c * (1. + 0.31 * local + 0.035 * sand),
        0.53 + 0.083 * fibre + 0.041 * annual - 0.17 * vessels - 0.074 * late - 0.17 * black
            + 0.022 * pores,
        0.328 + 0.064 * fibre + 0.19 * vessels + 0.038 * late + 0.031 * sand,
        0.,
    )
}
pub(super) fn basket(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let q = p + 0.0016 * drift(p, 8.);
    let n = vec2(18., 26.);
    let u = q * n;
    let x = u.fract_gl() - 0.5;
    let id = mod2(u.floor(), n);
    let arc = cos2(PI * (u - 0.5));
    let w = arc.x * arc.y;
    let stake = (1. - ss(0.301, 0.403, abs(x.x))) * (0.8 + 0.20 * cos(x.x * 6.28));
    let strip = (1. - ss(0.41, 0.478, abs(x.y))) * (0.89 + 0.11 * cos(x.y * 6.28));
    let a = stake * (0.54 + 0.28 * w);
    let b = strip * (0.56 - 0.28 * w);
    let f = vec2(pn(q, vec2(435., 11.)), pn(q, vec2(13., 498.)));
    let t = ss(-0.048, 0.048, b - a);
    let reed = mix(f.x, f.y, t);
    let tone = mix(hash11(id.x + 31.), hash11(id.y + 23.), t);
    let h = max(a, b);
    let c = ink(
        vec3(0.24, 0.105, 0.044),
        vec3(0.847, 0.578, 0.291),
        0.19 + 0.35 * tone + 0.18 * reed + 0.15 * t + 0.107 * fb(p, 7.),
    );
    RawSurface(
        c * (0.45 + 0.55 * ss(0.06, 0.54, h)) * (1. + local * 0.22 + 0.052 * sand),
        0.05 + h + 0.022 * reed + 0.008 * sand + 0.014 * pores,
        0.477 + 0.12 * reed + 0.06 * pores + 0.084 * sand,
        0.,
    )
}
pub(super) fn linen(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let q = p + 0.0014 * drift(p, 38.) + 0.001 * drift(p, 10.);
    let coord = q * 74.;
    let uv = coord.fract_gl() - 0.5;
    let wave = cos2(PI * (coord - 0.5));
    let slub = vec2(pn(q, vec2(98., 9.)), pn(q, vec2(9., 82.)));
    let width = uv.abs() * (0.97 + 0.173 * slub);
    let yarn = sqrt2((1. - width * width * 4.46).max(Vec2::ZERO));
    let twist = wave.x * wave.y;
    let h = yarn * (0.50 + 0.25 * vec2(twist, -twist));
    let t = ss(-0.07, 0.07, h.y - h.x);
    let top = max(h.x, h.y);
    let fibre = mix(
        cos(TAU * (q.x * 301. + q.y * 119.)),
        cos(TAU * (q.y * 308. - q.x * 128.)),
        t,
    );
    let b = mix(slub.x, slub.y, t);
    let fuzz = 0.31 * pn(p, 578.) + 0.62 * sand;
    let c = ink(
        vec3(0.46, 0.325, 0.232),
        vec3(0.96, 0.879, 0.718),
        0.405 + 0.19 * t + 0.26 * b + 0.23 * fuzz + 0.11 * fb(p, 5.),
    );
    RawSurface(
        c * (0.63 + 0.37 * ss(0.06, 0.53, top)) * (1. + 0.21 * local),
        0.085 + top + 0.037 * fibre + 0.092 * fuzz + 0.035 * b + 0.029 * pores,
        0.779 + 0.09 * fuzz + 0.071 * b,
        0.,
    )
}
pub(super) fn terry(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let q = p + 0.0017 * drift(p, 12.) + 0.0007 * drift(p, 86.);
    let mut pile = 0.0;
    let mut fleck = 0.0;
    for j in 0..2 {
        let v = q + vec2(0.347, 0.876) * (j as f32);
        let a = vor(v, vec2(79., 67.), 0.72);
        let angle = a.seed * TAU + pn(p, 6.) * 0.85;
        let c = vec2(cos(angle), sin(angle));
        let d = Mat2::from_cols_array(&[c.x, c.y, -c.y, c.x]) * a.offset;
        let w = length(d * vec2(1.4, 0.82));
        let mut yarn = bell((w - 0.325) * 7.6) * (0.87 + 0.16 * a.seed);
        yarn *= 1. - ss(0.395, 0.636, a.r);
        if yarn > pile {
            fleck = a.seed - 0.5;
        }
        pile = max(pile, yarn);
    }
    let b = fb(p, 13.) + 0.43 * fb(p, 51.);
    let fibre = 0.46 * pn(p, 442.) + 0.54 * sand;
    let h = 0.268 + 0.414 * pile + 0.167 * b + 0.106 * fibre + 0.029 * pores;
    let c = vec3(0.935, 0.878, 0.794)
        * (0.83 + 0.144 * pile + 0.054 * fleck + 0.063 * b + 0.064 * fibre + 0.19 * local);
    RawSurface(c, h, 0.82 + 0.092 * fibre - 0.105 * pile, 0.)
}
// Shear by an integer number of periods, then fault along beds of unequal scale.
pub(super) fn basalt(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let q = vec2(p.x, p.y - p.x) + 0.069 * drift(p, 4.) + 0.009 * drift(p, 23.);
    let field = fb(q, vec2(4., 7.));
    let fold = abs(fb(q, vec2(4., 17.)));
    let bed = 1. - abs(pn(q, vec2(3., 10.)) + 0.35 * pn(q, vec2(12., 26.)));
    let g = vor(q, vec2(5., 8.), 0.97);
    let a = vor(q + 0.012 * drift(q, 14.), vec2(13., 26.), 1.);
    let ridge = pow(max(0.0, g.edge), 0.51);
    let fault = ss(0.004, 0.093, g.edge);
    let r = fb(q, vec2(31., 78.)) + 0.34 * fb(p, 150.);
    let vein = 1. - ss(0., 0.023, a.edge + 0.018 * r);
    let flake = ss(0.27, 0.35, r + 0.2 * pores);
    let h = 0.19
        + 0.22 * field
        + 0.18 * bed
        + 0.11 * ridge
        + 0.166 * fault
        + 0.111 * g.seed * fault
        + 0.069 * r
        - 0.13 * fold
        - 0.061 * vein
        + 0.033 * pores
        + 0.008 * sand;
    let mut c = ink(
        vec3(0.113, 0.105, 0.093),
        vec3(0.428, 0.388, 0.308),
        0.28 + 0.37 * field + 0.29 * g.seed + 0.32 * r - 0.23 * fold,
    );
    c *= 0.56 + 0.44 * fault;
    c = mix(
        c,
        vec3(0.146, 0.158, 0.166),
        0.34 * ss(0.06, 0.38, fb(p, 3.)) + 0.29 * vein,
    );
    RawSurface(
        c * (1. + 0.17 * flake + 0.31 * local + 0.095 * sand),
        h,
        0.676 + 0.156 * r + 0.057 * vein + 0.089 * sand - 0.087 * bed,
        0.,
    )
}
pub(super) fn wetrock(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let mut q = p + 0.049 * drift(p, 4.);
    q.y += 0.084 * sin(TAU * p.x);
    let g = vor(q, vec2(6., 10.), 1.);
    let grit0 = fb(q, vec2(12., 26.));
    let wear = fb(q, vec2(4., 7.));
    let edge = ss(0.0, 0.21, g.edge);
    let shelf = pow(edge, 0.74) * (0.52 + 0.44 * g.seed);
    let granular = fb(p, 69.) + 0.32 * fb(p, 220.);
    let wet = ss(
        -0.184,
        0.08,
        0.44 * edge - 0.38 + wear * 0.73 + 0.46 * grit0,
    );
    let h = 0.283
        + 0.342 * shelf
        + 0.193 * wear
        + 0.115 * grit0
        + 0.051 * granular
        + 0.009 * sand
        + 0.04 * pores;
    let mut c = ink(
        vec3(0.075, 0.07, 0.062),
        vec3(0.327, 0.314, 0.286),
        0.225 + 0.15 * edge + 0.19 * g.seed + 0.365 * grit0 + 0.31 * granular,
    );
    c *= 0.817 + 0.183 * edge - 0.28 * wet;
    RawSurface(
        c * (1. + 0.43 * local + 0.108 * sand),
        h,
        mix(0.515, 0.114, wet) + 0.112 * granular + 0.024 * sand,
        0.,
    )
}
pub(super) fn moss(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let q = p + 0.027 * drift(p, 6.);
    let c = vor(q, 9., 1.);
    let mound = 1. - ss(0.16, 0.73, c.r);
    let f = fb(q, 6.) + 0.41 * fb(q, 23.);
    let bed = ss(-0.255, 0.205, 0.77 * f + 0.54 * mound - 0.16);
    let flecks = fb(p, 94.);
    let mut tips = 0.;
    for i in 0..3 {
        let bud = vor(p + vec2(0.169, 0.387) * (i as f32), 132., 0.96);
        let t = bud.seed * TAU;
        let v = Mat2::from_cols_array(&[cos(t), sin(t), -sin(t), cos(t)]) * bud.offset;
        let b = gauss(v * vec2(6.8, 2.4)) * (0.69 + 0.47 * bud.seed);
        tips = max(tips, b);
    }
    let fresh = ss(-0.09, 0.491, f + 0.52 * flecks + 0.23 * tips);
    let under = ink(
        vec3(0.08, 0.074, 0.035),
        vec3(0.326, 0.342, 0.097),
        0.21 + 0.75 * flecks + 0.36 * tips,
    );
    let growth = ink(
        vec3(0.157, 0.229, 0.045),
        vec3(0.622, 0.698, 0.175),
        0.115 + 0.48 * fresh + 0.22 * flecks + 0.29 * tips,
    );
    let pigment = ink(under, growth, bed);
    RawSurface(
        pigment * (0.88 + 0.38 * local + 0.153 * sand + 0.15 * tips),
        0.165
            + 0.34 * bed
            + 0.127 * mound
            + 0.123 * f
            + 0.109 * flecks
            + 0.096 * tips
            + 0.017 * sand
            + 0.033 * pores,
        0.723 + 0.14 * flecks - 0.17 * tips + 0.092 * sand,
        0.,
    )
}
pub(super) fn leaf(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let x = p.x - 0.5 + 0.019 * sin(TAU * p.y) + 0.004 * pn(p, 4.);
    let a = abs(fract(x + 0.5) - 0.5);
    let rib = bell(a * 92.);
    let f = fb(p, 6.);
    let y = p.y + 0.023 * f - 0.81 * a + 0.61 * a * a + 0.003 * fb(p, 46.);
    let stripes = y * 9. + 0.21 * sin(x * TAU);
    let mid = sin(stripes * PI);
    let crown = bell(mid * 7.5) * (1. - ss(0.31, 0.5, a));
    let wrinkle = abs(mid) * 0.97;
    let u = vec2(p.x, y);
    let fine = bell(sin(3.14159 * 6. * stripes + 0.59 * pn(u, 22.)) * 3.);
    let web = 1. - ss(0.0, 0.075, vor(p + 0.002 * drift(p, 29.), 78., 0.96).edge);
    let grain = fb(u, vec2(47., 112.));
    let tone = 0.188
        + 0.36 * f
        + 0.195 * grain
        + 0.16 * ss(0.49, 0.72, wrinkle)
        + 0.129 * fine
        + 0.065 * web;
    let mut c = ink(vec3(0.04, 0.154, 0.076), vec3(0.264, 0.473, 0.126), tone);
    c = ink(
        c,
        vec3(0.718, 0.793, 0.321),
        0.57 * rib + 0.26 * crown * (1. - rib),
    );
    let h = 0.316
        + 0.29 * rib
        + 0.127 * crown
        + 0.111 * wrinkle
        + 0.089 * f
        + 0.026 * grain
        + 0.019 * web
        + 0.024 * fine
        + 0.024 * pores;
    RawSurface(
        c * (1. + 0.284 * local + 0.048 * sand),
        h,
        0.295 + 0.11 * grain + 0.044 * web + 0.041 * sand + 0.08 * rib,
        0.,
    )
}
// Each generation of fronds has its own wrapped jittered grid and leaf count.
pub(super) fn fern(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let f = fb(p, 16.);
    let mut h = 0.14 + 0.052 * f;
    let mut c = ink(
        vec3(0.033, 0.074, 0.034),
        vec3(0.176, 0.243, 0.071),
        0.21 + 0.53 * f,
    );
    for k in 0..4 {
        let band = k as f32;
        let n = Vec2::splat(3. + modulo(band, 2.));
        let u = p * n + vec2(0.361, 0.569) * band;
        for j in -1..=1 {
            for i in -1..=1 {
                let o = vec2(i as f32, j as f32);
                let s = hash32(mod2(u.floor() + o, n) + band * 11.);
                let mut v = u.fract_gl() - o - 0.5 - (s.xy() - 0.5) * 0.886;
                let t = TAU * s.z;
                v = Mat2::from_cols_array(&[cos(t), sin(t), -sin(t), cos(t)]) * v;
                let y = v.y / (0.522 + 0.25 * s.x);
                if abs(y) > 1. {
                    continue;
                }
                let x0 = v.x - 0.071 * sin(y * 3. + s.y * 4.);
                let x = abs(x0);
                let w =
                    (0.143 + 0.138 * s.z) * pow(max(0.001, 1. - y * y), 0.47) * (0.945 - 0.28 * y);
                if x > w + 0.015 {
                    continue;
                }
                let span = x / max(0.01, w);
                let b = (y + 1. - x * 0.689 - 0.094 * span * span) * (9. + floor(3. * s.y))
                    + 0.213 * sign(x0);
                let phase = abs(fract(b + 0.5) - 0.5);
                let r = phase
                    / max(
                        0.031,
                        0.411
                            * sqrt(max(0.001, 1. - span * span))
                            * (0.82 + 0.14 * sin(span * 12. + 3.)),
                    );
                let leaflet = (1. - ss(0.87, 1.1, r)) * (1. - ss(0.89, 1., span));
                let stem = 1. - ss(0.004, 0.009, x * (1. + 0.53 * y));
                let coverage = max(stem, leaflet) * (1. - ss(0.95, 1., abs(y)));
                let rib = bell(phase * 23.);
                let blade = ink(
                    vec3(0.054, 0.145, 0.041),
                    vec3(0.507, 0.657, 0.16),
                    0.042
                        + 0.17 * band / 3.
                        + 0.20 * s.z
                        + 0.22 * y
                        + 0.13 * span
                        + 0.12 * rib
                        + 0.34 * stem
                        + 0.11 * f,
                );
                c = mix(c, blade * (1. - 0.22 * min(1., r)), coverage);
                h = mix(
                    h,
                    0.305 + 0.145 * band + 0.083 * stem + 0.061 * rib - 0.086 * min(1., r)
                        + 0.051 * y,
                    coverage,
                );
            }
        }
    }
    RawSurface(
        c * (1. + 0.29 * local + 0.049 * sand),
        h + 0.013 * f + 0.013 * pores,
        0.476 + 0.065 * f + 0.081 * sand,
        0.,
    )
}
pub(super) fn cast(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let f = fb(p, vec2(5., 4.)) + 0.34 * fb(p, 61.);
    let grit0 = pn(p, 490.) * 0.46 + fb(p, 117.);
    let formwork = pn(p, vec2(49., 2.)) + 0.47 * pn(p, vec2(115., 7.));
    let g = vor(p + 0.001 * drift(p, 70.), 33., 0.9);
    let mut hole = (1. - ss(0.061, 0.145, g.r / (0.418 + g.seed * 0.917))) * ss(0.58, 0.73, g.seed);
    let a = vor(p, 89., 1.);
    hole = max(
        hole,
        0.58 * (1. - ss(0.04, 0.189, a.r)) * ss(0.48, 0.8, a.seed),
    );
    let aggregate = ss(0.34, 0.62, grit0);
    let h = 0.511 + 0.07 * f + 0.046 * grit0 - 0.337 * hole
        + 0.013 * formwork
        + 0.021 * sand
        + 0.061 * pores;
    let mut c = ink(
        vec3(0.448, 0.422, 0.368),
        vec3(0.807, 0.784, 0.708),
        0.46 + 0.39 * f + 0.243 * grit0 + 0.072 * formwork,
    );
    c *= 1. - 0.391 * hole - 0.148 * aggregate;
    RawSurface(
        c * (1. + 0.34 * local + 0.065 * sand),
        h,
        0.59 + 0.092 * f + 0.18 * hole + 0.117 * grit0 + 0.091 * sand,
        0.,
    )
}
pub(super) fn slate(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let q = p + 0.016 * drift(p, 6.) + 0.005 * drift(p, 26.) + 0.0015 * drift(p, 83.);
    let g = vor(q, vec2(3., 4.), 0.84);
    let variation = fb(p, 44.) + 0.38 * fb(p, 132.);
    let edge = g.edge + 0.006 * variation;
    let stone = ss(0.006, 0.027, edge);
    let flank = ss(0.011, 0.067, edge);
    let cleave = fb(q, vec2(6., 14.));
    let layer = 0.43
        + 0.17 * g.seed
        + 0.076 * cleave
        + 0.044 * variation
        + 0.027 * pores
        + 0.046 * dot(g.offset, g.offset.yx());
    let h = mix(
        0.186 + 0.082 * variation + 0.024 * sand,
        layer - 0.093 * (1. - flank),
        stone,
    );
    let water = ss(
        0.07,
        0.19,
        fb(p, 4.) - 0.59 * cleave - 0.172 * g.seed + 0.163,
    ) * stone;
    let joint = vec3(0.527, 0.471, 0.368) * (1. + 0.487 * variation);
    let mut c = ink(
        vec3(0.136, 0.128, 0.119),
        vec3(0.348, 0.345, 0.323),
        0.32 + 0.41 * g.seed + 0.35 * cleave + 0.22 * variation,
    );
    c = mix(joint, c * (0.96 - 0.25 * water), stone);
    RawSurface(
        c * (1. + 0.29 * local + 0.065 * sand),
        mix(h, 0.508, 0.21 * water),
        mix(0.58, 0.103, water) + 0.074 * variation + 0.034 * sand,
        0.,
    )
}
// The fracture in a chip is determined by the angular bisector of neighbouring grains.
fn inclusion(t: f32) -> Vec3 {
    if t < 0.19 {
        return vec3(0.194, 0.159, 0.125);
    }
    if t < 0.35 {
        return vec3(0.462, 0.274, 0.158);
    }
    if t < 0.54 {
        return vec3(0.887, 0.824, 0.687);
    }
    if t < 0.74 {
        return vec3(0.604, 0.516, 0.407);
    }
    if t < 0.84 {
        return vec3(0.756, 0.452, 0.191);
    }
    vec3(0.977, 0.935, 0.878)
}
pub(super) fn terrazzo(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let b = fb(p, 6.);
    let fleck = fb(p, 137.);
    let mut c = ink(
        vec3(0.478, 0.333, 0.224),
        vec3(0.837, 0.707, 0.537),
        0.56 + 0.24 * b + 0.178 * fleck + 0.123 * pores,
    );
    let mut hard = 0.;
    for i in 0..3 {
        let k = i as f32;
        let q = p + 0.0016 * drift(p, 48.) + 0.00031 * drift(p, 143.);
        let chip = vor(
            q + 0.158 * k,
            if i == 0 {
                123.
            } else if i == 1 {
                47.
            } else {
                19.
            },
            1.,
        );
        let size = hash11(chip.seed * 213.41);
        let outline = mix(chip.edge, 0.57 - chip.r, 0.29);
        let threshold = mix(0.39, 0.04, size);
        let mut t = ss(threshold - 0.031, threshold + 0.047, outline);
        t *= ss(
            0.09 + 0.187 * k,
            0.18 + 0.187 * k,
            hash11(chip.seed * 317.21),
        );
        t *= ss(0.018, 0.079, chip.edge);
        let fragment = inclusion(chip.seed) * (1. + 0.105 * fleck + 0.087 * (size - 0.5));
        c = mix(c, fragment, t * (0.75 + 0.107 * k));
        hard = max(hard, t);
    }
    RawSurface(
        c * (1. + 0.19 * local + 0.047 * sand),
        0.468 + 0.038 * b + 0.039 * fleck + 0.067 * hard + 0.017 * sand + 0.027 * pores,
        0.393 + 0.078 * fleck + 0.033 * sand - 0.143 * hard,
        0.,
    )
}
pub(super) fn pebbles(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let q = p + 0.021 * drift(p, 4.);
    let g = vor(q, vec2(7., 10.), 0.91);
    let fine = fb(q, 46.) + 0.33 * fb(p, 134.);
    let radius = length(g.offset);
    let border_r = g.edge - 0.012 + 0.011 * fine;
    let stone = ss(0.001, 0.052, border_r);
    let convex = sqrt(max(
        0.001,
        1. - sq(radius / (radius + max(0.001, border_r) * 0.71)),
    ));
    let h = 0.073 + 0.025 * fine + (0.566 + 0.216 * g.seed) * convex * stone + 0.016 * pores;
    let f = fb(q + g.seed, vec2(13., 7.));
    let stripe = bell((f - 0.17) * 36.) * ss(0.59, 0.78, hash11(g.seed * 51.));
    let mut c = ink(
        vec3(0.105, 0.1, 0.086),
        vec3(0.648, 0.602, 0.526),
        0.047 + 0.92 * sq(g.seed) + 0.096 * f + 0.114 * fine,
    );
    c *= mix(
        vec3(0.873, 0.916, 0.997),
        vec3(1.1, 0.899, 0.766),
        hash11(g.seed * 78.),
    );
    c = ink(c, vec3(0.736, 0.685, 0.548), 0.376 * stripe);
    c = mix(vec3(0.089, 0.074, 0.051), c, stone);
    RawSurface(
        c * (1. + 0.027 * sand + 0.212 * local),
        h,
        mix(0.656, 0.419 - 0.216 * convex, stone) + 0.112 * fine + 0.035 * sand,
        0.,
    )
}
pub(super) fn steel(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, sand } = fields;
    let mill = pn(p, vec2(591., 9.)) + 0.43 * pn(p, vec2(295., 3.));
    let f = fb(p, 4.) + 0.52 * fb(p, 33.);
    let chip = ss(0.549, 0.797, pn(p, 286.) + 0.105 * sand + 0.38 * f);
    let scrape = ss(
        0.672,
        0.817,
        pn(p + vec2(0., p.x), vec2(7., 528.)) + 0.268 * f,
    );
    let hair = ss(
        0.672,
        0.89,
        pn(p + vec2(0.011 * sin(TAU * p.y), 0.), vec2(602., 19.)) + 0.279 * mill + 0.21 * f,
    );
    let expose = sat(0.818 * chip + 0.62 * hair + 0.417 * scrape);
    let mut c = ink(
        vec3(0.089, 0.079, 0.064),
        vec3(0.252, 0.247, 0.233),
        0.317 + 0.671 * f + 0.16 * mill,
    );
    c = ink(c, vec3(0.604, 0.559, 0.499), expose);
    RawSurface(
        c * (1. + 0.218 * local + 0.067 * sand),
        0.5 + 0.074 * mill + 0.065 * f + 0.039 * sand - 0.184 * expose + 0.025 * pores,
        0.382 + 0.146 * f + 0.106 * mill - 0.156 * expose + 0.053 * sand,
        0.772 + 0.204 * expose,
    )
}
// Surface normals carry the motion of the spring. No painted highlights in the colour map.
pub(super) fn water(p: Vec2, fields: Local) -> RawSurface {
    let Local { local, pores, .. } = fields;
    let q = p + 0.054 * drift(p, 3.);
    let swell = pn(q, vec2(3., 8.));
    let crest = pn(q + 0.021 * drift(p, 6.), vec2(8., 19.));
    let ripples = pn(q, vec2(11., 42.));
    let capillary = pn(p, vec2(24., 74.));
    let roll = sin(TAU * (p.x * 4. + p.y * 7. + 0.234 * pn(p, 5.)));
    let h =
        0.5 + 0.174 * swell + 0.122 * crest + 0.073 * roll + 0.042 * ripples + 0.016 * capillary;
    let c = vec3(0.471, 0.822, 0.799) * (1. + 0.06 * local + 0.032 * swell);
    RawSurface(c, h, 0.046 + 0.016 * ripples + 0.016 * pores, 0.)
}
