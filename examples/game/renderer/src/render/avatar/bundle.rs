//! Import either GLB using the unpacked download as the sole backing buffer.
//! The importer takes whole vectors, so point views into the original vector
//! instead of allocating a second copy of both models and all their atlases.
use gltf::json::validation::USize64;
use std::ops::Range;

pub fn glb_length(data: &[u8]) -> Result<usize, &'static str> {
    let header = data.first_chunk::<12>().ok_or("incomplete GLB header")?;
    if &header[..8] != b"glTF\x02\0\0\0" {
        return Err("expected a glTF 2.0 character");
    }
    Ok(u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize)
}

pub fn model(data: &[u8], range: Range<usize>) -> Result<gltf::Gltf, String> {
    let base = range.start;
    let end = range.end;
    let bytes = data.get(range).ok_or("invalid character boundary")?;
    if glb_length(bytes)? != bytes.len() {
        return Err("unexpected character data length".into());
    }
    let glb = gltf::binary::Glb::from_slice(bytes).map_err(|e| e.to_string())?;
    let bin = glb.bin.ok_or("missing avatar BIN chunk")?;
    // The GLB header and both chunk headers precede the padded JSON and
    // BIN payloads. No other chunks are used by the self-contained pack.
    let start = 12 + 8 + glb.json.len() + 8;
    if start + bin.len() != bytes.len() {
        return Err("unexpected avatar chunks".into());
    }
    let mut doc: gltf::json::Root = serde_json::from_slice(&glb.json).map_err(|e| e.to_string())?;
    let [buffer] = doc.buffers.as_mut_slice() else {
        return Err("expected one avatar buffer".into());
    };
    let length = buffer.byte_length.0;
    if buffer.uri.is_some() || length > bin.len() as u64 {
        return Err("invalid embedded avatar buffer".into());
    }
    // Check against this model's *original* BIN before rebasing. A bad
    // view must never reach another GLB or the padding between chunks.
    for view in &mut doc.buffer_views {
        let offset = view.byte_offset.unwrap_or_default().0;
        if offset > length || view.byte_length.0 > length - offset {
            return Err("invalid avatar buffer view".into());
        }
        view.byte_offset = Some(USize64((base + start) as u64 + offset));
    }
    buffer.byte_length = USize64(end as u64);
    // Portable GLBs default to an everyday outfit. Traverse the union of
    // scene roots once so all fitted options share a single armature.
    let mut roots = doc
        .scenes
        .iter()
        .flat_map(|s| s.nodes.iter().copied())
        .collect::<Vec<_>>();
    roots.sort_unstable_by_key(|node| node.value());
    roots.dedup_by_key(|node| node.value());
    doc.scenes
        .first_mut()
        .ok_or("missing wardrobe scenes")?
        .nodes = roots;
    let document = gltf::Document::from_json(doc).map_err(|e| e.to_string())?;
    Ok(gltf::Gltf {
        document,
        blob: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gltf::binary::{Glb, Header};

    fn pack(bin: &[u8], offset: u64) -> Vec<u8> {
        let json = serde_json::json!({
            "asset": {"version": "2.0"},
            "buffers": [{"byteLength": bin.len()}],
            "bufferViews": [
                {"buffer": 0, "byteLength": 1},
                {"buffer": 0, "byteOffset": offset, "byteLength": 2}
            ],
            "nodes": [{}, {}],
            "scenes": [{"nodes": [0]}, {"nodes": [1, 0]}]
        });
        Glb {
            header: Header {
                magic: *b"glTF",
                version: 2,
                length: 0,
            },
            json: json.to_string().into_bytes().into(),
            bin: Some(bin.into()),
        }
        .to_vec()
        .unwrap()
    }

    #[test]
    fn both_models_read_their_own_unpadded_views_and_union_of_scene_roots() {
        let data = [pack(b"alpha", 3), pack(b"bravo!", 3)].concat();
        let split = glb_length(&data).unwrap();
        for (range, bytes) in [(0..split, b"aha"), (split..data.len(), b"bvo")] {
            let asset = model(&data, range).unwrap();
            assert!(asset.blob.is_none());
            assert_eq!(asset.scenes().next().unwrap().nodes().count(), 2);
            let views = asset
                .views()
                .flat_map(|v| &data[v.offset()..v.offset() + v.length()])
                .copied()
                .collect::<Vec<_>>();
            assert_eq!(views, bytes);
        }
    }

    #[test]
    fn views_cannot_run_into_padding_or_the_next_model() {
        for offset in [4, 8, u64::MAX] {
            let data = [pack(b"alpha", offset), pack(b"bravo", 3)].concat();
            assert!(model(&data, 0..glb_length(&data).unwrap()).is_err());
        }
    }
}
