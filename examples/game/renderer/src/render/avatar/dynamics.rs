//! Convert the actual post-IK neck and head transforms to guide anchors.
//! Relative positions include both the turntable and the live player's
//! model, boat, ground and room transforms.
use super::super::{Matrix4, Vector3};
use super::{error, Object3D, Quaternion, Scene};
use crate::secondary::drape::{Drape, Seam};
use crate::secondary::{Drivers, Frame, Secondary, Shape};

#[derive(Default)]
pub(super) struct Guides {
    shape: Shape,
    links: [(Quaternion, Vector3); 6],
    panel: [Vector3; 6],
    hair_origin: Vector3,
    hair_right: Vector3,
    detail: bool,
}

pub(super) fn anchor(
    scene: &Scene,
    start: Object3D,
    stop: Option<Object3D>,
    offset: Vector3,
) -> Result<(Vector3, Quaternion), String> {
    let mut p = offset;
    let mut q = Quaternion::IDENTITY;
    let mut next = Some(start);
    while let Some(id) = next {
        if next == stop {
            break;
        }
        let joint = scene.get(id).map_err(error)?;
        p = joint.position + joint.quaternion * (joint.scale * p);
        q = joint.quaternion * q;
        next = joint.parent();
    }
    Ok((p, q.normalize()))
}

/// The matrix of a node in the world, before the renderer has worked it out for this frame.
fn world(scene: &Scene, node: Object3D) -> Result<Matrix4, String> {
    let mut matrix = Matrix4::IDENTITY;
    let mut next = Some(node);
    while let Some(id) = next {
        let part = scene.get(id).map_err(error)?;
        let own = if part.matrix_auto_update {
            Matrix4::from_scale_rotation_translation(part.scale, part.quaternion, part.position)
        } else {
            part.matrix
        };
        matrix = own * matrix;
        next = part.parent();
    }
    Ok(matrix)
}

pub(super) struct Dynamics {
    head: Object3D,
    neck: Object3D,
    tie: Vector3,
    portrait: Vector3,
    eyes: [Vector3; 2],
    chest: Object3D,
    fabric_joints: [Object3D; 5],
    seam: Vector3,
    scarf: Drape,
    previous_flash: f32,
    solver: Secondary,
}

impl Dynamics {
    pub fn new(
        scene: &Scene,
        model: Object3D,
        travel: &super::travel::Travel,
        index: usize,
    ) -> Result<Self, String> {
        let (p, q) = anchor(scene, travel.head, Some(model), Vector3::ZERO)?;
        let crown = [1.82, 1.70][index];
        let tie = q.inverse() * (Vector3::new(0., crown + 0.017, -0.061) - p);
        let portrait = q.inverse() * (Vector3::new(0., crown - 0.112, 0.037) - p);
        let eyes =
            [-0.031, 0.031].map(|x| q.inverse() * (Vector3::new(x, crown - 0.106, 0.124) - p));
        let chest = travel.spine[2];
        let (p, q) = anchor(scene, chest, Some(model), Vector3::ZERO)?;
        let shoulder = [
            Vector3::new(-0.115, 1.525, -0.127),
            Vector3::new(-0.106, 1.413, -0.115),
        ][index];
        Ok(Self {
            head: travel.head,
            neck: travel.neck,
            tie,
            portrait,
            eyes,
            chest,
            fabric_joints: travel.fabric_joints(),
            seam: q.inverse() * (shoulder - p),
            scarf: Default::default(),
            previous_flash: 0.,
            solver: Secondary::default(),
        })
    }

    pub fn focus(&self, scene: &Scene) -> Result<Vector3, String> {
        Ok(anchor(scene, self.head, None, self.portrait)?.0)
    }

    /// A place in the world for the vertices of a mesh on the head, which have yet to go where
    /// the joints are.
    pub fn before_head(
        &self,
        scene: &Scene,
        mesh: Object3D,
        at: Vector3,
    ) -> Result<Vector3, String> {
        let skin = scene.get(mesh).map_err(error)?.skin.as_ref();
        let bound = skin.and_then(|skin| {
            let i = skin.joints.iter().position(|joint| *joint == self.head)?;
            skin.inverse_bind_matrices.get(i)
        });
        let world = match bound {
            Some(bind) => world(scene, self.head)? * *bind,
            None => world(scene, mesh)?,
        };
        Ok(world.inverse().transform_point3(at))
    }

    pub fn eyes(&self, scene: &Scene) -> Result<[Vector3; 2], String> {
        let [a, b] = self.eyes.map(|eye| anchor(scene, self.head, None, eye));
        Ok([a?.0, b?.0])
    }

    pub fn update(
        &mut self,
        scene: &Scene,
        model: Object3D,
        mut input: Drivers,
        flash: f32,
        dt: f64,
        scarf: Option<f64>,
    ) -> Result<Guides, String> {
        if input.enabled && !input.held {
            let (tie, head) = anchor(scene, self.head, None, self.tie)?;
            let (shoulders, _) = anchor(scene, self.neck, None, Vector3::new(0., -0.099, -0.019))?;
            let (feet, body) = anchor(scene, model, None, Vector3::ZERO)?;
            let mut cloth_points = [Vector3::ZERO; 5];
            if input.detail {
                for (point, joint) in cloth_points.iter_mut().zip(self.fabric_joints) {
                    *point = anchor(scene, joint, None, Vector3::ZERO)?.0;
                }
            }
            input.frame = Frame {
                tie,
                head,
                shoulders,
                body,
                floor: feet.y,
                cloth_points,
            };
            if flash > self.previous_flash + 0.08 {
                input.impact = body * input.impact * f64::from(flash);
            } else {
                input.impact = Vector3::ZERO;
            }
            self.previous_flash = flash;
        }
        let shape = self.solver.sample(input, dt);
        let mut guides = Guides {
            shape,
            detail: input.enabled && input.detail,
            ..Guides::default()
        };
        if guides.detail && input.style != 4 {
            let (center, rotation) = anchor(scene, self.head, Some(model), self.portrait)?;
            guides.hair_origin = center;
            guides.hair_right = rotation * Vector3::X;
        }
        if input.enabled && input.style == 4 {
            let (tie, head) = anchor(scene, self.head, Some(model), self.tie)?;
            let scale = scene.get(self.head).map_err(error)?.scale;
            guides.links = shape.transport(tie, head, scale);
        }
        if let Some(time) = scarf.filter(|_| input.enabled) {
            let (origin, rotation) = anchor(scene, self.chest, None, self.seam)?;
            guides.panel = self
                .scarf
                .sample(Seam { origin, rotation }, &input, dt, time);
        } else {
            self.scarf = Drape::default();
        }
        Ok(guides)
    }
}

pub(super) fn uniforms(guides: &Guides, u: &mut [[f32; 4]; 16], time: f32) {
    let shape = &guides.shape;
    let row = |p: Vector3, w| [p.x as f32, p.y as f32, p.z as f32, w];
    u[4] = row(shape.hair, time);
    u[5] = row(shape.cloth, time);
    if u[7][0] == 14. {
        for (slot, p) in u[10..16].iter_mut().zip(guides.panel) {
            *slot = row(p, 0.);
        }
    } else if u[8][3] == 4. && matches!(u[7][0], 4. | 5.) {
        // Hair doesn't use the body animation and pigment slots. Leave
        // immersion, fog and the material selectors in their usual places.
        for (i, (q, p)) in guides.links.iter().enumerate() {
            let slot = [0, 1, 2, 5, 8, 9][i];
            u[slot] = row(q.xyz(), u[slot][3]);
            u[10 + i] = row(*p, q.w as f32);
        }
    } else if matches!(u[7][0], 4. | 5.) || (u[7][0] == 13. && u[8][3] == 12.) {
        u[10] = row(guides.hair_origin, 0.);
        u[11] = row(guides.hair_right, f32::from(guides.detail));
        for (slot, p) in u[12..15].iter_mut().zip(shape.locks) {
            *slot = row(p, 0.);
        }
    } else if matches!(u[7][0], 8. | 9. | 11.) {
        // Preserve 10/11 for the denim sleeve fold shader. Its material
        // uses upper-body rows only; trousers use the fifth row here.
        for (slot, p) in [12, 13, 14, 15, 10].into_iter().zip(shape.fabric) {
            u[slot] = row(p, 0.);
        }
        u[12][3] = f32::from(guides.detail);
    }
}
