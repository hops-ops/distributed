//! One pair of meshes per species for all owners and coats. Draw the
//! distant mesh while a worker builds the close one. A stride or dive
//! continues through the swap because the pose lives on the animal.
use super::*;
use crate::quadruped::{Animal, Breed};
use crate::raptor::Plumage;
use game_sim::mobpit::companion::{DOG, GOAT, HAWK, OWL};
use js_sys::{Array, Float32Array, Function, Promise, Uint32Array};
use wasm_bindgen_futures::{spawn_local, JsFuture};

#[derive(Default)]
enum Detail {
    #[default]
    Cold,
    Pending,
    Local,
    Ready(Arc<BufferGeometry>),
}

#[derive(Default)]
struct Model {
    far: Option<Arc<BufferGeometry>>,
    near: Rc<RefCell<Detail>>,
}

#[derive(Default)]
pub(super) struct Models {
    build: Option<Function>,
    recorded: Option<u8>,
    species: [Model; (GOAT - HAWK + 1) as usize],
}

#[wasm_bindgen]
impl PitRenderer {
    /// A page with worker support supplies a function returning the vertex
    /// streams for one species. Standalone replays can omit it entirely.
    #[wasm_bindgen(js_name = setCompanionBuilder)]
    pub fn set_companion_builder(&self, build: Function) {
        self.inner.borrow_mut().pet_models.build = Some(build);
    }

    /// Species whose close mesh would be immediately available at the next
    /// sync. A failed worker falls back to the local builder on that sync.
    /// Without a worker the local builder is always available.
    #[wasm_bindgen(js_name = companionReady)]
    pub fn companion_ready(&self) -> Option<u8> {
        let inner = self.inner.borrow();
        let pets = &inner.pet_models;
        pets.build.as_ref()?;
        let mut mask = 0;
        for (i, model) in pets.species.iter().enumerate() {
            if matches!(*model.near.borrow(), Detail::Local | Detail::Ready(_)) {
                mask |= 1 << i;
            }
        }
        Some(mask)
    }

    /// In a replay without workers, allow local builds at the recorded
    /// availability boundary. Otherwise a near mesh could stay visible in
    /// the distance hysteresis band while the live view was still waiting.
    #[wasm_bindgen(js_name = setCompanionReady)]
    pub fn set_companion_ready(&self, mask: u8) {
        self.inner.borrow_mut().pet_models.recorded = Some(mask);
    }

    /// Start when the owner chooses a companion, before the server replies.
    #[wasm_bindgen(js_name = prepareCompanion)]
    pub fn prepare_companion(&self, kind: u8) {
        if (HAWK..=GOAT).contains(&kind) {
            self.inner.borrow().pet_models.request(kind);
        }
    }
}

impl Models {
    fn request(&self, kind: u8) {
        let Some(build) = &self.build else { return };
        let model = &self.species[usize::from(kind - HAWK)];
        let mut state = model.near.borrow_mut();
        if !matches!(*state, Detail::Cold) {
            return;
        }
        *state = Detail::Pending;
        // A late reply cannot own a disposed renderer or overwrite the
        // first mesh installed on a replacement device.
        let target = Rc::downgrade(&model.near);
        let build = build.clone();
        spawn_local(async move {
            let reply = fetch(build, kind).await;
            if let Some(state) = target.upgrade() {
                let shape = reply.and_then(|data| unpack(kind, data));
                *state.borrow_mut() = shape.map_or(Detail::Local, Detail::Ready);
            }
        });
    }

    pub(super) fn select(
        &mut self,
        kind: u8,
        detail: bool,
    ) -> Result<(Arc<BufferGeometry>, bool), String> {
        let index = usize::from(kind - HAWK);
        let ready =
            self.build.is_some() || self.recorded.is_none_or(|mask| mask & (1 << index) != 0);
        if detail && ready {
            self.request(kind);
            let mut close = self.species[index].near.borrow_mut();
            if matches!(*close, Detail::Cold | Detail::Local) {
                *close = Detail::Ready(build(kind, true)?);
            }
            if let Detail::Ready(shape) = &*close {
                return Ok((shape.clone(), true));
            }
        }
        let shape = match &mut self.species[index].far {
            Some(shape) => shape,
            slot => slot.insert(build(kind, false)?),
        };
        Ok((shape.clone(), false))
    }
}

pub(super) fn plumage(model: Plumage) -> Result<Arc<BufferGeometry>, String> {
    let mut geometry = mesh_from(model.positions, model.uv, model.indices)?;
    set_fibre_colors(&mut geometry, &model.colors)?;
    Ok(Arc::new(geometry))
}

fn build(kind: u8, detail: bool) -> Result<Arc<BufferGeometry>, String> {
    if kind < DOG {
        return plumage(Plumage::build(kind == OWL, detail));
    }
    let model = Animal::build(Breed(kind), detail);
    let mut mesh = attribute_mesh(model.positions, model.uv, model.indices)?;
    for (name, data, size) in [
        ("normal", model.normals, 3),
        ("uv1", model.chart, 2),
        ("uv2", model.fibre, 2),
    ] {
        let buffer = BufferAttribute::new(data, size, false).map_err(|e| e.to_string())?;
        mesh.set_attribute(name, Attribute::F32(buffer));
    }
    set_fibre_colors(&mut mesh, &model.colors)?;
    Ok(Arc::new(mesh))
}

// Put the index first, followed by the vertex streams in layout order.
fn attributes(kind: u8) -> &'static [(&'static str, usize)] {
    const ALL: [(&str, usize); 6] = [
        ("position", 3),
        ("uv", 2),
        ("normal", 3),
        ("tangent", 4),
        ("uv1", 2),
        ("uv2", 2),
    ];
    if kind < DOG {
        &ALL[..4]
    } else {
        &ALL
    }
}

/// Run in the worker. Transfer the arrays without a JSON representation.
///
/// # Errors
/// Returns an error for an unknown species or an invalid mesh.
#[wasm_bindgen(js_name = buildCompanion)]
pub fn build_companion(kind: u8) -> Result<Array, JsValue> {
    if !(HAWK..=GOAT).contains(&kind) {
        return Err("unknown companion".into());
    }
    let shape = build(kind, true).map_err(|e| JsValue::from_str(&e))?;
    let data = Array::new();
    let indices = shape.index.as_ref().ok_or("missing indices")?;
    data.push(&Uint32Array::from(indices.as_slice()));
    for &(name, _) in attributes(kind) {
        let Some(Attribute::F32(stream)) = shape.attributes.get(name) else {
            return Err("missing vertex attribute".into());
        };
        data.push(&Float32Array::from(stream.array()));
    }
    Ok(data)
}

async fn fetch(build: Function, kind: u8) -> Option<Array> {
    let job = build.call1(&JsValue::UNDEFINED, &kind.into()).ok()?;
    let reply = JsFuture::from(job.dyn_into::<Promise>().ok()?).await.ok()?;
    reply.dyn_into::<Array>().ok()
}

fn unpack(kind: u8, data: Array) -> Option<Arc<BufferGeometry>> {
    let fields = attributes(kind);
    if data.length() as usize != fields.len() + 1 {
        return None;
    }
    let indices = data.get(0).dyn_into::<Uint32Array>().ok()?.to_vec();
    let floats = |i| Some(data.get(i).dyn_into::<Float32Array>().ok()?.to_vec());
    let positions = floats(1)?;
    let uv = floats(2)?;
    let n = positions.len() / 3;
    if n == 0
        || positions.len() != n * 3
        || uv.len() != n * 2
        || indices.is_empty()
        || !indices.len().is_multiple_of(3)
        || indices.iter().any(|&i| i as usize >= n)
    {
        return None;
    }
    let mut mesh = attribute_mesh(positions, uv, indices).ok()?;
    for (i, &(name, width)) in fields.iter().enumerate().skip(2) {
        let stream = floats(i as u32 + 1)?;
        if stream.len() != n * width {
            return None;
        }
        let buffer = BufferAttribute::new(stream, width, false).ok()?;
        mesh.set_attribute(name, Attribute::F32(buffer));
    }
    Some(Arc::new(mesh))
}
