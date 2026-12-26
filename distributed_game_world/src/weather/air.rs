//! Solar and atmospheric transport adapted from AllWeatherJS 0.3.0.
//! Heights in the optical model are kilometres. Local air and terrain use
//! metres. Beam and diffuse tables follow Bruneton and Hillaire respectively.
use glam::{dvec3, DVec3};
use std::{
    f64::consts::{PI, TAU},
    sync::OnceLock,
};

const R: f64 = 6360.;
const TOP: f64 = 100.;
const RAYLEIGH: DVec3 = dvec3(0.005802, 0.013558, 0.03310);
const OZONE: DVec3 = dvec3(0.000650, 0.001881, 0.000085);
const AEROSOL: f64 = 0.003996;
const LOSS: f64 = 0.00444;
const ALBEDO: f64 = 0.3;
const DAYLIGHT_VIEW: usize = 40;
const DAYLIGHT_SUN: usize = 45;
const DAYLIGHT_BACK: usize = 16;
const DAYLIGHT_BELOW: usize = 12;
const SUN_SAMPLES: usize = 96;

/// Solar time, day of year, latitude and north rotation (degrees).
/// East is +X, +Y is up and unrotated north is -Z.
pub fn sun_position(hour: f64, day: f64, latitude: f64, north: f64) -> DVec3 {
    let (sd, cd) = (23.44_f64.to_radians() * (TAU * (day - 81.) / 365.).sin()).sin_cos();
    let (sa, ca) = latitude.to_radians().sin_cos();
    let (sh, ch) = ((hour - 12.) * PI / 12.).sin_cos();
    let (sy, cy) = north.to_radians().sin_cos();
    let east = -cd * sh;
    let pole = sd * ca - cd * sa * ch;
    dvec3(
        cy * east + sy * pole,
        sd * sa + cd * ca * ch,
        sy * east - cy * pole,
    )
}

/// Optical length in an exponential layer. Stable at grazing incidence and
/// symmetric when the endpoints are reversed.
pub fn layer_path(distance: f64, a: f64, b: f64, base: f64, height: f64) -> Option<f64> {
    if ![distance, a, b, base, height].iter().all(|x| x.is_finite())
        || distance < 0.
        || height <= 0.
    {
        return None;
    }
    let span = (b - a).abs() / height;
    let density = ((base - a.min(b)) / height).min(5.).exp();
    Some(
        distance
            * density
            * if span > 1e-5 {
                -(-span).exp_m1() / span
            } else {
                1. - span * 0.5
            },
    )
}

#[derive(Clone, Copy, Debug)]
pub struct Profile {
    pub base: f64,
    pub extinction: DVec3,
}
impl Profile {
    pub fn new(base: f64, clouds: f64, fog: f64, rain: f64, snow: f64) -> Self {
        Self {
            base,
            extinction: dvec3(
                0.000118 + 0.000043 * clouds,
                0.000015 + 0.013 * fog * fog,
                0.00123 * rain + 0.00187 * snow,
            ),
        }
    }
    pub fn transmission(self, distance: f64, from: f64, to: f64) -> Option<f64> {
        let path = |height| layer_path(distance, from, to, self.base, height);
        Some(
            (-self
                .extinction
                .dot(dvec3(path(867.)?, path(89.)?, path(270.)?)))
            .exp(),
        )
    }
}

fn densities(z: f64) -> DVec3 {
    dvec3(
        (-z / 8.).exp(),
        (-z / 1.2).exp(),
        (1. - (z - 25.).abs() / 15.).max(0.),
    )
}
fn solar_tangent(z: f64) -> f64 {
    -(1. - (R / (R + z)).powi(2)).sqrt()
}
fn tangent(z: f64) -> f64 {
    -(z * (2. * R + z)).sqrt() / (R + z)
}
fn to_space(z: f64, mu: f64) -> f64 {
    let b = (R + z) * mu;
    (b * b + (TOP - z) * (2. * R + TOP + z)).sqrt() - b
}
fn path(z: f64, mu: f64) -> (f64, bool) {
    let b = (R + z) * mu;
    let q = z * (2. * R + z);
    if mu < 0. && b * b >= q {
        (q / (-b + (b * b - q).sqrt()), true)
    } else {
        (to_space(z, mu), false)
    }
}
fn along(z: f64, mu: f64, t: f64) -> f64 {
    let r = R + z;
    ((r * r + t * (t + 2. * r * mu)).sqrt() - R).max(0.)
}

/// Direct transmittance from space. Integrate on both sides of the closest
/// point with quadratic steps to resolve the thin aerosol layer at sunrise.
pub fn solar_beam(z: f64, mu: f64, steps: u32) -> DVec3 {
    let z = z.clamp(0., TOP);
    let mu = mu.clamp(-1., 1.);
    if mu < solar_tangent(z) {
        return DVec3::ZERO;
    }
    let r = R + z;
    let b = r * mu;
    let k = (R + TOP).powi(2) - r * r;
    let distance = (b * b + k).sqrt() - b;
    let low = (-mu * (R + z)).max(0.);
    let mut integral = DVec3::ZERO;
    for (span, sign) in [(low, -1.), (distance - low, 1.)] {
        if span <= 0. {
            continue;
        }
        let count = (f64::from(steps.max(1)) * span / distance).ceil();
        let unit = span / (count * count);
        for i in 0..count as u32 {
            let x = f64::from(i);
            let dt = unit * (2. * x + 1.);
            let t = low + sign * (span * (x / count).powi(2) + 0.5 * dt);
            integral += densities(along(z, mu, t)) * dt;
        }
    }
    (-(RAYLEIGH * integral.x + LOSS * integral.y + OZONE * integral.z)).exp()
}

/// Beam chromaticity for the direct light. The original 41-point f32 table
/// uses sqrt(sine elevation), resolving the rapid colour shift at sunrise.
pub fn direct_tint(elevation: f64) -> DVec3 {
    static TINTS: OnceLock<[DVec3; 41]> = OnceLock::new();
    let table = TINTS.get_or_init(|| {
        std::array::from_fn(|i| {
            let beam = solar_beam(0.42, (i as f64 / 40.).powi(2), 96);
            (beam / beam.x).as_vec3().as_dvec3()
        })
    });
    let x = elevation.clamp(0., 1.).sqrt() * 40.;
    let i = (x as usize).min(39);
    table[i].lerp(table[i + 1], x - i as f64)
}

fn integrate(span: f64, steps: u32, mut sample: impl FnMut(f64, f64)) {
    let unit = span / f64::from(steps).powi(2);
    for i in 0..steps {
        let i = f64::from(i);
        let dt = unit * (2. * i + 1.);
        sample(unit * i * i + 0.5 * dt, dt);
    }
}

struct SightSample {
    height: f64,
    distance: f64,
    inverse_radius: f64,
    shadow: f64,
    rayleigh: DVec3,
    aerosol: DVec3,
}
impl SightSample {
    fn sun_cosine(&self, sun: f64, cosine: f64) -> f64 {
        (R * sun + self.distance * cosine) * self.inverse_radius
    }
}

fn sightline(view: f64, steps: u32) -> Vec<SightSample> {
    let mut rows = Vec::with_capacity(steps as usize);
    let mut through = DVec3::ONE;
    integrate(to_space(0., view), steps, |t, dt| {
        let height = along(0., view, t);
        let density = densities(height);
        let scatter = RAYLEIGH * density.x;
        let loss = scatter + LOSS * density.y + OZONE * density.z;
        let gone = (-loss * dt).map(|x| -x.exp_m1());
        let integral = through * gone / loss;
        rows.push(SightSample {
            height,
            distance: t,
            inverse_radius: 1. / (R + height),
            shadow: solar_tangent(height),
            rayleigh: scatter * integral,
            aerosol: AEROSOL * density.y * integral,
        });
        through *= DVec3::ONE - gone;
    });
    rows
}

fn azimuth_cosine(view: f64, sun: f64, azimuth: f64) -> f64 {
    view * sun + ((1. - view * view) * (1. - sun * sun)).max(0.).sqrt() * azimuth
}

fn single_radiance(
    rows: &[SightSample],
    sun: f64,
    cosine: f64,
    beam: impl Fn(usize, &SightSample, f64) -> DVec3,
) -> DVec3 {
    let ray = 3. * (1. + cosine * cosine) / (16. * PI);
    let g = 0.78;
    let mie = ray * 2. * (1. - g * g) / ((2. + g * g) * (1. + g * g - 2. * g * cosine).powf(1.5));
    let mut result = DVec3::ZERO;
    for (i, row) in rows.iter().enumerate() {
        let mu = row.sun_cosine(sun, cosine);
        if mu >= row.shadow {
            result += beam(i, row, mu) * (row.rayleigh * ray + row.aerosol * mie);
        }
    }
    result
}

/// Independent high-resolution single-scattering quadrature, matching the
/// original solar-air reference sampler. View and sun are sines of elevation
/// and azimuth is the horizontal dot product.
pub fn sky_radiance(view: f64, sun: f64, azimuth: f64) -> DVec3 {
    let rows = sightline(view, 144);
    single_radiance(
        &rows,
        sun,
        azimuth_cosine(view, sun, azimuth),
        |_, row, mu| solar_beam(row.height, mu, 128),
    )
}

/// Original 40×45×16 single-scattered daylight volume, using cube-root
/// encoding with radiance range 0.5. The higher-order renderer table is
/// available separately through [`Tables::daylight`].
pub fn bake_daylight() -> Vec<u8> {
    let mut bytes = vec![255; DAYLIGHT_VIEW * DAYLIGHT_SUN * DAYLIGHT_BACK * 4];
    for x in 0..DAYLIGHT_VIEW {
        let view = (x as f64 / (DAYLIGHT_VIEW - 1) as f64).powi(2);
        let rows = sightline(view, 40);
        let grids: Vec<_> = rows
            .iter()
            .map(|row| {
                let scale = (SUN_SAMPLES * SUN_SAMPLES) as f64 / (1. - row.shadow);
                let samples: [DVec3; SUN_SAMPLES + 2] = std::array::from_fn(|i| {
                    if i > SUN_SAMPLES {
                        DVec3::ZERO
                    } else {
                        solar_beam(row.height, (i * i) as f64 / scale + row.shadow, 48)
                    }
                });
                (scale, samples)
            })
            .collect();
        for y in 0..DAYLIGHT_SUN {
            let sy =
                (y as f64 - DAYLIGHT_BELOW as f64) / (DAYLIGHT_SUN - DAYLIGHT_BELOW - 1) as f64;
            let sun = sy * sy.abs();
            for z in 0..DAYLIGHT_BACK {
                let azimuth = 1. - 2. * (z as f64 / (DAYLIGHT_BACK - 1) as f64).powi(2);
                let radiance = single_radiance(
                    &rows,
                    sun,
                    azimuth_cosine(view, sun, azimuth),
                    |i, row, mu| {
                        let (scale, samples) = &grids[i];
                        let t = ((mu - row.shadow) * scale).sqrt().min(SUN_SAMPLES as f64);
                        let index = t as usize;
                        samples[index].lerp(samples[index + 1], t - index as f64)
                    },
                );
                let at = 4 * (x + DAYLIGHT_VIEW * (y + DAYLIGHT_SUN * z));
                for (i, c) in radiance.to_array().into_iter().enumerate() {
                    bytes[at + i] = (255. * (c / 0.5).clamp(0., 1.).cbrt()).round() as u8;
                }
            }
        }
    }
    bytes
}

struct Table {
    width: usize,
    rows: Vec<DVec3>,
}
impl Table {
    fn generate(width: usize, height: usize, f: impl Fn(f64, f64) -> DVec3) -> Self {
        let rows = (0..width * height)
            .map(|n| {
                let x = (n % width) as f64 / (width - 1) as f64;
                let y = (n / width) as f64 / (height - 1) as f64;
                f(x, y).as_vec3().as_dvec3()
            })
            .collect();
        Self { width, rows }
    }
    fn sample(&self, u: f64, v: f64) -> DVec3 {
        let w = self.width;
        let h = self.rows.len() / w;
        let x = u.clamp(0., 1.) * (w - 1) as f64;
        let y = v.clamp(0., 1.) * (h - 1) as f64;
        let i = (x as usize).min(w - 2);
        let j = (y as usize).min(h - 2);
        let row = |n: usize| self.rows[n * w + i].lerp(self.rows[n * w + i + 1], x - i as f64);
        row(j).lerp(row(j + 1), y - j as f64)
    }
    fn beam(&self, z: f64, mu: f64) -> DVec3 {
        let edge = tangent(z);
        let open = ((mu - edge + 0.0046) / 0.0092).clamp(0., 1.);
        if open == 0. {
            return DVec3::ZERO;
        }
        let rho = (z * (2. * R + z)).sqrt();
        let reach = (TOP * (2. * R + TOP)).sqrt();
        let near = TOP - z;
        let x = (to_space(z, mu.max(edge)) - near) / (rho + reach - near);
        self.sample(x, rho / reach) * (open * open * (3. - 2. * open))
    }
}

/// Spectral transmittance and higher-order scattering. Bake once per planet.
pub struct Tables {
    beam: Table,
    bounce: Table,
}

fn medium(h: f64) -> (DVec3, DVec3) {
    let d = densities(h);
    let scatter = RAYLEIGH * d.x;
    (scatter + AEROSOL * d.y, scatter + LOSS * d.y + OZONE * d.z)
}

fn indirect(beam: &Table, z: f64, sun: f64) -> DVec3 {
    let mut second = DVec3::ZERO;
    let mut again = DVec3::ZERO;
    for ring in 0..8 {
        let eye = (f64::from(ring) + 0.5) / 4. - 1.;
        let (span, ground) = path(z, eye);
        for around in 0..8 {
            let cosine = sun * eye
                + ((1. - sun * sun) * (1. - eye * eye)).sqrt()
                    * (TAU * (f64::from(around) + 0.5) / 8.).cos();
            let mut through = DVec3::ONE;
            integrate(span, 24, |t, dt| {
                let h = along(z, eye, t);
                let (scatter, loss) = medium(h);
                let incident = beam.beam(h, ((R + z) * sun + t * cosine) / (R + h));
                let gone = (-loss * dt).map(|x| -x.exp_m1());
                let part = through * scatter * gone / loss;
                second += part * incident / (4. * PI);
                again += part;
                through *= DVec3::ONE - gone;
            });
            if ground {
                let mu = ((R + z) * sun + span * cosine) / R;
                second += through * beam.beam(0., mu) * mu.max(0.) * (ALBEDO / PI);
            }
        }
    }
    second / (64. - again)
}

impl Tables {
    pub fn bake() -> Self {
        let reach = (TOP * (2. * R + TOP)).sqrt();
        let beam = Table::generate(256, 64, |u, v| {
            let rho = v * reach;
            let z = (R * R + rho * rho).sqrt() - R;
            let near = TOP - z;
            let d = near + u * (rho + reach - near);
            if z >= TOP {
                return DVec3::ONE;
            }
            let mu = if d <= 1e-6 {
                1.
            } else {
                (near * (2. * R + TOP + z) - d * d) / (2. * (R + z) * d)
            };
            solar_beam(z, mu.clamp(tangent(z) + 1e-12, 1.), 48)
        });
        let bounce = Table::generate(32, 32, |u, v| {
            indirect(&beam, 0.001 + (TOP - 0.002) * v * v, 2. * u - 1.)
        });
        Self { beam, bounce }
    }

    fn diffuse(&self, h: f64, mu: f64) -> DVec3 {
        self.bounce
            .sample(0.5 + 0.5 * mu, (h / TOP).clamp(0., 1.).sqrt())
    }
    /// Meter one exposure for the entire sky to retain a natural twilight.
    pub fn exposure(&self, sun: f64) -> f64 {
        let meter = |s| {
            dvec3(0.2126, 0.7152, 0.0722).dot(self.diffuse(0., s) + self.beam.beam(0., s) * 0.02)
                + 1e-6
        };
        7.5 * (meter(0.75) / meter(sun)).powf(0.48).min(16.)
    }
    /// Sun and view are signed sines of elevation. Cosine is their dot product.
    pub fn radiance(
        &self,
        observer_km: f64,
        view: f64,
        sun: f64,
        cosine: f64,
        options: Ray,
    ) -> DVec3 {
        let z = observer_km.clamp(0.0005, TOP);
        let (distance, ground) = path(z, view);
        let span = options.distance.min(distance).max(0.);
        let mut through = DVec3::ONE;
        let mut result = DVec3::ZERO;
        let ray = 3. * (1. + cosine * cosine) / (16. * PI);
        let g = 0.8;
        let mie =
            ray * 2. * (1. - g * g) / ((2. + g * g) * (1. + g * g - 2. * g * cosine).powf(1.5));
        integrate(span, options.steps.max(1), |t, dt| {
            let h = along(z, view, t);
            let mu = ((R + z) * sun + t * cosine) / (R + h);
            let (scatter, loss) = medium(h);
            let haze = AEROSOL * (-h / 1.2).exp();
            let mut light = ((scatter - haze) * ray + haze * mie) * self.beam.beam(h, mu);
            if options.multiple {
                light += scatter * self.diffuse(h, mu);
            }
            let gone = (-loss * dt).map(|x| -x.exp_m1());
            result += through * light * gone / loss;
            through *= DVec3::ONE - gone;
        });
        if ground && span == distance {
            let mu = ((R + z) * sun + span * cosine) / R;
            result += through * self.beam.beam(0., mu) * mu.max(0.) * (ALBEDO / PI);
        }
        result
    }

    /// Compact, nonlinearly parameterized RGB8 volume for a ground observer.
    /// The rendered client only performs eight trilinear reads per sky pixel.
    pub fn daylight(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(40 * 45 * 16 * 4);
        for az in 0..16 {
            let azimuth = 1. - 2. * (f64::from(az) / 15.).powi(2);
            for row in -12..=32 {
                let sy = f64::from(row) / 32.;
                let sun = sy * sy.abs();
                let exposure = self.exposure(sun);
                for v in 0..40 {
                    let view = (f64::from(v) / 39.).powi(2);
                    let cosine =
                        view * sun + ((1. - view * view) * (1. - sun * sun)).sqrt() * azimuth;
                    let c = self.radiance(
                        0.42,
                        view,
                        sun,
                        cosine,
                        Ray {
                            steps: 40,
                            ..Ray::default()
                        },
                    ) * exposure;
                    bytes.extend(
                        c.to_array()
                            .map(|x| ((x / (1. + x)).sqrt() * 255.).round() as u8),
                    );
                    bytes.push(255);
                }
            }
        }
        bytes
    }
}
#[derive(Clone, Copy)]
pub struct Ray {
    pub distance: f64,
    pub steps: u32,
    pub multiple: bool,
}
impl Default for Ray {
    fn default() -> Self {
        Self {
            distance: f64::INFINITY,
            steps: 64,
            multiple: true,
        }
    }
}
