//! Offline authoring CLI for the Caldera procedural material port.
use distributed_game_world::caldera::{
    bake_with_depth, ConceptPatch, Crop, Material, CATALOG, GPU_PACK_REVISION,
};
use std::{error::Error, path::PathBuf};

const USAGE: &str =
    "Usage: bake_materials --out DIR [--size N] [--material ID|TAG|SLUG ... | --all]\n\
    [--concept IMAGE [--crop X,Y,W,H | --atlas]] [--depth AMPLITUDE] [--gpu]\n\
    --list  List the 24 original materials.\n\
    --gpu   Write renderer RGBA packs and manifest.json instead of PNGs.\n\
    Without --material, all 24 materials are baked. Default size is 2048.\n\
    --concept accepts a PNG/JPEG image. --crop uses a top-left pixel rectangle.\n\
    --atlas uses the original Caldera catalog rectangles for a matching concept atlas.";

struct Options {
    out: PathBuf,
    size: u32,
    selected: Vec<Material>,
    concept: Option<PathBuf>,
    crop: Option<Crop>,
    atlas: bool,
    gpu: bool,
    depth: Option<f32>,
}

fn options() -> Result<Option<Options>, Box<dyn Error>> {
    let mut out = None;
    let mut size = 2048;
    let mut selected = Vec::new();
    let mut concept = None;
    let mut crop = None;
    let mut atlas = false;
    let mut depth = None;
    let mut all = false;
    let mut gpu = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} requires a value"));
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(None);
            }
            "--list" => {
                for m in CATALOG {
                    println!(
                        "{}  {:16} {:22} {:9} repeat={} depth={}",
                        m.id, m.slug, m.name, m.kind, m.repeat, m.depth
                    );
                }
                return Ok(None);
            }
            "--out" => out = Some(PathBuf::from(value()?)),
            "--size" => size = value()?.parse()?,
            "--material" => {
                let key = value()?;
                let material =
                    Material::from_key(&key).ok_or_else(|| format!("unknown material: {key}"))?;
                if !selected.contains(&material) {
                    selected.push(material);
                }
            }
            "--all" => all = true,
            "--concept" => concept = Some(PathBuf::from(value()?)),
            "--crop" => {
                let text = value()?;
                let values = text
                    .split(',')
                    .map(str::parse::<u32>)
                    .collect::<Result<Vec<_>, _>>()?;
                let rect: [u32; 4] = values.try_into().map_err(|_| "--crop expects X,Y,W,H")?;
                crop = Some(Crop::from(rect));
            }
            "--atlas" => atlas = true,
            "--gpu" => gpu = true,
            "--depth" => depth = Some(value()?.parse()?),
            _ => return Err(format!("unknown argument: {arg}\n{USAGE}").into()),
        }
    }
    if all && !selected.is_empty() {
        return Err("choose --all or individual --material values".into());
    }
    if selected.is_empty() {
        selected = Material::ALL.to_vec();
    }
    if atlas && crop.is_some() {
        return Err("choose --atlas or --crop".into());
    }
    if concept.is_none() && (atlas || crop.is_some()) {
        return Err("--crop and --atlas require --concept".into());
    }
    let out = out.ok_or("--out is required (use --help for usage)")?;
    Ok(Some(Options {
        out,
        size,
        selected,
        concept,
        crop,
        atlas,
        gpu,
        depth,
    }))
}

fn main() -> Result<(), Box<dyn Error>> {
    let Some(options) = options()? else {
        return Ok(());
    };
    let source = options
        .concept
        .as_ref()
        .map(|path| image::open(path).map(|im| im.to_rgb8()))
        .transpose()?;
    std::fs::create_dir_all(&options.out)?;
    let mut gpu_materials = Vec::new();
    for material in options.selected {
        let info = material.info();
        let crop = if options.atlas {
            Some(Crop::from(info.region))
        } else {
            options.crop
        };
        let patch = source
            .as_ref()
            .map(|img| ConceptPatch::from_rgb8(img.width(), img.height(), img.as_raw(), crop))
            .transpose()?;
        let depth = options.depth.unwrap_or(info.depth);
        let start = std::time::Instant::now();
        let maps = bake_with_depth(material, options.size, patch.as_ref(), depth)?;
        let crop = patch.as_ref().map(|p| {
            let c = p.crop();
            [c.x, c.y, c.width, c.height]
        });
        if options.gpu {
            let pack = maps.gpu_pack()?;
            let file = format!("{}.rgba", info.tag);
            std::fs::write(options.out.join(&file), &pack.bytes)?;
            gpu_materials.push(serde_json::json!({
                "id":info.tag,"numeric_id":info.id,"slug":info.slug,"label":info.name,"kind":info.kind,
                "file":file,"repeat":info.repeat,"depth":depth,"byte_length":pack.bytes.len(),"crop":crop,
            }));
            println!(
                "{}: {}×{} GPU pack in {:.2}s",
                info.slug,
                options.size,
                options.size,
                start.elapsed().as_secs_f32()
            );
            continue;
        }
        let folder = options.out.join(info.slug);
        maps.write_pngs(&folder)?;
        let metadata = serde_json::json!({
            "id":info.id,"slug":info.slug,"tag":info.tag,"name":info.name,"kind":info.kind,
            "repeat":info.repeat,"depth":depth,"size":options.size,"reference_region":info.region,
            "reference_center":info.center,"reference_swatches":info.swatches,"note":info.note,"crop":crop,
            "maps":{"BaseColor":"RGB8 sRGB","Normal":"RGB16 OpenGL +Y","Height":"Gray16","Roughness":"Gray8","Metallic":"Gray8","AO":"Gray8"}
        });
        std::fs::write(
            folder.join("material.json"),
            serde_json::to_vec_pretty(&metadata)?,
        )?;
        println!(
            "{}: {}×{} six maps in {:.2}s",
            info.slug,
            options.size,
            options.size,
            start.elapsed().as_secs_f32()
        );
    }
    if options.gpu {
        let plane_bytes = u64::from(options.size) * u64::from(options.size) * 4;
        let manifest = serde_json::json!({
            "revision":GPU_PACK_REVISION,"size":options.size,
            "planes":[
                {"name":"albedo_height","format":"RGBA8","color_space":"srgb_rgb_linear_alpha","offset":0,"byte_length":plane_bytes,"channels":["base_color_r","base_color_g","base_color_b","height"]},
                {"name":"normal","format":"RGBA8","color_space":"linear","offset":plane_bytes,"byte_length":plane_bytes,"channels":["normal_x","normal_y","normal_z","opaque"],"normal_convention":"OpenGL +Y"},
                {"name":"ao_roughness_metallic","format":"RGBA8","color_space":"linear","offset":plane_bytes*2,"byte_length":plane_bytes,"channels":["ao","roughness","metallic","opaque"]}
            ],
            "materials":gpu_materials,
        });
        std::fs::write(
            options.out.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest)?,
        )?;
    }
    Ok(())
}
