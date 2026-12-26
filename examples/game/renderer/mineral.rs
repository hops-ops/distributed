//! Joint-free split limestone for the paver crowns. XY tangent slope, Z tint,
//! A sediment affinity. All waves and value noise close on the unit torus.
const N: usize = 256;
fn hash(x: i32, y: i32, s: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x1b873593)
        ^ (y as u32).wrapping_mul(0x85ebca6b)
        ^ s.wrapping_mul(0xc2b2ae35);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846ca68b);
    (h ^ (h >> 16)) as f32 / 4294967296.
}
fn ss(a: f32, b: f32, v: f32) -> f32 {
    let x = ((v - a) / (b - a)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}
fn rock_noise(x: f32, y: f32, m: i32, n: i32, s: u32) -> f32 {
    let (u, v) = (x * m as f32, y * n as f32);
    let (i, j) = (u.floor() as i32, v.floor() as i32);
    let cell = |i: i32, j: i32| hash(i.rem_euclid(m), j.rem_euclid(n), s) - 0.5;
    let (a, b) = (ss(0., 1., u - u.floor()), ss(0., 1., v - v.floor()));
    (cell(i, j) * (1. - a) + cell(i + 1, j) * a) * (1. - b)
        + (cell(i, j + 1) * (1. - a) + cell(i + 1, j + 1) * a) * b
}

fn sample(x: f32, y: f32) -> [f32; 3] {
    let layer = |m, n, s| rock_noise(x, y, m, n, s);
    let warp = layer(4, 7, 19) * 0.084
        + layer(13, 11, 4) * 0.026
        + layer(28, 21, 6) * 0.012
        + layer(68, 83, 21) * 0.006;
    let u = x + layer(9, 7, 7) * 0.052;
    let v = y + warp;
    let lamina = rock_noise(u, v, 4, 11, 15)
        + rock_noise(u, v, 12, 26, 12) * 0.36
        + rock_noise(x, v, 14, 59, 3) * 0.14;
    let fines = layer(77, 103, 23) + 0.55 * layer(198, 199, 48);
    let fold = rock_noise(x, v, 9, 24, 71) * 0.7 + layer(31, 41, 24) * 0.27 + fines * 0.11;
    let beds = ss(-0.08, -0.03, lamina) + ss(0.22, 0.26, lamina + 0.23 * fold);
    // Discontinuous shelves over a wrinkled bedding plane, broken by
    // narrow joints. The two fracture families meet at oblique angles.
    let corrugation = rock_noise(u - v, v, 5, 3, 52)
        + 0.21 * rock_noise(u, v, 13, 15, 17)
        + 0.072 * layer(43, 52, 51)
        + 0.032 * fines;
    let edge = rock_noise(x, v, 6, 4, 81) + 0.11 * rock_noise(u, v, 23, 17, 22) + 0.051 * fines;
    let crack = (1. - ss(0.000, 0.034, corrugation.abs())) * ss(-0.21, 0.22, fold + edge * 0.6);
    let vein = (1. - ss(0.0, 0.028, edge.abs())) * ss(-0.20, 0.22, corrugation + lamina);
    let ridge = (1. - ss(0.0, 0.056, (lamina + 0.17).abs())) * ss(-0.18, 0.22, fold);
    let flake = ss(0.13, 0.172, fold + 0.11 * fines);
    let pits = ss(
        0.29,
        0.52,
        layer(91, 107, 39) + 0.48 * fines + 0.13 * lamina,
    );
    let quartz = ss(0.37, 0.56, fines + 0.18 * layer(13, 15, 14));
    let grit = layer(255, 256, 73);
    let relief = 0.87 * lamina + 0.091 * fines + 0.16 * fold + 0.23 * beds + 0.035 * grit
        - 0.27 * crack
        + 0.15 * flake
        - 0.207 * pits
        - 0.065 * ridge
        + 0.085 * vein;
    let tone = 0.50 + 0.11 * lamina + 0.087 * fold + 0.062 * fines + 0.044 * grit + 0.033 * beds
        - 0.048
        - 0.39 * crack
        + 0.13 * ridge
        - 0.19 * pits
        + 0.15 * quartz
        + 0.059 * flake
        + 0.249 * vein;
    let dirt = 0.26 - 0.27 * lamina - 0.41 * fold + 0.46 * crack + 0.27 * pits + 0.061 * fines
        - 0.186 * vein;
    [relief, tone, dirt]
}
pub fn bake() -> Vec<u8> {
    let data = (0..N * N)
        .map(|i| sample((i % N) as f32 / N as f32, (i / N) as f32 / N as f32))
        .collect::<Vec<_>>();
    let h = |x: usize, y: usize| data[(x % N) + (y % N) * N][0];
    let mut packed = Vec::with_capacity(N * N * 4);
    for (i, &[_, tone, dirt]) in data.iter().enumerate() {
        let (x, y) = (i % N, i / N);
        let slope = [h(x + N - 1, y) - h(x + 1, y), h(x, y + N - 1) - h(x, y + 1)];
        let normal = (1. + slope[0] * slope[0] + slope[1] * slope[1])
            .sqrt()
            .recip();
        packed.extend(
            [
                0.5 + 0.5 * slope[0] * normal,
                0.5 + 0.5 * slope[1] * normal,
                tone,
                dirt,
            ]
            .map(|v| (v.clamp(0., 1.) * 255.).round() as u8),
        );
    }
    packed
}
