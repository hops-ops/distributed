//! Self-contained glTF 2.0 binary export of the actual authored house.
//! Export is demand-driven and uses the existing CPU mesh and texture pack.
use super::ParsedConcept;
use distributed_game_world::architecture::{Mesh, Point, Surface};
use serde::Serialize;
use serde_json::{json, Value};

/// The representative export owns the same collision-sized circle as a
/// medium building site. Its local metre dimensions and pivot are explicit.
pub(crate) const EXPORT_RADIUS: f32 = 2.4;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExportDimensions {
    collision_radius_metres: f32,
    authored_wall_height_metres: f32,
    wall_height_metres: f32,
    authored_storeys: u8,
    built_storeys: u8,
    bounds_metres: [[f32; 3]; 2],
    dimensions_metres: [f32; 3],
}
const SURFACES: [Surface; 12] = [
    Surface::Masonry,
    Surface::Rock,
    Surface::Timber,
    Surface::Roof,
    Surface::Metal,
    Surface::Foliage,
    Surface::Fabric,
    Surface::Crystal,
    Surface::Cut,
    Surface::Paving,
    Surface::PavingInlay,
    Surface::Boards,
];

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normals(mesh: &Mesh) -> Vec<f32> {
    let points = mesh.positions.as_chunks::<3>().0;
    let mut normals = vec![[0.; 3]; points.len()];
    for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = [a, b, c].map(|i| i as usize);
        let sub = |i: usize| std::array::from_fn(|j| points[i][j] - points[a][j]);
        let n = cross(sub(b), sub(c));
        for i in [a, b, c] {
            for (component, value) in normals[i].iter_mut().zip(n) {
                *component += value;
            }
        }
    }
    normals
        .into_iter()
        .flat_map(|n| {
            let length = n.iter().map(|v| v * v).sum::<f32>().sqrt();
            if length > 1e-8 {
                n.map(|v| v / length)
            } else {
                [0., 1., 0.]
            }
        })
        .collect()
}

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn integers(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// Minimal PNG writer for the already-baked tightly packed RGBA planes.
/// Stored DEFLATE blocks avoid introducing an extra WASM image codec.
/// CRC32 and Adler32 protect all chunks and the zlib payload.
fn png_rgba(side: u32, pixels: &[u8], srgb: bool) -> Vec<u8> {
    let stride = side as usize * 4;
    let mut raw = Vec::with_capacity((stride + 1) * side as usize);
    for row in pixels.chunks_exact(stride) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut zlib = vec![0x78, 0x01];
    let chunks = raw.len().div_ceil(65535);
    for (i, block) in raw.chunks(65535).enumerate() {
        let n = block.len() as u16;
        zlib.push(u8::from(i + 1 == chunks));
        zlib.extend_from_slice(&n.to_le_bytes());
        zlib.extend_from_slice(&(!n).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &v in &raw {
        a = (a + u32::from(v)) % 65521;
        b = (b + a) % 65521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend(side.to_be_bytes());
    ihdr.extend(side.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    png_chunk(&mut png, b"IHDR", &ihdr);
    if srgb {
        png_chunk(&mut png, b"sRGB", &[0]);
    }
    png_chunk(&mut png, b"IDAT", &zlib);
    png_chunk(&mut png, b"IEND", &[]);
    png
}

fn png_chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = png.len();
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    let mut crc = u32::MAX;
    for &value in &png[start..] {
        crc ^= u32::from(value);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    png.extend_from_slice(&(!crc).to_be_bytes());
}

#[derive(Default)]
struct Binary {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Binary {
    fn align(&mut self) {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
    }

    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        self.align();
        let index = self.views.len();
        let mut view = json!({
            "buffer":0,"byteOffset":self.bytes.len(),"byteLength":bytes.len()
        });
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        self.views.push(view);
        self.bytes.extend_from_slice(bytes);
        index
    }

    fn accessor(
        &mut self,
        view: usize,
        component: u32,
        count: usize,
        kind: &str,
        bounds: Option<(Point, Point)>,
    ) -> usize {
        let index = self.accessors.len();
        let mut access = json!({
            "bufferView":view,"byteOffset":0,"componentType":component,"count":count,"type":kind
        });
        if let Some((min, max)) = bounds {
            access["min"] = json!(min);
            access["max"] = json!(max);
        }
        self.accessors.push(access);
        index
    }

    fn attribute(
        &mut self,
        values: &[f32],
        width: usize,
        kind: &str,
        bounds: Option<(Point, Point)>,
    ) -> usize {
        let view = self.view(&floats(values), Some(34962));
        self.accessor(view, 5126, values.len() / width, kind, bounds)
    }
}

fn material(role: Surface, concept: &ParsedConcept) -> Value {
    let (name, roughness, metalness) = match role {
        Surface::Masonry => ("Image-derived masonry", 1., 1.),
        Surface::Rock => ("Rock", 0.91, 0.),
        Surface::Timber => ("Timber and mullions", 0.82, 0.),
        Surface::Roof => ("Regional roof finish", 0.52, 0.14),
        Surface::Metal => ("Metal trim", 0.34, 0.72),
        Surface::Foliage => ("Foliage", 0.86, 0.),
        Surface::Fabric => ("Fabric", 0.82, 0.),
        Surface::Crystal => ("Window glazing", 0.25, 0.08),
        Surface::Cut => ("Weathered stone", 0.91, 0.),
        Surface::Paving => ("Paving stone", 0.88, 0.),
        Surface::PavingInlay => ("Glazed paving inlay", 0.58, 0.),
        Surface::Boards => ("Old boards", 0.86, 0.),
    };
    let mut value = json!({
        "name":name,
        "pbrMetallicRoughness":{
            "baseColorFactor":[1.,1.,1.,1.],
            "roughnessFactor":roughness,
            "metallicFactor":metalness,
        },
        // Mesh boundaries retain their native hard facets. Double-sided
        // roof trim and decorative banners match the live material pass.
        "doubleSided":true,
        "alphaMode":"OPAQUE",
    });
    if role == Surface::Masonry {
        value["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index":0});
        value["pbrMetallicRoughness"]["metallicRoughnessTexture"] = json!({"index":2});
        value["normalTexture"] = json!({"index":1,"scale":0.85});
        value["occlusionTexture"] = json!({"index":2,"strength":0.58});
        value["extras"] = json!({
            "calderaMaterial":concept.material,
            "baseColorAlpha":"normalized relief height"
        });
    }
    if role == Surface::Crystal {
        value["emissiveFactor"] = json!(concept.style.window_color.map(|c| (c * 0.32).min(1.)));
    }
    value
}

#[cfg(test)]
pub(super) fn export(concept: &ParsedConcept, side: u32, packed: &[u8]) -> Result<Vec<u8>, String> {
    export_with_radius(concept, side, packed, EXPORT_RADIUS).map(|(bytes, _)| bytes)
}

pub(super) fn export_with_radius(
    concept: &ParsedConcept,
    side: u32,
    packed: &[u8],
    radius: f32,
) -> Result<(Vec<u8>, ExportDimensions), String> {
    if !(1.6..=12.).contains(&radius) {
        return Err("Concept footprint radius must be 1.6–12 metres".into());
    }
    if !(16..=512).contains(&side) || packed.len() != 12 * side as usize * side as usize {
        return Err("Invalid concept texture pack".into());
    }
    let mut mesh = Mesh::default();
    concept
        .style
        .emit(&mut mesh, [0.; 3], radius, 0., 0x8f75_2a13);
    if mesh.positions.is_empty() {
        return Err("Concept has no building geometry".into());
    }
    let mut bin = Binary::default();
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for point in mesh.positions.as_chunks::<3>().0 {
        for c in 0..3 {
            lo[c] = lo[c].min(point[c]);
            hi[c] = hi[c].max(point[c]);
        }
    }
    let positions = bin.attribute(&mesh.positions, 3, "VEC3", Some((lo, hi)));
    let normal = bin.attribute(&normals(&mesh), 3, "VEC3", None);
    let uv = bin.attribute(&crate::facade_uv::facade_uv(&mesh), 2, "VEC2", None);
    let colors = mesh
        .colors
        .as_chunks::<3>()
        .0
        .iter()
        .zip(&mesh.materials)
        .flat_map(|(&c, &role)| {
            if role == Surface::Masonry {
                // The concept's albedo already includes the wall pigment.
                // The live renderer applies this same restrained modulation.
                c.map(|v| (0.86 + 0.17 * v).min(1.))
            } else {
                c
            }
        })
        .collect::<Vec<_>>();
    let color = bin.attribute(&colors, 3, "VEC3", None);
    let attributes = json!({"POSITION":positions,"NORMAL":normal,"TEXCOORD_0":uv,"COLOR_0":color});
    let mut groups: [Vec<u32>; SURFACES.len()] = std::array::from_fn(|_| Vec::new());
    for &tri in mesh.indices.as_chunks::<3>().0 {
        let points = mesh.positions.as_chunks::<3>().0;
        let [a, b, c] = tri.map(|i| points[i as usize]);
        let normal = cross(
            std::array::from_fn(|j| b[j] - a[j]),
            std::array::from_fn(|j| c[j] - a[j]),
        );
        // Lathe point caps can contain zero-area triangles. Their
        // degenerate indices have no visible contribution to the asset.
        if normal.iter().map(|v| v * v).sum::<f32>() > 1e-12 {
            groups[mesh.materials[tri[0] as usize] as usize].extend(tri);
        }
    }
    let material_count = groups
        .iter()
        .rposition(|indices| !indices.is_empty())
        .map_or(0, |last| last + 1)
        .max(Surface::Cut as usize + 1);
    let mut primitives = Vec::new();
    for (i, indices) in groups.iter().enumerate() {
        if indices.is_empty() {
            continue;
        }
        let view = bin.view(&integers(indices), Some(34963));
        let accessor = bin.accessor(view, 5125, indices.len(), "SCALAR", None);
        primitives.push(json!({
            "attributes":attributes,"indices":accessor,"material":i,"mode":4
        }));
    }
    let mut images = Vec::new();
    for (i, (name, plane)) in [
        "Base color and height",
        "Tangent-space normal",
        "Occlusion roughness metalness",
    ]
    .into_iter()
    .zip(packed.chunks_exact(packed.len() / 3))
    .enumerate()
    {
        let encoded = png_rgba(side, plane, i == 0);
        let view = bin.view(&encoded, None);
        images.push(json!({"name":name,"bufferView":view,"mimeType":"image/png"}));
    }
    bin.align();
    let style = concept.style;
    let (height, floors) = style
        .fitted_wall(radius)
        .ok_or("Invalid footprint radius")?;
    let dimensions = ExportDimensions {
        collision_radius_metres: radius,
        authored_wall_height_metres: style.height,
        wall_height_metres: height,
        authored_storeys: style.storeys,
        built_storeys: floors,
        bounds_metres: [lo, hi],
        dimensions_metres: std::array::from_fn(|i| hi[i] - lo[i]),
    };
    let mut extras = serde_json::to_value(dimensions).map_err(|e| e.to_string())?;
    extras["windowBays"] = json!(style.window_bays);
    extras["columns"] = json!(style.columns);
    extras["roofRise"] = json!(style.roof_rise);
    extras["roof"] = json!(format!("{:?}", style.roof).to_lowercase());
    extras["material"] = json!(concept.material);
    let document = json!({
        "asset":{"version":"2.0","generator":"Distributed procedural architecture"},
        "scene":0,
        "scenes":[{"nodes":[0]}],
        "nodes":[{"name":"Reference building","mesh":0,"extras":extras}],
        "meshes":[{"name":"Generated facade and roof","primitives":primitives}],
        "buffers":[{"byteLength":bin.bytes.len()}],
        "bufferViews":bin.views,
        "accessors":bin.accessors,
        "images":images,
        "samplers":[{"magFilter":9729,"minFilter":9987,"wrapS":10497,"wrapT":10497}],
        "textures":(0..3).map(|source|json!({"sampler":0,"source":source})).collect::<Vec<_>>(),
        "materials":SURFACES[..material_count].iter().map(|&role|material(role,concept)).collect::<Vec<_>>(),
    });
    let mut json = serde_json::to_vec(&document).map_err(|e| e.to_string())?;
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + 8 + bin.bytes.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(json.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend(json);
    glb.extend_from_slice(&(bin.bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend(bin.bytes);
    Ok((glb, dimensions))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::concept::{parse_metadata, synthesize_concept};

    #[test]
    fn measured_wall_height_and_bounds_match_the_fitted_asset() {
        let mut result =
            synthesize_concept(32, 32, &vec![148; 32 * 32 * 3], "plaster", 16).unwrap();
        let mut data: Value = serde_json::from_str(&result.metadata()).unwrap();
        data["style"]["height"] = json!(12.);
        data["style"]["storeys"] = json!(4);
        data["style"]["roof"] = json!("gabled");
        data["style"]["roofRise"] = json!(0.55);
        let concept = parse_metadata(&data.to_string()).unwrap();
        let packed = result.take_pack();
        for radius in [1.6, 2.4, 4.5] {
            let (bytes, geometry) = export_with_radius(&concept, 16, &packed, radius).unwrap();
            let end = 20 + u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
            let glb: Value = serde_json::from_slice(&bytes[20..end]).unwrap();
            let extras = &glb["nodes"][0]["extras"];
            assert_eq!(extras["authoredWallHeightMetres"], 12.);
            assert_eq!(extras["wallHeightMetres"], (radius * 2.5 + 2.).min(12.));
            assert_eq!(extras["builtStoreys"], 4);
            for (bound, key) in [(0, "min"), (1, "max")] {
                for axis in 0..3 {
                    let a = extras["boundsMetres"][bound][axis].as_f64().unwrap() as f32;
                    let b = glb["accessors"][0][key][axis].as_f64().unwrap() as f32;
                    assert_eq!(a, b);
                }
            }
            for axis in 0..3 {
                assert_eq!(
                    geometry.dimensions_metres[axis],
                    extras["dimensionsMetres"][axis].as_f64().unwrap() as f32
                );
            }
            assert!(geometry.bounds_metres[1][1] > geometry.wall_height_metres);
        }
        data["style"]["roofRise"] = json!(0.15);
        let low = parse_metadata(&data.to_string()).unwrap();
        let (_, low) = export_with_radius(&low, 16, &packed, 2.4).unwrap();
        let (_, steep) = export_with_radius(&concept, 16, &packed, 2.4).unwrap();
        assert!(steep.bounds_metres[1][1] > low.bounds_metres[1][1] + 0.5);
    }

    #[test]
    fn glb_has_aligned_mesh_accessors_and_embedded_pbr_images() {
        let mut result =
            synthesize_concept(32, 32, &vec![148; 32 * 32 * 3], "plaster", 16).unwrap();
        let metadata = result.metadata();
        let concept = parse_metadata(&metadata).unwrap();
        let packed = result.take_pack();
        let glb = crate::concept::export_concept_glb(&metadata, 16, &packed).unwrap();
        assert_eq!(&glb[..4], b"glTF");
        let number =
            |start: usize| u32::from_le_bytes(glb[start..start + 4].try_into().unwrap()) as usize;
        assert_eq!(number(4), 2);
        assert_eq!(number(8), glb.len());
        assert_eq!(&glb[16..20], b"JSON");
        let end = 20 + number(12);
        let document: Value = serde_json::from_slice(&glb[20..end]).unwrap();
        let bin = &glb[end + 8..];
        assert_eq!(number(end), bin.len());
        assert_eq!(&glb[end + 4..end + 8], b"BIN\0");
        let views = document["bufferViews"].as_array().unwrap();
        assert!(views
            .iter()
            .all(|v| v["byteOffset"].as_u64().unwrap() % 4 == 0));
        for image in document["images"].as_array().unwrap() {
            let view = &views[image["bufferView"].as_u64().unwrap() as usize];
            let start = view["byteOffset"].as_u64().unwrap() as usize;
            assert_eq!(&bin[start..start + 8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        }
        let accessors = document["accessors"].as_array().unwrap();
        let primitives = document["meshes"][0]["primitives"].as_array().unwrap();
        let attributes = &primitives[0]["attributes"];
        let normal_accessor = &accessors[attributes["NORMAL"].as_u64().unwrap() as usize];
        let position_accessor = &accessors[attributes["POSITION"].as_u64().unwrap() as usize];
        // Decode positions independently from the container. The exported
        // representative model is the same native authored mesh, not a
        // second hand-built approximation of its silhouette.
        let mut expected = Mesh::default();
        concept
            .style
            .emit(&mut expected, [0.; 3], EXPORT_RADIUS, 0., 0x8f75_2a13);
        let position_view = &views[position_accessor["bufferView"].as_u64().unwrap() as usize];
        let start = position_view["byteOffset"].as_u64().unwrap() as usize;
        let finish = start + position_view["byteLength"].as_u64().unwrap() as usize;
        let decoded = bin[start..finish]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&f| f32::from_le_bytes(f))
            .collect::<Vec<_>>();
        assert_eq!(decoded, expected.positions);
        for key in ["NORMAL", "COLOR_0", "TEXCOORD_0"] {
            assert_eq!(
                accessors[attributes[key].as_u64().unwrap() as usize]["count"],
                position_accessor["count"]
            );
        }
        let view = &views[normal_accessor["bufferView"].as_u64().unwrap() as usize];
        let start = view["byteOffset"].as_u64().unwrap() as usize;
        let end = start + view["byteLength"].as_u64().unwrap() as usize;
        for sample in bin[start..end].as_chunks::<12>().0 {
            let n: [f32; 3] = std::array::from_fn(|i| {
                f32::from_le_bytes(sample[i * 4..i * 4 + 4].try_into().unwrap())
            });
            assert!((n.iter().map(|v| v * v).sum::<f32>() - 1.).abs() < 0.0001);
        }
        assert_eq!(document["images"].as_array().unwrap().len(), 3);
        assert!(
            document["meshes"][0]["primitives"]
                .as_array()
                .unwrap()
                .len()
                >= 3
        );
        assert_eq!(glb, export(&concept, 16, &packed).unwrap());
        assert!(export(&concept, 16, &packed[..5]).is_err());
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (custom, dimensions) =
                crate::concept::export_concept_glb_with_radius(&metadata, 16, &packed, 4.0)
                    .unwrap();
            let json_end = 20 + u32::from_le_bytes(custom[12..16].try_into().unwrap()) as usize;
            let custom: Value = serde_json::from_slice(&custom[20..json_end]).unwrap();
            assert_eq!(custom["nodes"][0]["extras"]["collisionRadiusMetres"], 4.0);
            assert_eq!(
                serde_json::to_value(dimensions).unwrap()["boundsMetres"],
                custom["nodes"][0]["extras"]["boundsMetres"]
            );
            assert!(
                custom["accessors"][0]["max"][0].as_f64().unwrap()
                    > position_accessor["max"][0].as_f64().unwrap()
            );
            for radius in [f32::NAN, 0., f32::INFINITY, 13.] {
                assert!(crate::concept::export_concept_glb_with_radius(
                    &metadata, 16, &packed, radius
                )
                .is_err());
            }
        }
    }
}
