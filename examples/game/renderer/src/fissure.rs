//! Fitted volcanic surfaces for the simulation's existing lethal cuts.
//! Lava uses its own authored channel coordinates, while the host retains
//! the original rectangular, metre-scale physics footprint.
mod avalanche;
#[cfg(target_arch = "wasm32")]
pub(crate) use avalanche::Avalanche;
use distributed_game_world::combustion::{
    sample_thermal_state_color, LavaFlow, LavaPreset, LavaState, Quality, ThermalBody,
    ThermalControls, ThermalInitial, ThermalMaterial,
};
use game_sim::{
    grid,
    mobpit::{Hole, PitRoomContext, PitRoomLayout},
};

/// Free surface below the lowest solid bed, under the stepping stones.
pub(crate) const LAVA_LEVEL: f32 = -1.65;
/// Maximum shader displacement around the free surface, in metres.
pub(crate) const RELIEF: f32 = 0.045;
const SALT: u32 = 0x2fc71;
pub(crate) const FIELD_WIDTH: usize = 24;
pub(crate) const FIELD_LENGTH: usize = 80;
pub(crate) const FIELD_BYTES: usize = FIELD_WIDTH * FIELD_LENGTH * 4;

fn cooling(rain: f32, snow: f32) -> f64 {
    0.026 + 0.17 * f64::from(rain.clamp(0., 1.)) + 0.045 * f64::from(snow.clamp(0., 1.))
}

/// A separate thermal mass per cut. The expensive bed and relief atlas
/// stay shared. Quenching may freeze a channel as its neighbour flows.
pub(crate) struct CutHeat {
    body: ThermalBody,
    state: LavaState,
    velocity: f32,
}

impl CutHeat {
    pub fn new(seed: u32) -> Self {
        let body = ThermalBody::with_initial(
            ThermalMaterial::Basalt,
            seed,
            ThermalInitial {
                heat: 0.94,
                ..Default::default()
            },
        )
        .expect("valid basalt");
        Self {
            body,
            state: LavaState {
                lit: true,
                ..Default::default()
            },
            velocity: 0.,
        }
    }

    pub fn advance(
        &mut self,
        dt: f64,
        rain: f32,
        snow: f32,
        reduced: bool,
    ) -> Result<(), &'static str> {
        let flow = self.state.flow;
        self.state.advance_thermal(
            &mut self.body,
            LavaPreset::Lava,
            self.state.time + dt,
            ThermalControls {
                power: 1.,
                cooling: cooling(rain, snow),
                oxygen: 1.,
            },
        )?;
        if reduced {
            self.state.flow = flow;
        }
        if dt > 0. {
            self.velocity = ((self.state.flow - flow) / dt) as f32;
        } else if reduced {
            self.velocity = 0.;
        }
        Ok(())
    }

    pub fn uniforms(&self, time: f32) -> [[f32; 4]; 2] {
        let state = self.state;
        [
            [
                state.flow as f32,
                state.liquid as f32,
                state.crust as f32,
                state.vapor as f32,
            ],
            [
                time,
                self.velocity,
                state.heat as f32,
                state.radiance as f32,
            ],
        ]
    }
}

fn key(ctx: &PitRoomContext, hole: usize) -> u32 {
    grid::mix(ctx.seed, SALT + hole as u32, ctx.x, ctx.y)
}

/// Seeded volcanic seams in some of the drier, rocky regions. A hole is
/// already a dry cut in the drainage topology, and the sheet is below both
/// the water table and any floor which can support players.
pub(crate) fn active(ctx: &PitRoomContext, layout: &PitRoomLayout, hole: usize) -> bool {
    game_sim::mobpit::volcanic_fissure(ctx, layout, hole).is_some()
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct FissureMesh {
    pub positions: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
    pub width: f32,
    pub length: f32,
    pub phase: f32,
    pub vents: Vec<[f32; 3]>,
}

pub(crate) fn build(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    index: usize,
) -> Option<FissureMesh> {
    if !active(ctx, layout, index) {
        return None;
    }
    let &Hole { x0, y0, x1, y1 } = &layout.holes[index];
    let along_x = x1 - x0 > y1 - y0;
    let (width, length) = if along_x {
        (y1 - y0, x1 - x0)
    } else {
        (x1 - x0, y1 - y0)
    };
    let sample = |across: f32, along: f32| {
        let [u, v] = if along_x {
            [along, 1. - across]
        } else {
            [across, along]
        };
        [x0 + (x1 - x0) * u, LAVA_LEVEL, y0 + (y1 - y0) * v]
    };
    let seed = key(ctx, index);
    let direction = seed & 0x100 == 0;
    let roll = |salt| grid::unit(grid::hash32(seed ^ salt));
    let mut mesh = FissureMesh {
        width,
        length,
        phase: roll(23) * 91.,
        ..Default::default()
    };
    // About one metre along the cut, with six strips across. The CPU
    // surface field supplies the small molten relief in the vertex shader.
    const ACROSS: u32 = 6;
    let along = length.ceil() as u32;
    let stride = ACROSS + 1;
    for j in 0..=along {
        for i in 0..=ACROSS {
            let u = i as f32 / ACROSS as f32;
            let v = j as f32 / along as f32;
            mesh.positions.extend(sample(u, v));
            let uv = if direction { [u, v] } else { [1. - u, 1. - v] };
            mesh.uvs.extend(uv);
            if i < ACROSS && j < along {
                let a = j * stride + i;
                mesh.indices
                    .extend([a, a + stride + 1, a + 1, a, a + stride, a + stride + 1]);
            }
        }
    }
    // A small fixed number of fumaroles, separated along the channel.
    // Their anchors use the same local metres as the lava and rock cuts.
    for i in 0..5 {
        let u = 0.38 + 0.24 * roll(611 + i);
        let v = (i as f32 + 0.25 + 0.5 * roll(713 + i)) / 5.;
        mesh.vents.push(sample(u, v));
    }
    Some(mesh)
}

/// One advected FireyJS field shared by all visible fissures. Its thermal
/// response follows precipitation, while the relief and channel details
/// remain in a bounded, periodic GPU update instead of per-room geometry.
pub(crate) struct MoltenField {
    model: LavaFlow,
    pub field: Vec<u8>,
    pub params: [[f32; 4]; 3],
    pub velocity: f32,
}

impl MoltenField {
    pub(crate) fn new(seed: u32) -> Self {
        let mut field = Self {
            model: LavaFlow::new(LavaPreset::Lava, seed, Quality::Preview, 1., 0.94)
                .expect("valid channel model"),
            field: vec![0; FIELD_BYTES],
            params: [[0.; 4]; 3],
            velocity: 0.,
        };
        field.capture();
        field
    }

    pub(crate) fn advance(
        &mut self,
        seconds: f64,
        rain: f32,
        snow: f32,
        reduced: bool,
        visible: bool,
    ) -> Result<(), &'static str> {
        let flow = self.model.state.flow;
        // Sustained subterranean feed supplies heat even during a storm.
        // Precipitation cools the exposed surface and grows its crust.
        self.model.cooling = cooling(rain, snow);
        self.model.update(self.model.state.time + seconds)?;
        if reduced {
            self.model.state.flow = flow;
        }
        // Track the integrated thermal model's actual speed, including the
        // pause for reduced motion. A re-entry at dt=0 keeps its last rate.
        if seconds > 0. {
            self.velocity = ((self.model.state.flow - flow) / seconds) as f32;
        } else if reduced {
            self.velocity = 0.;
        }
        if visible {
            self.capture();
        }
        Ok(())
    }

    fn capture(&mut self) {
        let byte = |x: f64| (x.clamp(0., 1.) * 255.).round() as u8;
        for (i, pixel) in self.field.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let u = (i % FIELD_WIDTH) as f64 / (FIELD_WIDTH - 1) as f64;
            let v = (i / FIELD_WIDTH) as f64 / (FIELD_LENGTH - 1) as f64;
            let s = self.model.sample_skin((u - 0.5) * 6.2, (v - 0.5) * 17.2);
            pixel.copy_from_slice(&[
                byte((s.stream + 0.25) / 1.52),
                byte(s.liquid),
                byte(s.cap),
                byte(s.heat),
            ]);
        }
        let state = self.model.state;
        let mut hot = self.model.body.state;
        hot.crust = 0.;
        let mut cold = hot;
        cold.heat *= 0.61;
        cold.crust = 1.;
        let [r, g, b] = sample_thermal_state_color(&hot).map(|v| v as f32);
        let [cr, cg, cb] = sample_thermal_state_color(&cold).map(|v| v as f32);
        self.params = [
            [
                state.flow as f32,
                state.liquid as f32,
                state.crust as f32,
                state.vapor as f32,
            ],
            [r, g, b, state.radiance as f32],
            [cr, cg, cb, state.heat as f32],
        ];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{drainage::BASIN, pit_room, DEFAULT_SEED, FALL_FLOOR};

    #[test]
    fn molten_sheets_fit_only_seeded_dry_cuts() {
        let mut count = [0; 2];
        for x in -12..=12 {
            for y in -12..=12 {
                let ctx = PitRoomContext {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                };
                let layout = pit_room(&ctx);
                for (i, hole) in layout.holes.iter().enumerate() {
                    let Some(mesh) = build(&ctx, &layout, i) else {
                        continue;
                    };
                    assert_eq!(Some(&mesh), build(&ctx, &layout, i).as_ref());
                    assert!(layout.biome <= 1);
                    count[usize::from(hole.x1 - hole.x0 > hole.y1 - hole.y0)] += 1;
                    assert!(mesh.positions.len() / 3 <= 7 * 41);
                    assert_eq!(mesh.positions.len() / 3, mesh.uvs.len() / 2);
                    assert!(mesh.uvs.iter().all(|v| (0. ..=1.).contains(v)));
                    let points = mesh.positions.as_chunks::<3>().0;
                    assert!(points
                        .iter()
                        .chain(&mesh.vents)
                        .all(|p| { hole.contains(p[0], p[2]) && p[1] == LAVA_LEVEL }));
                    for tri in mesh.indices.as_chunks::<3>().0 {
                        let [a, b, c] = tri.map(|i| points[i as usize]);
                        assert!((b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]) > 0.);
                    }
                }
            }
        }
        assert!(count.iter().all(|&n| n > 0), "{count:?}");
        assert!(LAVA_LEVEL + RELIEF < BASIN.minimum());
        const { assert!(LAVA_LEVEL - RELIEF > FALL_FLOOR) };
    }

    #[test]
    fn independent_thermal_masses_match_the_full_channel_under_local_showers() {
        let mut cut = CutHeat::new(521);
        let mut dry = CutHeat::new(521);
        let mut full = MoltenField::new(521);
        for step in 0..128 {
            let rain = if step < 108 { 1. } else { 0. };
            let snow = if step < 32 { 0. } else { 0.7 };
            let reduced = step >= 120;
            cut.advance(0.125, rain, snow, reduced).unwrap();
            dry.advance(0.125, 0., 0., reduced).unwrap();
            full.advance(0.125, rain, snow, reduced, false).unwrap();
            assert_eq!(cut.state, full.model.state);
        }
        let [wet, current] = cut.uniforms(16.);
        let [dry, _] = dry.uniforms(16.);
        assert!(wet[1] < dry[1] && wet[2] > dry[2] && wet[3] > dry[3]);
        assert_eq!(current[1], 0.);
    }

    #[test]
    fn model_advects_its_seeded_field_and_reacts_to_precipitation() {
        let mut dry = MoltenField::new(571);
        let mut wet = MoltenField::new(571);
        let original = dry.field.clone();
        assert_eq!(original, wet.field);
        assert_eq!(original.len(), FIELD_BYTES);
        assert!(original.as_chunks::<4>().0.iter().any(|p| p[1] > 220));
        // The camera can freeze motion without stopping its thermal response.
        for _ in 0..80 {
            dry.advance(0.25, 0., 0., false, true).unwrap();
            wet.advance(0.25, 1., 0.7, true, true).unwrap();
        }
        assert_ne!(original, dry.field);
        assert!(dry.params[0][0] > 0. && wet.params[0][0] == 0.);
        assert!(dry.velocity > 0. && wet.velocity == 0.);
        assert!(wet.params[0][1] < dry.params[0][1]);
        assert!(wet.params[0][2] > dry.params[0][2]);
        assert!(wet.params[0][3] > dry.params[0][3]);
        assert!(dry.params.iter().flatten().all(|v| v.is_finite()));
        // Hidden rooms hold their last uploaded atlas while their thermal
        // model advances. Readmission captures the current state in place.
        let mut hidden = MoltenField::new(571);
        hidden.advance(10., 1., 0., false, false).unwrap();
        assert_eq!(hidden.field, original);
        assert_eq!(hidden.model.state.time, 10.);
        hidden.advance(0., 1., 0., false, true).unwrap();
        assert_ne!(hidden.field, original);
        assert!(hidden.params[0][0] > 0.);
    }
}
