//! Bake compact, independently filtered material arrays for the default world.
//! The optional, full-size finishes use the original, unmodified Caldera maps.
use crate::textures;
use distributed_game_three::layers::Encoding;
use distributed_game_world::{botany::get_plant_map, caldera::bake};
use std::{fs, io, path::Path};

fn linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb(value: f32) -> u8 {
    let c = if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1. / 2.4) - 0.055
    };
    (c * 255.).round() as u8
}

fn luminance([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn write(output: &Path) -> io::Result<()> {
    let mut colors = Vec::new();
    let mut relief = Vec::new();
    for (index, recipe) in textures::FINISHES.into_iter().enumerate() {
        let maps = bake(recipe, textures::STONE_SIDE, None).map_err(io::Error::other)?;
        let pigment = maps.base_color.as_chunks::<3>().0;
        // Preserve the regional palette under different albedos. Caldera's
        // basalt and cedar are far darker than limestone. Match the mean
        // luminance, leaving the local detail and chromatic variation intact.
        let mean = pigment
            .iter()
            .map(|p| luminance(p.map(linear)))
            .sum::<f32>()
            / pigment.len() as f32;
        let tint = if index < 4 { 0.47 } else { 0.29 };
        let quantize = |v: u16| ((u32::from(v) + 128) / 257) as u8;
        for (i, color) in pigment.iter().enumerate() {
            let rgb = color.map(linear);
            let value = luminance(rgb);
            colors.extend(rgb.map(|c| srgb((value + (c - value) * tint) * 0.35 / mean.max(0.003))));
            colors.push(quantize(maps.height[i]));
            // The normal's upper hemisphere reconstructs Z in the shader.
            // Metalness comes from the explicit surface tag in this palette.
            relief.extend([
                quantize(maps.normal[i * 3]),
                quantize(maps.normal[i * 3 + 1]),
                maps.roughness[i],
                maps.ao[i],
            ]);
        }
    }
    let mut organs = Vec::new();
    for (i, (id, name)) in textures::ORGANS.iter().enumerate() {
        assert_eq!(*id as usize, i, "texture layer and generator must agree");
        let map = get_plant_map(name, textures::ORGAN_SIDE as u16, 0x71819 ^ i as u32)
            .ok_or_else(|| io::Error::other(format!("unknown plant map {name}")))?;
        organs.extend(map.rgba);
    }
    for (name, layout, data) in [
        ("albedo.rgba", textures::finishes(Encoding::Srgb), colors),
        ("relief.rgba", textures::finishes(Encoding::Linear), relief),
        ("organs.rgba", textures::plants(), organs),
    ] {
        fs::write(
            output.join(name),
            layout.bake(data).map_err(io::Error::other)?,
        )?;
    }
    Ok(())
}
