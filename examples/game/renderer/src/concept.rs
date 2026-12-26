//! Local concept import. A worker calls the same shared material and facade
//! analysis as native hosts, then transfers the bounded renderer pack.
use distributed_game_world::{
    architecture::{BuildingStyle, RoofForm},
    caldera::{analyze_concept, bake_concept, Material},
};
use serde::Deserialize;
use serde_json::json;

#[path = "concept/glb.rs"]
mod glb;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StyleInput {
    height: f32,
    storeys: u8,
    frontage: f32,
    window_bays: u8,
    roof: String,
    #[serde(default = "default_roof_rise")]
    roof_rise: f32,
    #[serde(default)]
    columns: u8,
    wall: [f32; 3],
    roof_color: [f32; 3],
    trim: [f32; 3],
    window_color: [f32; 3],
}

fn default_roof_rise() -> f32 {
    0.32
}

#[derive(Deserialize)]
struct MetadataInput {
    style: StyleInput,
    material: String,
}

pub(crate) struct ParsedConcept {
    pub style: BuildingStyle,
    pub material: &'static str,
}

/// Validate complete metadata before touching the resident geometry or
/// texture maps. The worker's result is untrusted browser input.
pub(crate) fn parse_metadata(metadata: &str) -> Result<ParsedConcept, String> {
    let input: MetadataInput = serde_json::from_str(metadata).map_err(|e| e.to_string())?;
    let material = Material::from_key(&input.material).ok_or("Unknown concept material")?;
    let s = input.style;
    let roof = match s.roof.as_str() {
        "gabled" => RoofForm::Gabled,
        "hipped" => RoofForm::Hipped,
        "terraced" => RoofForm::Terraced,
        "dome" => RoofForm::Dome,
        "spire" => RoofForm::Spire,
        _ => return Err("Unknown concept roof".into()),
    };
    let colors = [s.wall, s.roof_color, s.trim, s.window_color];
    if !(1.45..=12.).contains(&s.height)
        || !(0.65..=2.4).contains(&s.frontage)
        || !(1..=4).contains(&s.storeys)
        || !(1..=6).contains(&s.window_bays)
        || !(0.03..=1.50).contains(&s.roof_rise)
        || s.columns > 6
        || !colors.iter().flatten().all(|c| (0.0..=1.0).contains(c))
    {
        return Err("Concept dimensions or pigments are outside their supported ranges".into());
    }
    Ok(ParsedConcept {
        material: material.info().tag,
        style: BuildingStyle {
            height: s.height,
            storeys: s.storeys,
            frontage: s.frontage,
            window_bays: s.window_bays,
            roof,
            roof_rise: s.roof_rise,
            columns: s.columns,
            wall: s.wall,
            roof_color: s.roof_color,
            trim: s.trim,
            window_color: s.window_color,
        },
    })
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct ConceptResult {
    pub(crate) metadata: String,
    pub(crate) packed: Vec<u8>,
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl ConceptResult {
    pub fn metadata(&self) -> String {
        self.metadata.clone()
    }

    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(js_name = takePack))]
    pub fn take_pack(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.packed)
    }
}

/// RGB8 has already been decoded and resized by the browser worker.
/// The worker receives no DOM or GPU state, so the bake cannot block play.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen(js_name = synthesizeConcept))]
pub fn synthesize_concept(
    width: u32,
    height: u32,
    rgb: &[u8],
    material: &str,
    side: u32,
) -> Result<ConceptResult, String> {
    if width > 1024 || height > 1024 || !(16..=512).contains(&side) {
        return Err("Unsupported concept or texture dimensions".into());
    }
    let analysis = analyze_concept(width, height, rgb).map_err(|e| e.to_string())?;
    let material = if material == "auto" {
        analysis.material
    } else {
        Material::from_key(material).ok_or("Unknown material recipe")?
    };
    let maps =
        bake_concept(width, height, rgb, &analysis, material, side).map_err(|e| e.to_string())?;
    let packed = maps.gpu_pack().map_err(|e| e.to_string())?.bytes;
    let s = analysis.style;
    let roof = match s.roof {
        RoofForm::Gabled => "gabled",
        RoofForm::Hipped => "hipped",
        RoofForm::Terraced => "terraced",
        RoofForm::Dome => "dome",
        RoofForm::Spire => "spire",
    };
    let roof_name = match roof {
        "dome" => "domed",
        "spire" => "spired",
        _ => roof,
    };
    let confidence = (analysis.confidence * 100.).round() as u32;
    let summary = format!(
        "{}-storey {} facade with {} window {}{}, using {}. {}% image-evidence confidence.",
        s.storeys,
        roof_name,
        s.window_bays,
        if s.window_bays == 1 { "bay" } else { "bays" },
        if s.columns == 0 {
            String::new()
        } else {
            format!(
                " and {} {}",
                s.columns,
                if s.columns == 1 { "column" } else { "columns" }
            )
        },
        material.info().name,
        confidence
    );
    let crop = analysis.wall_crop;
    let metadata = json!({
        "style": {
            "height":s.height, "storeys":s.storeys, "frontage":s.frontage,
            "windowBays":s.window_bays, "roof":roof, "roofRise":s.roof_rise, "columns":s.columns, "wall":s.wall,
            "roofColor":s.roof_color, "trim":s.trim, "windowColor":s.window_color,
        },
        "material": material.info().tag,
        "materialName": material.info().name,
        "confidence": analysis.confidence,
        "summary": summary,
        "evidence": {
            "bounds": analysis.bounds, "facade":analysis.facade,
            "roofline": analysis.roofline, "storeyLines":analysis.storey_lines,
            "wallCrop": [crop.x,crop.y,crop.width,crop.height],
            "windows": analysis.windows, "columns":analysis.columns,
            "sourceSize": [width,height],
        }
    })
    .to_string();
    Ok(ConceptResult { metadata, packed })
}

/// Export the generated concept using the same architecture mesh grammar.
/// The active material pack is embedded in a self-contained GLB.
#[cfg(any(target_arch = "wasm32", test))]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen(js_name = exportConceptGlb))]
pub fn export_concept_glb(metadata: &str, side: u32, packed: &[u8]) -> Result<Vec<u8>, String> {
    let concept = parse_metadata(metadata)?;
    glb::export_with_radius(&concept, side, packed, EXPORT_RADIUS).map(|(bytes, _)| bytes)
}

pub(crate) use glb::EXPORT_RADIUS;

/// Export to a custom native footprint and return measured geometry metadata.
#[cfg(not(target_arch = "wasm32"))]
pub fn export_concept_glb_with_radius(
    metadata: &str,
    side: u32,
    packed: &[u8],
    radius: f32,
) -> Result<(Vec<u8>, glb::ExportDimensions), String> {
    let concept = parse_metadata(metadata)?;
    glb::export_with_radius(&concept, side, packed, radius)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_pack_and_metadata_round_trip() {
        let mut generated =
            synthesize_concept(32, 32, &vec![112; 32 * 32 * 3], "slate", 16).unwrap();
        let metadata = generated.metadata();
        let parsed = parse_metadata(&metadata).unwrap();
        assert_eq!(parsed.material, "slate");
        assert!(parsed.style.height.is_finite());
        assert_eq!(generated.take_pack().len(), 16 * 16 * 12);
        assert!(generated.take_pack().is_empty());
        assert!(parse_metadata("{}").is_err());
        assert!(parse_metadata(&metadata.replace("\"slate\"", "\"unknown\"")).is_err());
        assert!(synthesize_concept(32, 32, &[], "auto", 16).is_err());
        assert!(synthesize_concept(32, 32, &vec![112; 32 * 32 * 3], "auto", 4096).is_err());
    }
}
