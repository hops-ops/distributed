//! Bake compact, independently filtered material arrays for the default world.
//! The optional, full-size finishes use the original, unmodified Caldera maps.
use crate::textures;
use distributed_game_three::layers::Encoding;
use distributed_game_world::{botany::get_plant_map, caldera::bake};
use std::{fs, io, path::Path};

pub fn write(output: &Path) -> io::Result<()> {
    let mut colors = Vec::new();
    let mut relief = Vec::new();
    for (index, recipe) in textures::FINISHES.into_iter().enumerate() {
        let maps = bake(recipe, textures::STONE_SIDE, None).map_err(io::Error::other)?;
        textures::material_layer(index, &maps, false, &mut colors, &mut relief);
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
