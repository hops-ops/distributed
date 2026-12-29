//! Optional shared-API Fox for developers. The live habitats path never
//! fetches or compiles `fox.glb`; `guest=fox` loads it at runtime.
use super::*;
use distributed_game_three::gpu::Character;
use distributed_game_three::FOX_METRE_SCALE;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

const FOX_URL: &str = "/characters/fox.glb";

pub(super) struct Guest {
    fox: Character,
    elapsed: f64,
}

impl Guest {
    pub async fn spawn(gpu: &mut GpuApp, parent: Object3D) -> Result<Self, String> {
        let bytes = fetch_fox().await?;
        let mut fox = gpu
            .spawn_character(
                parent,
                &bytes,
                distributed_game_three::gpu::Pose {
                    position: distributed_game_three::Vec3::ZERO,
                    scale: distributed_game_three::Vec3::new(
                        FOX_METRE_SCALE,
                        FOX_METRE_SCALE,
                        FOX_METRE_SCALE,
                    ),
                    yaw: 0.0,
                },
                true,
            )
            .map_err(|e| e.to_string())?;
        fox.play("Walk").map_err(|e| e.to_string())?;
        if shadows_disabled() {
            gpu.disable_shadows().map_err(|e| e.to_string())?;
        }
        Ok(Self { fox, elapsed: 0.0 })
    }

    pub fn tick(
        &mut self,
        gpu: &mut GpuApp,
        follow: Vector3,
        dt: f64,
        reduced: bool,
    ) -> Result<(), String> {
        let step = if reduced { 0.0 } else { dt.max(0.0) };
        self.elapsed += step;
        {
            let node = gpu
                .scene_mut()
                .get_mut(self.fox.root())
                .map_err(|e| e.to_string())?;
            node.position = Vector3::new(follow.x + 2.4, follow.y, follow.z + 1.6);
            node.quaternion = Quaternion::from_rotation_y(self.elapsed * 0.35);
        }
        let cycle = (self.elapsed * 0.35).sin() * 0.5 + 0.5;
        self.fox
            .crossfade("Walk", "Run", cycle)
            .map_err(|e| e.to_string())?;
        self.fox.update(gpu, step).map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn shadows_disabled() -> bool {
    web_sys::window()
        .and_then(|window| window.location().search().ok())
        .is_some_and(|search| search.contains("shadows=0"))
}

async fn fetch_fox() -> Result<Vec<u8>, String> {
    let window = web_sys::window().ok_or("missing browser window")?;
    let response = JsFuture::from(window.fetch_with_str(FOX_URL))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let response: web_sys::Response = response
        .dyn_into()
        .map_err(|_| "fox response".to_string())?;
    if !response.ok() {
        return Err(format!("fox.glb HTTP {}", response.status()));
    }
    let buffer = JsFuture::from(response.array_buffer().map_err(|e| format!("{e:?}"))?)
        .await
        .map_err(|e| format!("{e:?}"))?;
    Ok(js_sys::Uint8Array::new(&buffer).to_vec())
}
