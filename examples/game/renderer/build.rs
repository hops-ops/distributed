//! Generate the atmosphere on the build machine, never during WebGPU startup.
mod bake_layers;
mod mineral;
#[path = "src/textures.rs"]
mod textures;
use std::{env, fs, io, path::PathBuf};
fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=bake_layers.rs");
    println!("cargo:rerun-if-changed=src/textures.rs");
    println!("cargo:rerun-if-changed=../../../distributed_game_world/src/botany/mesh.rs");
    println!("cargo:rerun-if-changed=../../../distributed_game_world/src/weather/air.rs");
    println!("cargo:rerun-if-changed=../../../distributed_game_world/src/caldera");
    println!("cargo:rerun-if-changed=../../../distributed_game_world/src/weather/clouds.rs");
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        let target = PathBuf::from(
            env::var_os("OUT_DIR")
                .ok_or_else(|| io::Error::other("missing cargo output directory"))?,
        );
        println!("cargo:rerun-if-changed=mineral.rs");
        fs::write(target.join("mineral.rgba"), mineral::bake())?;
        let tables = distributed_game_world::weather::air::Tables::bake();
        fs::write(target.join("sky.rgba"), tables.daylight())?;
        bake_layers::write(&target)?;
        // Only water column and bulk cover are needed for distant clouds.
        // Box-filter the 512² map, keeping cloud shape at a quarter the bytes.
        use distributed_game_world::weather::clouds::{CloudNoise, CoverageMap};
        let cover = CoverageMap::new();
        let mut atlas = Vec::with_capacity(256 * 256 * 2);
        for y in 0..256 {
            for x in 0..256 {
                for channel in [0, 3] {
                    let sample = |dx: usize, dy: usize| {
                        u16::from(cover.data[4 * ((y * 2 + dy) * 512 + x * 2 + dx) + channel])
                    };
                    atlas.push(
                        ((sample(0, 0) + sample(0, 1) + sample(1, 0) + sample(1, 1) + 2) / 4) as u8,
                    );
                }
            }
        }
        fs::write(target.join("cover.rg"), atlas)?;
        let noise = CloudNoise::new(48).expect("bounded 48³ cloud atlas");
        fs::write(target.join("cumulus.rg"), noise.data())?;
    }
    Ok(())
}
