//! CPU port of the Caldera material catalog and six-map bake (MIT).
//! Material colour is authored in sRGB, blended in linear light, and emitted
//! as encoded bytes. All scalar signals and OpenGL tangent normals preserve
//! the original shader conventions. No image or GPU is required for sampling.
mod bake;
mod catalog;
mod concept;
mod core;
mod forms;
mod patch;
mod region;

pub use bake::{bake, bake_with_depth, GpuPack, Maps, GPU_PACK_REVISION};
pub use catalog::{Material, MaterialInfo, CATALOG};
pub use concept::{analyze_concept, bake_concept, ConceptAnalysis};
use glam::{Vec2, Vec3};
pub use patch::{ConceptPatch, Crop};
pub use region::{analyze_region, bake_region, RegionPalette};
use std::fmt;

/// Invalid source or bake dimensions and relief settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BakeError {
    InvalidImage,
    InvalidCrop,
    InvalidSize,
    InvalidDepth,
}
impl fmt::Display for BakeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidImage => "expected nonempty packed RGB8 image data",
            Self::InvalidCrop => "crop must be nonempty and inside the source image",
            Self::InvalidSize => "texture size must be positive and fit the output buffers",
            Self::InvalidDepth => "relief depth must be finite and nonnegative",
        })
    }
}
impl std::error::Error for BakeError {}

struct RawSurface(Vec3, f32, f32, f32);

/// Unquantized material sample in the original signal ranges.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Surface {
    /// sRGB-encoded base colour, ready for an sRGB texture or preview.
    pub base_color: [f32; 3],
    /// Normalized relief field, with world amplitude in the catalog metadata.
    pub height: f32,
    pub roughness: f32,
    pub metallic: f32,
}

/// Evaluate one of the 24 material equations on the periodic unit square.
/// Supply a crop for the photographed microstructure response, or `None` for
/// the procedural surface alone (equivalent to a uniform reference texture).
pub fn sample(material: Material, uv: [f32; 2], patch: Option<&ConceptPatch>) -> Surface {
    let uv = Vec2::from_array(uv);
    let p = if uv.is_finite() {
        uv.fract_gl()
    } else {
        Vec2::ZERO
    };
    let fields = core::Local::new(p, patch);
    let RawSurface(pigment, height, roughness, metallic) = match material {
        Material::Marble => forms::marble(p, fields),
        Material::Hammer => forms::hammer(p, fields),
        Material::Oxide => forms::oxide(p, fields),
        Material::Tile => forms::tile(p, fields),
        Material::Plaster => forms::plaster(p, fields),
        Material::Cedar => forms::cedar(p, fields),
        Material::Brass => forms::brass(p, fields),
        Material::Celadon => forms::celadon(p, fields),
        Material::Glass => forms::glass(p, fields),
        Material::Walnut => forms::walnut(p, fields),
        Material::Basket => forms::basket(p, fields),
        Material::Linen => forms::linen(p, fields),
        Material::Terry => forms::terry(p, fields),
        Material::Basalt => forms::basalt(p, fields),
        Material::Wetrock => forms::wetrock(p, fields),
        Material::Moss => forms::moss(p, fields),
        Material::Leaf => forms::leaf(p, fields),
        Material::Fern => forms::fern(p, fields),
        Material::Cast => forms::cast(p, fields),
        Material::Slate => forms::slate(p, fields),
        Material::Terrazzo => forms::terrazzo(p, fields),
        Material::Pebbles => forms::pebbles(p, fields),
        Material::Steel => forms::steel(p, fields),
        Material::Water => forms::water(p, fields),
    };
    Surface {
        base_color: pigment.clamp(Vec3::splat(0.001), Vec3::ONE).to_array(),
        height: core::sat(height),
        roughness: roughness.clamp(0.028, 1.),
        metallic: core::sat(metallic),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch() -> ConceptPatch {
        let mut rgb = Vec::new();
        for y in 0..23u32 {
            for x in 0..31u32 {
                rgb.extend([
                    (x * 19 + y * 11) as u8,
                    (x * 7 + y * 37) as u8,
                    (x * 13 + y * 3) as u8,
                ]);
            }
        }
        ConceptPatch::from_rgb8(
            31,
            23,
            &rgb,
            Some(Crop {
                x: 4,
                y: 3,
                width: 24,
                height: 16,
            }),
        )
        .unwrap()
    }

    #[test]
    fn full_catalog_has_original_metadata_and_all_forms_are_periodic() {
        let patch = patch();
        for (i, info) in CATALOG.iter().enumerate() {
            assert_eq!(info.id, i as u8 + 1);
            assert_eq!(Material::by_id(info.id), Some(info.material));
            assert_eq!(Material::from_key(info.tag), Some(info.material));
            assert_eq!(Material::from_key(info.slug), Some(info.material));
            for uv in [[0.125, 0.375], [0.0625, 0.8125], [0.75, 0.25]] {
                for source in [None, Some(&patch)] {
                    let a = sample(info.material, uv, source);
                    let b = sample(info.material, [uv[0] + 1., uv[1] - 1.], source);
                    assert_eq!(a, b, "{} periodic sample", info.tag);
                    for v in a
                        .base_color
                        .into_iter()
                        .chain([a.height, a.roughness, a.metallic])
                    {
                        assert!((0.0..=1.0).contains(&v));
                    }
                    assert!(a.roughness >= 0.028);
                }
            }
        }
        assert!(Material::from_key("25").is_none());
        assert_eq!(Material::Hammer.info().depth, 0.01);
    }

    #[test]
    fn crop_response_is_bounded_periodic_and_affects_material() {
        let patch = patch();
        assert_eq!(
            patch.crop(),
            Crop {
                x: 4,
                y: 3,
                width: 24,
                height: 16
            }
        );
        let uv = [0.125, 0.625];
        let response = patch.response_at(uv);
        assert_eq!(response, patch.response_at([uv[0] - 1., uv[1] + 1.]));
        assert!(response.iter().all(|v| (-0.38..=0.38).contains(v)));
        assert!(response.iter().any(|v| v.abs() > 0.002));
        assert_ne!(
            sample(Material::Hammer, uv, None),
            sample(Material::Hammer, uv, Some(&patch))
        );
        let flat = ConceptPatch::from_rgb8(20, 20, &vec![93; 20 * 20 * 3], None).unwrap();
        assert!(flat.response_at(uv).iter().all(|v| v.abs() < 1e-6));
        assert!(ConceptPatch::from_rgb8(2, 2, &[0; 11], None).is_err());
        assert!(ConceptPatch::from_rgb8(
            2,
            2,
            &[0; 12],
            Some(Crop {
                x: 1,
                y: 1,
                width: 2,
                height: 1
            })
        )
        .is_err());
    }

    #[test]
    fn six_maps_have_original_channels_and_unit_normals() {
        let patch = patch();
        for material in Material::ALL {
            let maps = bake(material, 24, Some(&patch)).unwrap();
            assert_eq!(maps.size, 24);
            assert_eq!(maps.base_color.len(), 24 * 24 * 3);
            assert_eq!(maps.normal.len(), 24 * 24 * 3);
            assert_eq!(maps.height.len(), 24 * 24);
            assert_eq!(maps.metallic.len(), 24 * 24);
            assert_eq!(maps.roughness.len(), 24 * 24);
            assert_eq!(maps.ao.len(), 24 * 24);
            assert!(maps.height.iter().min() < maps.height.iter().max());
            for &normal in maps.normal.as_chunks::<3>().0 {
                let norm = Vec3::from_array(normal.map(|c| f32::from(c) / 65535. * 2. - 1.));
                assert!((norm.length_squared() - 1.).abs() < 0.00012);
                assert!(norm.z > 0.);
            }
            match material {
                Material::Hammer | Material::Brass | Material::Steel | Material::Oxide => {
                    assert!(maps.metallic.iter().any(|&v| v > 128))
                }
                _ => assert!(maps.metallic.iter().all(|&v| v == 0)),
            }
        }
    }

    #[test]
    fn flat_relief_has_no_occlusion_and_pixel_rows_match_samples() {
        let maps = bake_with_depth(Material::Tile, 17, None, 0.).unwrap();
        assert!(maps.ao.iter().all(|&a| a == 255));
        assert!(maps
            .normal
            .as_chunks::<3>()
            .0
            .iter()
            .all(|&n| n == [32768, 32768, 65535]));
        for y in [0, 8, 16] {
            for x in [0, 8, 16] {
                let index = y * 17 + x;
                let uv = [(x as f32 + 0.5) / 17., (16. - y as f32 + 0.5) / 17.];
                let expected = sample(Material::Tile, uv, None);
                assert_eq!(
                    maps.base_color.as_chunks::<3>().0[index],
                    expected
                        .base_color
                        .map(|v| (v * 255.).round_ties_even() as u8)
                );
                assert_eq!(
                    maps.height[index],
                    (expected.height * 65535.).round_ties_even() as u16
                );
            }
        }
        assert!(bake(Material::Tile, 0, None).is_err());
        assert!(bake_with_depth(Material::Tile, 1, None, -0.1).is_err());
        assert_eq!(maps, bake_with_depth(Material::Tile, 17, None, 0.).unwrap());
    }

    #[test]
    fn gpu_pack_has_three_contiguous_planes_and_explicit_eight_bit_quantization() {
        let maps = Maps {
            size: 1,
            base_color: vec![17, 94, 231],
            normal: vec![0, 32768, 65535],
            height: vec![32768],
            roughness: vec![33],
            metallic: vec![212],
            ao: vec![73],
        };
        let pack = maps.gpu_pack().unwrap();
        assert_eq!(pack.size, 1);
        assert_eq!(
            pack.bytes,
            [17, 94, 231, 128, 0, 128, 255, 255, 73, 33, 212, 255]
        );
        assert_eq!(pack.plane(0), Some(&pack.bytes[..4]));
        assert_eq!(pack.plane(1), Some(&pack.bytes[4..8]));
        assert_eq!(pack.plane(2), Some(&pack.bytes[8..12]));
        assert_eq!(pack.plane(3), None);
        assert!(Maps {
            height: vec![],
            ..maps
        }
        .gpu_pack()
        .is_err());
        let baked = bake(Material::Hammer, 11, None).unwrap();
        let pack = baked.gpu_pack().unwrap();
        assert_eq!(pack.bytes.len(), 11 * 11 * 4 * 3);
        for (&rgba, &rgb) in pack
            .plane(0)
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(baked.base_color.as_chunks::<3>().0)
        {
            assert_eq!(rgba[..3], rgb);
        }
        assert!(pack
            .plane(1)
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .chain(pack.plane(2).unwrap().as_chunks::<4>().0.iter())
            .all(|pixel| pixel[3] == 255));
    }

    #[cfg(feature = "bake")]
    #[test]
    fn png_writer_keeps_eight_and_sixteen_bit_channels() {
        let maps = bake(Material::Slate, 8, None).unwrap();
        let dir = std::env::temp_dir().join(format!("caldera-maps-test-{}", std::process::id()));
        maps.write_pngs(&dir).unwrap();
        for (name, kind) in [
            ("BaseColor", image::ColorType::Rgb8),
            ("Normal", image::ColorType::Rgb16),
            ("Height", image::ColorType::L16),
            ("Roughness", image::ColorType::L8),
            ("Metallic", image::ColorType::L8),
            ("AO", image::ColorType::L8),
        ] {
            let im = image::open(dir.join(format!("{name}.png"))).unwrap();
            assert_eq!((im.width(), im.height(), im.color()), (8, 8, kind));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
