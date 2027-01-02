//! Somebody builds: what would stand where they look, before it does.
use super::*;
use crate::architecture::stones::Skin;
use distributed_game_world::masonry::{
    camp::{add, fit, Kind, No, Unit},
    Piece, Plan,
};
use game_sim::mobpit::{
    camp::{bare, refusal, Built, Look, Order, Record},
    PitRoomContext,
};

/// A part that is not there yet, or one that somebody would take down.
pub(super) struct Ghost {
    node: Object3D,
    order: Order,
    /// The room, and how often what stands there had changed.
    of: ((i32, i32), u32),
    /// What the page knows of it.
    told: String,
}

const FITS: u32 = 0x2f7d49;
const FAILS: u32 = 0x8e2a1a;
const GOES: u32 = 0x8c5f1c;
/// How far what goes stands out from what is there (m).
const PROUD: f32 = 0.006;

#[wasm_bindgen]
impl PitRenderer {
    /// Show the part of a kind (of [`Kind::ALL`], or none of them to take one down) where
    /// somebody points at, turned by so many quarters. `x` and `y` are 0 in the middle of
    /// the view and 1 at its right and upper edges. Returns the input that asks the room
    /// for it, and why that is of no use. Without a kind nothing shows.
    #[wasm_bindgen(js_name = planPart)]
    pub fn plan_part(
        &self,
        kind: Option<u8>,
        turned: u8,
        x: f64,
        y: f64,
    ) -> Result<Option<String>, String> {
        let inner = &mut *self.inner.borrow_mut();
        inner.plan_part(kind, turned, [x, y])
    }
}

impl Inner {
    fn plan_part(
        &mut self,
        kind: Option<u8>,
        turned: u8,
        at: [f64; 2],
    ) -> Result<Option<String>, String> {
        let wish = kind.zip(self.focus).zip(self.pointed(at));
        let wish = wish.and_then(|((kind, (seed, x, y)), look)| {
            let room = self.rooms.get(&(x, y))?;
            let none = (bare(), Built::default());
            let (plan, built, standing) = match &room.ruin {
                Some(ruin) => ruin.camps(),
                None => (&none.0, &none.1, &[][..]),
            };
            let changes = room.ruin.as_ref().map_or(0, |ruin| ruin.changes);
            let order = match Kind::ALL.get(usize::from(kind)) {
                Some(&kind) => {
                    let ground = |x, y| room.terrain.surface(x, y).map(|s| s.0);
                    look.build(plan, built, standing, kind, turned, ground)
                }
                None => look.take(plan, built, standing),
            }?;
            let of = ((x, y), changes);
            if self
                .ghost
                .as_ref()
                .is_some_and(|g| (g.order, g.of) == (order, of))
            {
                return Some((order, of, None));
            }
            let context = PitRoomContext { seed, x, y };
            let shape = shape(context, (plan, built, standing), order)?;
            Some((order, of, Some((room.root, shape))))
        });
        let Some((order, of, new)) = wish else {
            self.lay_ghost()?;
            return Ok(None);
        };
        if let Some((root, (mut skin, no))) = new {
            self.lay_ghost()?;
            let color = match (no, order) {
                (Some(_), _) => FAILS,
                (None, Order::Build(_)) => FITS,
                (None, Order::Take { .. }) => GOES,
            };
            if let Order::Take { .. } = order {
                let out = skin.positions.iter_mut().zip(&skin.normals);
                out.for_each(|(at, way)| *at += PROUD * way);
            }
            let uv = vec![0.; skin.positions.len() / 3 * 2];
            let geometry = Arc::new(mesh_from(skin.positions, uv, skin.indices)?);
            let material = self.lit_overlay(color, 0.42);
            let node = self
                .gpu
                .spawn_with_material(root, geometry, material, Default::default())
                .map_err(|e| e.to_string())?;
            let item = self
                .gpu
                .scene_mut()
                .get_mut(node)
                .map_err(|e| e.to_string())?;
            item.name = "Plan".into();
            item.render_order = 8;
            let input = order.input();
            let told = serde_json::json!({
                "input": {
                    "mx": input.mx,
                    "my": input.my,
                    "buttons": input.buttons,
                    "yaw": input.yaw,
                    "pitch": input.pitch,
                    "shot": input.shot,
                    "delayMs": input.delay_ms,
                },
                "no": no,
            });
            self.ghost = Some(Ghost {
                node,
                order,
                of,
                told: told.to_string(),
            });
        }
        Ok(self.ghost.as_ref().map(|ghost| ghost.told.clone()))
    }

    fn lay_ghost(&mut self) -> Result<(), String> {
        match self.ghost.take() {
            Some(ghost) => self.gpu.dispose(ghost.node).map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }

    /// Somebody at the hero's place, who looks at what is there in the view. The camera
    /// may be far behind them, which takes nothing from their reach.
    fn pointed(&self, [x, y]: [f64; 2]) -> Option<Look> {
        let camera = self.gpu.scene().get(self.camera).ok()?;
        let NodeKind::Camera(Camera::Perspective(lens)) = &camera.kind else {
            return None;
        };
        let high = (0.5 * lens.fov.to_radians()).tan();
        let way = Vector3::new(x * high * lens.aspect, y * high, -1.);
        let way = (camera.quaternion * way).normalize();
        let behind = (self.follow - camera.position).dot(way).max(0.);
        let eye = camera.position + way * behind;
        let in_room = |v: Vector3| [v.x, -v.z, v.y].map(|v| v as f32);
        Some(Look {
            eye: in_room(eye),
            way: in_room(way),
        })
    }
}

/// How what somebody asks for looks, and what is against it.
fn shape(
    context: PitRoomContext,
    (plan, built, standing): (&Plan, &Built, &[Piece]),
    order: Order,
) -> Option<(Skin, Option<&'static str>)> {
    let (mut plan, mut built) = (plan.clone(), built.clone());
    let (camp, unit) = match order {
        Order::Take { camp, unit } => {
            let gone = built.takes(standing, camp, &unit)?;
            let gone = standing.iter().filter(|p| gone.contains(&p.seat));
            let gone: Vec<_> = gone.copied().collect();
            return Some((Skin::cluster(&plan, &gone), None));
        }
        Order::Build(Record::Part { camp, unit }) => (camp, unit),
        Order::Build(start) => {
            let records = [built.records(), &start.write()].concat();
            built.learn(&mut plan, &records);
            let unit = Unit {
                kind: Kind::Foundation,
                at: [0; 3],
                turn: 0,
                own: 0,
            };
            (built.camps() as u8 - 1, unit)
        }
    };
    let (camp, first) = (built.frame(camp)?, plan.seats.len());
    let fits = fit(&plan, standing, camp, unit);
    let unit = fits.unwrap_or(Unit { own: !0, ..unit });
    add(&mut plan, camp, &unit);
    let no = match fits {
        Ok(_) => refusal(context, &plan, (camp, &unit, first)).map(|no| no.why()),
        Err(No::Taken) => Some("Something is in the way"),
        Err(_) => Some("It has nothing to hold on to"),
    };
    let new = first as u16..plan.seats.len() as u16;
    let new: Vec<_> = new.map(|seat| plan.whole(seat)).collect();
    Some((Skin::cluster(&plan, &new), no))
}
