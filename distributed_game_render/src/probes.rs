//! A sliding field of diffuse light. Lattice keys live in world coordinates
//! so changes to the render origin do not change the samples. Only probes
//! near the viewer own storage. Geometry and emitter updates are independent.

/// X, Y (up), Z. One texture row for each (Y, Z), X consecutive.
pub const DIMENSIONS: [usize; 3] = [13, 7, 13];
/// Physical distance between probes in metres.
pub const SPACING: [f64; 3] = [3., 2., 3.];
const COUNT: usize = DIMENSIONS[0] * DIMENSIONS[1] * DIMENSIONS[2];
const MAX_LIGHTS: usize = 256;

/// Light source for diffuse bounce outside the camera frustum.
#[derive(Clone, Copy, Debug)]
pub struct Emitter {
    /// Absolute world coordinates in metres.
    pub point: [f64; 3],
    /// Linear light, already attenuated for weather and time of day.
    pub power: [f32; 3],
    /// Maximum influence in metres.
    pub radius: f32,
    /// Emitting side of a window or a spotlight. Zero for a point light.
    pub normal: [f32; 3],
}

/// Fraction of the sky accessible to the probe, or blocked solid ground.
#[derive(Clone, Copy, Debug)]
pub enum Access {
    /// Probe lies inside solid geometry.
    Solid,
    /// 0 is an enclosed cave. 1 is an open sky.
    Sky(f32),
}

/// Diagnostics for one refresh.
#[derive(Clone, Copy, Default, Debug)]
pub struct Statistics {
    /// Samples that needed a new geometry query.
    pub rebuilt: u32,
    /// Probes in empty space.
    pub open: u32,
    /// Emitters injected, including behind the camera.
    pub sources: u32,
    /// Active probes that receive local light.
    pub illuminated: u32,
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    key: [i64; 3],
    access: Access,
}

// Keep only two batches of candidates while walking a potentially unbounded
// source iterator. Use the same tie breaks for partial selection and summation.
type Candidate = (f32, [f32; 3], Emitter);

fn priority((a, _, u): &Candidate, (b, _, v): &Candidate) -> std::cmp::Ordering {
    b.total_cmp(a)
        .then_with(|| u.point.partial_cmp(&v.point).unwrap())
        .then_with(|| u.power.partial_cmp(&v.power).unwrap())
        .then_with(|| u.normal.partial_cmp(&v.normal).unwrap())
        .then_with(|| u.radius.total_cmp(&v.radius))
}

/// Fixed-capacity cache with a linear RGBA sample for each probe.
pub struct Field {
    cells: Vec<Option<Sample>>,
    candidates: Vec<Candidate>,
    base: [i64; 3],
    texture: Vec<[f32; 4]>,
    stats: Statistics,
}

impl Default for Field {
    fn default() -> Self {
        Self {
            cells: vec![None; COUNT],
            candidates: Vec::new(),
            base: [0; 3],
            texture: vec![[0.; 4]; COUNT],
            stats: Statistics::default(),
        }
    }
}

fn location(key: [i64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| key[k] as f64 * SPACING[k])
}

fn index([x, y, z]: [usize; 3]) -> usize {
    x + DIMENSIONS[0] * (y + DIMENSIONS[1] * z)
}

fn ring(key: [i64; 3]) -> usize {
    index(std::array::from_fn(|k| {
        key[k].rem_euclid(DIMENSIONS[k] as i64) as usize
    }))
}

fn difference(a: [f64; 3], b: [f64; 3]) -> [f32; 3] {
    std::array::from_fn(|k| (a[k] - b[k]) as f32)
}

fn length_squared([x, y, z]: [f32; 3]) -> f32 {
    x * x + y * y + z * z
}

impl Field {
    /// Discard geometry after switching worlds.
    pub fn clear(&mut self) {
        self.cells.fill(None);
        self.texture.fill([0.; 4]);
        self.stats = Statistics::default();
    }

    /// Invalidate a changed region in absolute coordinates. Include the one-cell
    /// halo used for trilinear interpolation around the edited object.
    pub fn invalidate(&mut self, low: [f64; 3], high: [f64; 3]) {
        for cell in &mut self.cells {
            if let Some(sample) = cell {
                let p = location(sample.key);
                if (0..3).all(|k| p[k] >= low[k] - SPACING[k] && p[k] <= high[k] + SPACING[k]) {
                    *cell = None;
                }
            }
        }
    }

    /// Minimum sample location relative to a render origin. Subtraction in
    /// f64 preserves the fractional position even in a distant zone.
    pub fn first(&self, origin: [f64; 3]) -> [f32; 3] {
        difference(location(self.base), origin)
    }

    /// Linear diffuse energy in RGB, sky visibility in alpha. Keeping the
    /// radiance linear lets the GPU interpolate without bias near dark probes.
    pub fn pixels(&self) -> &[f32] {
        self.texture.as_flattened()
    }

    /// Statistics from the latest refresh.
    pub fn stats(&self) -> Statistics {
        self.stats
    }

    /// Move the active region, refresh changed geometry and integrate the
    /// strongest nearby emitters. Sorting also removes dependence on room
    /// insertion order during a handoff. Returns false on an invalid camera.
    pub fn refresh(
        &mut self,
        center: [f64; 3],
        mut query: impl FnMut([f64; 3]) -> Access,
        lights: impl IntoIterator<Item = Emitter>,
    ) -> bool {
        if center.iter().any(|v| !v.is_finite() || v.abs() > 1.0e15) {
            return false;
        }
        self.base = std::array::from_fn(|k| {
            (center[k] / SPACING[k]).round() as i64 - (DIMENSIONS[k] / 2) as i64
        });
        self.stats = Statistics::default();
        for z in 0..DIMENSIONS[2] {
            for y in 0..DIMENSIONS[1] {
                for x in 0..DIMENSIONS[0] {
                    let key = self.key([x, y, z]);
                    let slot = &mut self.cells[ring(key)];
                    let access = match *slot {
                        Some(s) if s.key == key => s.access,
                        _ => {
                            self.stats.rebuilt += 1;
                            let access = query(location(key));
                            *slot = Some(Sample { key, access });
                            access
                        }
                    };
                    let sky = match access {
                        // A dark open cell can receive light. A solid cannot.
                        Access::Solid => -1.,
                        Access::Sky(v) => {
                            self.stats.open += 1;
                            v.clamp(0., 1.)
                        }
                    };
                    self.texture[index([x, y, z])] = [0., 0., 0., sky];
                }
            }
        }

        let first = location(self.base);
        let local = &mut self.candidates;
        local.clear();
        for light in lights {
            let delta = difference(light.point, first);
            if !light.radius.is_finite()
                || light.radius <= 0.
                || light
                    .power
                    .iter()
                    .chain(&light.normal)
                    .any(|v| !v.is_finite())
                || delta.iter().any(|v| !v.is_finite())
            {
                continue;
            }
            let reach = light.radius.min(7.);
            if (0..3).any(|k| {
                delta[k] < -reach
                    || delta[k] > (DIMENSIONS[k] - 1) as f32 * SPACING[k] as f32 + reach
            }) {
                continue;
            }
            let power = light.power.into_iter().fold(0_f32, f32::max);
            if power <= 0. {
                continue;
            }
            let weight = power / (4. + length_squared(difference(light.point, center)));
            local.push((weight, delta, light));
            if local.len() == 2 * MAX_LIGHTS {
                local.select_nth_unstable_by(MAX_LIGHTS, priority);
                local.truncate(MAX_LIGHTS);
            }
        }
        local.sort_unstable_by(priority);
        for i in 0..local.len().min(MAX_LIGHTS) {
            let (_, delta, source) = self.candidates[i];
            self.inject(delta, source);
        }
        for texel in &mut self.texture {
            texel[3] = texel[3].max(0.);
            if texel[..3] != [0.; 3] {
                self.stats.illuminated += 1;
            }
        }
        true
    }

    fn key(&self, local: [usize; 3]) -> [i64; 3] {
        std::array::from_fn(|k| self.base[k] + local[k] as i64)
    }

    fn inject(&mut self, delta: [f32; 3], source: Emitter) {
        let reach = source.radius.min(7.);
        let spacing = SPACING.map(|s| s as f32);
        let span = |k: usize| {
            let min = ((delta[k] - reach) / spacing[k]).ceil() as usize;
            let max = ((delta[k] + reach) / spacing[k]).floor() as usize;
            min..=max.min(DIMENSIONS[k] - 1)
        };
        let nearest = index(std::array::from_fn(|k| {
            ((delta[k] / spacing[k]).round() as usize).min(DIMENSIONS[k] - 1)
        }));
        let outside = self.texture[nearest][3];
        self.stats.sources += 1;
        let directional = length_squared(source.normal) > 0.1;
        for z in span(2) {
            for y in span(1) {
                for x in span(0) {
                    let p = index([x, y, z]);
                    let access = self.texture[p][3];
                    if access < 0. {
                        continue;
                    }
                    let v = [
                        x as f32 * spacing[0] - delta[0],
                        y as f32 * spacing[1] - delta[1],
                        z as f32 * spacing[2] - delta[2],
                    ];
                    let r2 = length_squared(v);
                    if r2 >= reach * reach {
                        continue;
                    }
                    let cosine = if directional {
                        let dot: f32 = v.iter().zip(source.normal).map(|(a, b)| a * b).sum();
                        (dot / r2.max(0.01).sqrt()).clamp(0., 1.)
                    } else {
                        1.
                    };
                    // Limit leakage between storeys with different sky access.
                    let through = if outside >= 0. && (outside - access).abs() > 0.38 {
                        0.12
                    } else {
                        1.
                    };
                    let edge = 1. - r2 / (reach * reach);
                    let flux = cosine * through * edge * edge / (1. + r2);
                    for (e, c) in self.texture[p].iter_mut().zip(source.power) {
                        *e += c.max(0.) * flux;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIGHT: Emitter = Emitter {
        point: [3., 0., 0.],
        power: [1., 0.5, 0.25],
        radius: 8.,
        normal: [0.; 3],
    };

    #[test]
    fn scrolling_and_edits_only_revisit_affected_samples() {
        let mut field = Field::default();
        let sky = |_| Access::Sky(1.);
        assert!(field.refresh([0.; 3], sky, []));
        assert_eq!(field.stats().rebuilt as usize, COUNT);
        field.refresh([0.25, 0., 0.], |_| panic!(), []);
        field.refresh([3., 0., 0.], sky, []);
        assert_eq!(
            field.stats().rebuilt as usize,
            DIMENSIONS[1] * DIMENSIONS[2]
        );
        field.invalidate([0.; 3], [0.; 3]);
        field.refresh([3., 0., 0.], |_| Access::Solid, []);
        assert_eq!(field.stats().rebuilt, 27);
        assert_eq!(field.stats().open as usize, COUNT - 27);
        assert_eq!(field.first([40., 0., 0.])[0], field.first([0.; 3])[0] - 40.);
    }

    #[test]
    fn one_sided_lights_stay_in_front_and_extinguish_without_rebuilding() {
        let mut field = Field::default();
        let light = Emitter {
            normal: [1., 0., 0.],
            ..LIGHT
        };
        field.refresh([0.; 3], |_| Access::Sky(0.75), [light]);
        assert_eq!(field.texture[index([6, 3, 6])][0], 0.);
        assert!(field.texture[index([8, 3, 6])][0] > 0.);
        assert!(field.stats().illuminated > 0);
        field.refresh([0.; 3], |_| panic!(), []);
        assert_eq!(field.stats().illuminated, 0);
        assert!(field
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[..3] == [0.; 3]));
    }

    #[test]
    fn a_dark_room_can_receive_linear_light_but_a_solid_cannot() {
        let mut field = Field::default();
        let light = Emitter {
            point: [0.; 3],
            radius: 4.,
            power: [2., 0.5, 0.0001],
            ..LIGHT
        };
        field.refresh(
            [0.; 3],
            |[x, _, _]| {
                if x > 0. {
                    Access::Solid
                } else {
                    Access::Sky(0.)
                }
            },
            [light],
        );
        let samples = field.pixels().as_chunks::<4>().0;
        assert_eq!(samples[index([6, 3, 6])], [2., 0.5, 0.0001, 0.]);
        assert_eq!(samples[index([7, 3, 6])], [0.; 4]);
        assert!(samples[index([5, 3, 6])][2] > 0.);
    }

    #[test]
    fn offscreen_injection_is_bounded_and_order_independent() {
        let mut field = Field::default();
        let lights = (0..4096).map(|i| Emitter {
            point: [-4., i as f64 / 1000., 0.],
            ..LIGHT
        });
        field.refresh([0.; 3], |_| Access::Sky(1.), lights.clone());
        let before = field.pixels().to_owned();
        assert!(field.candidates.capacity() <= 2 * MAX_LIGHTS);
        field.refresh([0.; 3], |_| panic!(), lights.clone().take(MAX_LIGHTS));
        assert_eq!(field.pixels(), before);
        assert_eq!(field.stats().sources, MAX_LIGHTS as u32);
        field.refresh([0.; 3], |_| panic!(), lights.rev());
        assert_eq!(field.pixels(), before);
        assert!(!field.refresh([f64::NAN; 3], |_| panic!(), []));
        assert!(field.refresh([1.0e10; 3], |_| Access::Sky(1.), [LIGHT]));
        assert_eq!(field.stats().sources, 0);
    }
}
