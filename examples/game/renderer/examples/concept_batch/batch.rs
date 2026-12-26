use crate::concept::{export_concept_glb_with_radius, synthesize_concept, EXPORT_RADIUS};
use distributed_game_world::caldera::Material;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbImage};
use serde_json::{json, Value};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{BufReader, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const DEFAULT_RESOLUTION: u32 = 192;
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_PIXELS: u64 = 16 * 1024 * 1024;
const MAX_INPUT_SIDE: u32 = 8192;
const ANALYSIS_SIDE: u32 = 512;
const USAGE: &str = "concept_batch --out NEW_DIRECTORY [--radius METRES] [--resolution PIXELS]\n\
    [--material auto|RECIPE] [--roof-rise RATIO] IMAGE [IMAGE ...]\n\
    PNG, JPEG and WebP. Radius 1.6–12 (default 2.4); resolution 16–512 (default 192). Roof rise 0.03–1.50, inferred by default.\n\
    Exit 0 for all successful, 1 for rejected items, 2 for command/manifest errors.";

#[derive(Debug)]
struct Options {
    out: PathBuf,
    radius: f32,
    resolution: u32,
    material: String,
    roof_rise: Option<f32>,
    images: Vec<PathBuf>,
}

fn options(args: impl IntoIterator<Item = OsString>) -> Result<Option<Options>, String> {
    let mut out = None;
    let mut radius = EXPORT_RADIUS;
    let mut resolution = DEFAULT_RESOLUTION;
    let mut material = "auto".to_owned();
    let mut roof_rise = None;
    let mut images = Vec::new();
    let mut args = args.into_iter();
    let mut positional = false;
    while let Some(arg) = args.next() {
        if positional {
            images.push(arg.into());
            continue;
        }
        match arg.to_str() {
            Some("--help" | "-h") => return Ok(None),
            Some("--") => positional = true,
            Some("--out") => {
                if out.is_some() {
                    return Err("--out may only be supplied once".into());
                }
                out = Some(PathBuf::from(args.next().ok_or("Missing --out directory")?));
            }
            Some(flag @ ("--radius" | "--resolution" | "--material" | "--roof-rise")) => {
                let value = args
                    .next()
                    .and_then(|v| v.into_string().ok())
                    .ok_or_else(|| format!("Missing or invalid value for {flag}"))?;
                match flag {
                    "--radius" => radius = value.parse().map_err(|_| "Invalid radius")?,
                    "--resolution" => {
                        resolution = value.parse().map_err(|_| "Invalid resolution")?
                    }
                    "--roof-rise" => {
                        roof_rise = Some(value.parse().map_err(|_| "Invalid roof rise")?)
                    }
                    _ => material = value,
                }
            }
            Some(flag) if flag.starts_with('-') => return Err(format!("Unknown option {flag}")),
            _ => images.push(arg.into()),
        }
    }
    if !(1.6..=12.).contains(&radius) || !(16..=512).contains(&resolution) {
        return Err("Radius or resolution is outside the supported range".into());
    }
    if roof_rise.is_some_and(|rise| !(0.03..=1.50).contains(&rise)) {
        return Err("Roof rise must be 0.03–1.50".into());
    }
    if material != "auto" && Material::from_key(&material).is_none() {
        return Err(format!("Unknown material recipe {material}"));
    }
    if images.is_empty() {
        return Err("Supply at least one concept image".into());
    }
    Ok(Some(Options {
        out: out.ok_or("Specify a new output directory with --out")?,
        radius,
        resolution,
        material,
        roof_rise,
        images,
    }))
}

fn decode(path: &Path) -> Result<(RgbImage, [u32; 2]), String> {
    let metadata = fs::metadata(path).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return Err("Input must be a regular image file of at most 32 MiB".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut reader = ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
    ) {
        return Err("Expected a PNG, JPEG or WebP image".into());
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_INPUT_SIDE);
    limits.max_image_height = Some(MAX_INPUT_SIDE);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (width, height) = decoder.dimensions();
    if width.min(height) < 16 || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err("Image must be at least 16 pixels per side and at most 16 megapixels".into());
    }
    if width.max(height) as u64 > u64::from(width.min(height)) * u64::from(ANALYSIS_SIDE / 16) {
        return Err("Image is too narrow for facade analysis; crop to the building".into());
    }
    let orientation = decoder.orientation().map_err(|e| e.to_string())?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    image.apply_orientation(orientation);
    let original = [image.width(), image.height()];
    let rgba = image.into_rgba8();
    if rgba.pixels().all(|pixel| pixel[3] == 0) {
        return Err("Image is entirely transparent".into());
    }
    // Match the browser's neutral backdrop before resizing translucent edges.
    let rgb = RgbImage::from_fn(original[0], original[1], |x, y| {
        let pixel = rgba.get_pixel(x, y);
        let alpha = u32::from(pixel[3]);
        let background = [226, 227, 224];
        image::Rgb(std::array::from_fn(|i| {
            ((u32::from(pixel[i]) * alpha + background[i] * (255 - alpha) + 127) / 255) as u8
        }))
    });
    drop(rgba);
    let largest = original[0].max(original[1]);
    let rgb = if largest > ANALYSIS_SIDE {
        let scale = ANALYSIS_SIDE as f64 / largest as f64;
        image::imageops::resize(
            &rgb,
            (original[0] as f64 * scale).round().max(1.) as u32,
            (original[1] as f64 * scale).round().max(1.) as u32,
            image::imageops::FilterType::Triangle,
        )
    } else {
        rgb
    };
    Ok((rgb, original))
}

fn filename(index: usize, path: &Path) -> String {
    let stem: String = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .take(64)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{:04}-{stem}.glb", index + 1)
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = File::create_new(path).map_err(|e| e.to_string())?;
    if let Err(error) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error.to_string());
    }
    Ok(())
}

fn model(options: &Options, index: usize, source: &Path) -> Result<Value, String> {
    let (rgb, original) = decode(source)?;
    let mut baked = synthesize_concept(
        rgb.width(),
        rgb.height(),
        rgb.as_raw(),
        &options.material,
        options.resolution,
    )?;
    let analysis: Value = serde_json::from_str(&baked.metadata()).map_err(|e| e.to_string())?;
    let mut authored = analysis.clone();
    if let Some(rise) = options.roof_rise {
        authored["style"]["roofRise"] = json!(rise);
    }
    let packed = baked.take_pack();
    let (mesh, geometry) = export_concept_glb_with_radius(
        &authored.to_string(),
        options.resolution,
        &packed,
        options.radius,
    )?;
    let name = filename(index, source);
    write_new(&options.out.join(&name), &mesh)?;
    Ok(
        json!({"input":source.to_string_lossy(), "status":"exported", "glb":name,
        "sourceSize":original, "bytes":mesh.len(), "analysis":analysis,
        "authoredStyle": authored["style"], "geometry":geometry}),
    )
}

fn run(options: &Options) -> Result<usize, String> {
    // Own a fresh directory so reruns can never inadvertently overwrite assets.
    fs::create_dir(&options.out)
        .map_err(|e| format!("Cannot create {}: {e}", options.out.display()))?;
    let mut models = Vec::with_capacity(options.images.len());
    let mut rejected = 0;
    for (index, source) in options.images.iter().enumerate() {
        match model(options, index, source) {
            Ok(value) => {
                eprintln!("Exported {}", source.display());
                models.push(value);
            }
            Err(error) => {
                eprintln!("Rejected {}: {error}", source.display());
                rejected += 1;
                models.push(
                    json!({"input":source.to_string_lossy(), "status":"rejected", "error":error}),
                );
            }
        }
    }
    let manifest = json!({"schemaVersion":1, "footprintRadiusMetres":options.radius,
        "textureResolution":options.resolution, "material":options.material, "roofRiseOverride":options.roof_rise,
        "exported":models.len()-rejected, "rejected":rejected, "models":models});
    let mut bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    let path = options.out.join("manifest.json");
    write_new(&path, &bytes).map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
    println!("{}", path.display());
    Ok(rejected)
}

pub(super) fn main() -> ExitCode {
    match options(std::env::args_os().skip(1)) {
        Ok(None) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Some(options)) => match run(&options) {
            Ok(0) => ExitCode::SUCCESS,
            Ok(_) => ExitCode::from(1),
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(2)
            }
        },
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, Rgba, RgbaImage};
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Sandbox(PathBuf);
    impl Sandbox {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            loop {
                let path = std::env::temp_dir().join(format!(
                    "concept-batch-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("{e}"),
                }
            }
        }
    }
    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn facade(gable: bool) -> RgbImage {
        RgbImage::from_fn(220, 160, |x, y| {
            let inside = (39..184).contains(&x);
            let across = (x as f32 - 111.5).abs() / 72.5;
            let top = if gable {
                (17. + across * 41.) as u32
            } else {
                35
            };
            let mut color = if inside && (top..58).contains(&y) {
                [55, 77, 88]
            } else if inside && (58..143).contains(&y) {
                [187, 142, 101]
            } else if y >= 143 {
                [97, 122, 83]
            } else {
                [165, 192, 209]
            };
            if inside && (58..143).contains(&y) {
                for row in [70, 108] {
                    for center in [65, 111, 157] {
                        if (center - 10..center + 10).contains(&x) && (row..row + 25).contains(&y) {
                            color = if (center - 7..center + 7).contains(&x)
                                && (row + 3..row + 22).contains(&y)
                                && x != center
                                && y != row + 12
                            {
                                [232, 160, 65]
                            } else {
                                [75, 52, 32]
                            };
                        }
                    }
                }
            }
            let detail = ((x * 73 + y * 151) % 11) as i32 - 5;
            Rgb(color.map(|c| (c + detail).clamp(0, 255) as u8))
        })
    }

    fn glb_json(path: &Path, resolution: u32) -> Value {
        let bytes = fs::read(path).unwrap();
        let number = |at| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!(&bytes[..4], b"glTF");
        assert_eq!(number(8), bytes.len());
        let json_end = 20 + number(12);
        let json: Value = serde_json::from_slice(&bytes[20..json_end]).unwrap();
        let bin = &bytes[json_end + 8..];
        assert_eq!(json["images"].as_array().unwrap().len(), 3);
        for image in json["images"].as_array().unwrap() {
            let view = &json["bufferViews"][image["bufferView"].as_u64().unwrap() as usize];
            let offset = view["byteOffset"].as_u64().unwrap() as usize;
            let end = offset + view["byteLength"].as_u64().unwrap() as usize;
            let pixels = image::load_from_memory_with_format(&bin[offset..end], ImageFormat::Png)
                .unwrap()
                .into_rgba8();
            assert_eq!(pixels.dimensions(), (resolution, resolution));
            assert!(pixels.pixels().any(|p| p != pixels.get_pixel(0, 0)));
        }
        json
    }

    #[test]
    fn batch_continues_after_rejection_and_exports_distinct_roofs() {
        let dir = Sandbox::new();
        let input = dir.0.join("facade.png");
        let same_stem = dir.0.join("facade.jpg");
        facade(true).save(&input).unwrap();
        facade(false).save(&same_stem).unwrap();
        let bad = dir.0.join("bad.png");
        fs::write(&bad, b"Not an actual PNG").unwrap();
        let opts = Options {
            out: dir.0.join("models"),
            radius: 4.,
            resolution: 32,
            material: "auto".into(),
            roof_rise: Some(0.30),
            images: vec![input, bad, same_stem],
        };
        assert_eq!(run(&opts).unwrap(), 1);
        let manifest: Value =
            serde_json::from_slice(&fs::read(opts.out.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["exported"], 2);
        assert_eq!(manifest["rejected"], 1);
        assert_eq!(manifest["models"][1]["status"], "rejected");
        let first = glb_json(&opts.out.join("0001-facade.glb"), 32);
        let second = glb_json(&opts.out.join("0003-facade.glb"), 32);
        let a = &first["nodes"][0]["extras"];
        let b = &second["nodes"][0]["extras"];
        assert_eq!(a["roof"], "gabled");
        assert_eq!(b["roof"], "terraced");
        assert_eq!(a["windowBays"], 3);
        assert_eq!(a["collisionRadiusMetres"], 4.);
        assert_eq!(a["roofRise"], 0.30_f32);
        assert_eq!(
            manifest["models"][0]["authoredStyle"]["roofRise"],
            a["roofRise"]
        );
        for key in [
            "authoredWallHeightMetres",
            "wallHeightMetres",
            "authoredStoreys",
            "builtStoreys",
            "boundsMetres",
            "dimensionsMetres",
        ] {
            assert_eq!(manifest["models"][0]["geometry"][key], a[key]);
        }
        assert_ne!(
            manifest["models"][0]["analysis"]["style"]["roofRise"],
            a["roofRise"]
        );
        assert_ne!(
            first["accessors"][0]["max"][1],
            second["accessors"][0]["max"][1]
        );
        assert!(run(&opts).is_err());
    }

    #[test]
    fn decode_limits_format_transparency_and_resize() {
        let dir = Sandbox::new();
        let input = dir.0.join("alpha.png");
        let mut rgba = RgbaImage::from_pixel(800, 600, Rgba([255, 0, 0, 0]));
        rgba.save(&input).unwrap();
        assert!(decode(&input).is_err());
        rgba.put_pixel(400, 300, Rgba([0, 0, 0, 255]));
        rgba.save(&input).unwrap();
        let (resized, original) = decode(&input).unwrap();
        assert_eq!(original, [800, 600]);
        assert_eq!(resized.dimensions(), (512, 384));
        assert_eq!(resized.get_pixel(0, 0).0, [226, 227, 224]);
        let webp = dir.0.join("untagged");
        facade(true)
            .save_with_format(&webp, ImageFormat::WebP)
            .unwrap();
        assert_eq!(decode(&webp).unwrap().1, [220, 160]);
        let tiny = dir.0.join("tiny.png");
        RgbImage::new(8, 8).save(&tiny).unwrap();
        assert!(decode(&tiny).is_err());
        let panorama = dir.0.join("panorama.png");
        RgbImage::new(8192, 16).save(&panorama).unwrap();
        assert!(decode(&panorama).is_err());
        let huge = dir.0.join("huge.png");
        File::create(&huge)
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        assert!(decode(&huge).is_err());
    }

    #[test]
    fn rejects_out_of_range_options_before_creating_output() {
        for args in [
            vec!["--out", "out", "--resolution", "999", "input.png"],
            vec!["--out", "out", "--radius", "NaN", "input.png"],
            vec!["--out", "out", "--roof-rise", "1.51", "input.png"],
            vec!["--out", "out", "--material", "unknown", "input.png"],
            vec!["--out", "out"],
            vec!["input.png"],
        ] {
            assert!(options(args.into_iter().map(OsString::from)).is_err());
        }
        assert!(options(["--help"].into_iter().map(OsString::from))
            .unwrap()
            .is_none());
    }
}
