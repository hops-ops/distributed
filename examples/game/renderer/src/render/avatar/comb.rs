//! The hair and the beard of a portrait (src/hair.rs), as meshes. To grow one takes some
//! tenths of a second. The creator waits for it. In the pit a worker does it, and until then
//! the figure is drawn with locks like the others.
use super::super::{Attribute, BufferAttribute, BufferGeometry};
use super::{error, Arc};
use crate::hair::{
    beard::{Follicle, Skin, CORNERS},
    Hair, Ribbons, Scalp, Style,
};
use js_sys::{Array, Float32Array, Function, Promise, Uint16Array, Uint32Array};
use wasm_bindgen::{prelude::wasm_bindgen, JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// What has grown for one haircut, or for a beard.
pub(super) struct Comb {
    /// Of which ribbons, and what part of all the hairs.
    of: (String, f64),
    pub hairs: Arc<BufferGeometry>,
    /// What casts their shadow.
    pub casts: Arc<BufferGeometry>,
    pub follicles: Follicles,
}

/// What [`Comb::new`] reads of each.
const RIBBONS: [&str; 6] = ["position", "normal", "uv", "uv1", "uv2", "color"];
const FACE: [&str; 6] = [
    "position",
    "normal",
    "uv1",
    "uv2",
    "skinIndex",
    "skinWeight",
];

impl Comb {
    pub fn is(&self, name: &str, part: f64) -> bool {
        self.of.0 == name && self.of.1 == part
    }

    /// `part` of all hairs, on the `ribbons` of that name. A beard has none, and grows out of
    /// the face.
    pub fn new(
        name: &str,
        part: f64,
        ribbons: Option<&BufferGeometry>,
        face: &BufferGeometry,
    ) -> Result<Self, String> {
        let (hairs, casts, follicles) = if let Some(ribbons) = ribbons {
            let hair = grown(ribbons, face, style(name))?;
            (combed(hair.part(part))?, combed(hair.coarse())?, Vec::new())
        } else {
            let (beard, under) = bearded(face)?;
            (beard, BufferGeometry::default(), under)
        };
        Ok(Self {
            of: (name.into(), part),
            hairs: Arc::new(hairs),
            casts: Arc::new(casts),
            follicles: Follicles::new(follicles),
        })
    }

    /// The same from a worker. `grow` takes what [`grow_hair`] does, and promises what that
    /// returns, or nothing if there is no worker.
    pub async fn from_worker(
        grow: Function,
        name: String,
        part: f64,
        ribbons: Option<Arc<BufferGeometry>>,
        face: Arc<BufferGeometry>,
    ) -> Result<Self, String> {
        let reply = async {
            let ribbons = ribbons.as_ref().map(|from| pack(from, &RIBBONS));
            let seed = Array::of4(
                &name.as_str().into(),
                &part.into(),
                &ribbons.map_or(JsValue::NULL, Into::into),
                &pack(&face, &FACE),
            );
            let job = grow.call1(&JsValue::UNDEFINED, &seed).ok()?;
            let reply = JsFuture::from(job.dyn_into::<Promise>().ok()?).await.ok()?;
            let reply = reply.dyn_into::<Array>().ok()?;
            let corners = reply.get(2).dyn_into::<Uint32Array>().ok()?.to_vec();
            let of = reply.get(3).dyn_into::<Uint32Array>().ok()?.to_vec();
            let shares = reply.get(4).dyn_into::<Float32Array>().ok()?.to_vec();
            let hairs = of.as_chunks::<3>().0.iter().copied();
            Some(Self {
                of: (name.clone(), part),
                hairs: Arc::new(unpack(&reply.get(0))?),
                casts: Arc::new(unpack(&reply.get(1))?),
                follicles: Follicles {
                    corners,
                    hairs: hairs
                        .zip(shares.as_chunks::<3>().0.iter().copied())
                        .collect(),
                },
            })
        };
        match reply.await {
            Some(comb) => Ok(comb),
            None => Self::new(&name, part, ribbons.as_deref(), &face),
        }
    }
}

/// Run in the worker: [`Comb::new`] for a seed of [`Comb::from_worker`].
///
/// # Errors
/// Returns an error for a mesh that lacks one of its attributes.
#[wasm_bindgen(js_name = growHair)]
pub fn grow_hair(seed: &Array) -> Result<Array, JsValue> {
    let name = seed.get(0).as_string().ok_or("no name")?;
    let part = seed.get(1).as_f64().ok_or("no part")?;
    let face = unpack(&seed.get(3)).ok_or("no face")?;
    let comb = Comb::new(&name, part, unpack(&seed.get(2)).as_ref(), &face)?;
    let Follicles { corners, hairs } = &comb.follicles;
    let of: Vec<_> = hairs.iter().flat_map(|(of, _)| *of).collect();
    let shares: Vec<_> = hairs.iter().flat_map(|(_, shares)| *shares).collect();
    Ok(Array::of5(
        &pack(&comb.hairs, &ALL),
        &pack(&comb.casts, &ALL),
        &Uint32Array::from(corners.as_slice()),
        &Uint32Array::from(of.as_slice()),
        &Float32Array::from(shares.as_slice()),
    ))
}

/// What [`combed`] makes.
const ALL: [&str; 8] = [
    "position",
    "normal",
    "tangent",
    "uv",
    "uv1",
    "color",
    "skinIndex",
    "skinWeight",
];

/// Attributes as `[name, size, values]`, and the index as the last. A mesh without one of
/// them goes without it.
fn pack(geometry: &BufferGeometry, names: &[&str]) -> Array {
    let all = Array::new();
    for &name in names {
        let Some(attribute) = geometry.attributes.get(name) else {
            continue;
        };
        let values: JsValue = match attribute {
            Attribute::F32(of) => Float32Array::from(of.array()).into(),
            Attribute::U16(of) => Uint16Array::from(of.array()).into(),
            _ => continue,
        };
        let size = attribute.item_size() as u32;
        all.push(&Array::of3(&name.into(), &size.into(), &values));
    }
    let index = geometry.get_index().unwrap_or_default();
    all.push(&Uint32Array::from(index));
    all
}

fn unpack(all: &JsValue) -> Option<BufferGeometry> {
    let all = all.dyn_ref::<Array>()?;
    let mut geometry = BufferGeometry::default();
    for entry in all.iter() {
        if let Some(index) = entry.dyn_ref::<Uint32Array>() {
            geometry.set_index(Some(index.to_vec()));
            continue;
        }
        let entry = entry.dyn_into::<Array>().ok()?;
        let size = entry.get(1).as_f64()? as usize;
        let values = entry.get(2);
        let attribute = if let Some(values) = values.dyn_ref::<Uint16Array>() {
            Attribute::U16(BufferAttribute::new(values.to_vec(), size, false).ok()?)
        } else {
            let values = values.dyn_ref::<Float32Array>()?.to_vec();
            Attribute::F32(BufferAttribute::new(values, size, false).ok()?)
        };
        geometry.set_attribute(&entry.get(0).as_string()?, attribute);
    }
    Some(geometry)
}

/// The corners of the face that have a beard, and the follicles between those.
#[derive(Default)]
pub(super) struct Follicles {
    pub corners: Vec<u32>,
    pub hairs: Vec<Follicle>,
}

impl Follicles {
    fn new(mut hairs: Vec<Follicle>) -> Self {
        let mut corners: Vec<_> = hairs.iter().flat_map(|(of, _)| *of).collect();
        corners.sort_unstable();
        corners.dedup();
        for i in hairs.iter_mut().flat_map(|(of, _)| of) {
            *i = corners.partition_point(|corner| corner < i) as u32;
        }
        Self { corners, hairs }
    }
}

fn floats<const N: usize>(from: &BufferGeometry, name: &str) -> Result<Vec<[f32; N]>, String> {
    let attribute = from
        .get_attribute(name)
        .ok_or_else(|| format!("missing {name} for hair"))?;
    let mut values = vec![[0.; N]; attribute.count()];
    for (i, value) in values.iter_mut().enumerate() {
        for (k, x) in value.iter_mut().enumerate() {
            *x = attribute.get_component(i, k).map_err(error)? as f32;
        }
    }
    Ok(values)
}

/// How one haircut is held, and its triangles. The ponytail goes with the crown of the
/// braid.
fn style(name: &str) -> (Style, usize) {
    match name {
        "Flyaways_1" => (Style::Tied, 150_000),
        "Flyaways_4" => (Style::Tail, 45_000),
        "Flyaways_11" | "Flyaways_13" | "Flyaways_14" => (Style::Tied, 180_000),
        "Flyaways_5" | "Flyaways_15" => (Style::Spikes, 180_000),
        _ => (Style::Cut, 180_000),
    }
}

fn grown(
    ribbons: &BufferGeometry,
    face: &BufferGeometry,
    (style, budget): (Style, usize),
) -> Result<Hair, String> {
    let light: Vec<_> = floats::<1>(ribbons, "color")?.concat();
    let inside: Vec<_> = floats::<2>(face, "uv2")?.iter().map(|uv| uv[1]).collect();
    Ok(Hair::grow(
        &Ribbons {
            position: &floats(ribbons, "position")?,
            normal: &floats(ribbons, "normal")?,
            uv: &floats(ribbons, "uv")?,
            size: &floats(ribbons, "uv1")?,
            curl: &floats(ribbons, "uv2")?,
            light: &light,
        },
        &Scalp {
            position: &floats(face, "position")?,
            normal: &floats(face, "normal")?,
            inside: &inside,
            index: face.get_index().ok_or("the face has no index")?,
        },
        style,
        budget,
    ))
}

/// The beard on a face, and the skin under each hair of it.
fn bearded(face: &BufferGeometry) -> Result<(BufferGeometry, Vec<Follicle>), String> {
    let inside: Vec<_> = floats::<2>(face, "uv2")?.iter().map(|uv| uv[0]).collect();
    let (hair, follicles) = Hair::beard(&Skin {
        position: &floats(face, "position")?,
        normal: &floats(face, "normal")?,
        chart: &floats(face, "uv1")?,
        inside: &inside,
        index: face.get_index().ok_or("the face has no index")?,
    });
    let corners = || follicles.iter().flat_map(|f| [f; CORNERS]);
    let mut geometry = combed(hair)?;
    // A corner of the skin has its own four joints. The closest one speaks for a hair.
    let closest = |(of, shares): &Follicle| {
        let most = (0..3).max_by(|&a, &b| shares[a].total_cmp(&shares[b]));
        of[most.unwrap_or(0)] as usize
    };
    let joints = floats::<4>(face, "skinIndex")?;
    let weights = floats::<4>(face, "skinWeight")?;
    let joints = corners().flat_map(|f| joints[closest(f)].map(|joint| joint as u16));
    let weights = corners().flat_map(|f| weights[closest(f)]);
    let joints = BufferAttribute::new(joints.collect(), 4, false).map_err(error)?;
    let weights = BufferAttribute::new(weights.collect(), 4, false).map_err(error)?;
    geometry.set_attribute("skinIndex", Attribute::U16(joints));
    geometry.set_attribute("skinWeight", Attribute::F32(weights));
    Ok((geometry, follicles))
}

pub(super) fn combed(hair: Hair) -> Result<BufferGeometry, String> {
    // All of it moves with the head, the only joint that is left.
    let count = hair.position.len() / 3;
    let mut geometry = BufferGeometry::default();
    let joints = BufferAttribute::new(vec![0; 4 * count], 4, false).map_err(error)?;
    let weights = [1_f32, 0., 0., 0.].repeat(count);
    geometry.set_attribute("skinIndex", Attribute::U16(joints));
    for (name, size, values) in [
        ("position", 3, hair.position),
        ("normal", 3, hair.along),
        ("tangent", 4, hair.out),
        ("uv", 2, hair.uv),
        ("uv1", 2, hair.place),
        ("color", 3, hair.tone),
        ("skinWeight", 4, weights),
    ] {
        let values = BufferAttribute::new(values, size, false).map_err(error)?;
        geometry.set_attribute(name, Attribute::F32(values));
    }
    geometry.set_index(Some(hair.index));
    Ok(geometry)
}
