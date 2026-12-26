//! The download is one Zstandard frame containing two complete GLBs.
//! The GLB header already describes the size of each model. A shared
//! frame allows the second model to reference common images in the first.
use super::super::{HashMap, PitRenderer, Rc, Texture};
use super::{document, error, images, validate, AnimatedGltf, Models};
use distributed_game_three::three_rs_wasm::gltf::import_animated_decoded;
use js_sys::{Array, Promise, Uint8Array};
use ruzstd::{BlockDecodingStrategy, FrameDecoder};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, ColorSpaceConversion, ImageBitmap, ImageBitmapOptions, PremultiplyAlpha};

/// Device-independent data can be kept when a renderer is replaced. No
/// borrowed renderer crosses an await, including on a device loss.
#[wasm_bindgen]
pub struct AvatarLibrary(Rc<Models>);

#[wasm_bindgen]
impl AvatarLibrary {
    pub fn install(&self, view: &PitRenderer) {
        view.install_avatars(self.0.clone());
    }
}

#[wasm_bindgen(js_name=prepareAvatars)]
pub async fn prepare_avatars(bytes: Vec<u8>) -> Result<AvatarLibrary, JsValue> {
    let data = expand(&bytes).await?;
    drop(bytes);
    let split = glb_length(&data)?;
    if !(20..=data.len() - 20).contains(&split) {
        return Err("invalid character boundary".into());
    }
    let (kael, lyra) = data.split_at(split);
    if glb_length(lyra)? != lyra.len() {
        return Err("unexpected character data length".into());
    }
    let mut cache = HashMap::new();
    let a = decode(kael, &mut cache).await?;
    pause().await?;
    let b = decode(lyra, &mut cache).await?;
    Ok(AvatarLibrary(Rc::new(Models([a, b], Default::default()))))
}

fn glb_length(data: &[u8]) -> Result<usize, JsValue> {
    let header = data.first_chunk::<12>().ok_or("incomplete GLB header")?;
    if &header[..8] != b"glTF\x02\0\0\0" {
        return Err("expected a glTF 2.0 character".into());
    }
    Ok(u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize)
}

async fn pause() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("missing browser window")?;
    let promise = Promise::new(&mut |resolve, reject| {
        if let Err(error) =
            window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0)
        {
            let _ = reject.call1(&JsValue::UNDEFINED, &error);
        }
    });
    JsFuture::from(promise).await?;
    Ok(())
}

async fn expand(mut bytes: &[u8]) -> Result<Vec<u8>, JsValue> {
    let (frame, _) = ruzstd::frame::read_frame_header(bytes).map_err(error)?;
    let length = frame.header.frame_content_size();
    if !(40..=64 * 1024 * 1024).contains(&length)
        || frame.header.window_size().map_err(error)? > length
    {
        return Err("invalid character bundle size".into());
    }
    // Work in short slices so a player can still move while a cold cache
    // fills. Check the announced and actual sizes before parsing either GLB.
    let mut decoder = FrameDecoder::new();
    decoder.init(&mut bytes).map_err(error)?;
    while !decoder
        .decode_blocks(&mut bytes, BlockDecodingStrategy::UptoBlocks(20))
        .map_err(error)?
    {
        if decoder.can_collect() as u64 > length {
            return Err("oversize character bundle".into());
        }
        pause().await?;
    }
    if !bytes.is_empty() || decoder.can_collect() as u64 != length {
        return Err("incomplete character bundle".into());
    }
    decoder
        .collect()
        .ok_or_else(|| "missing character data".into())
}

async fn decode(
    bytes: &[u8],
    cache: &mut HashMap<Vec<u8>, Texture>,
) -> Result<AnimatedGltf, JsValue> {
    let (asset, bin) = document(bytes)?;
    let window = web_sys::window().ok_or("missing browser window")?;
    let options = ImageBitmapOptions::new();
    options.set_color_space_conversion(ColorSpaceConversion::None);
    options.set_premultiply_alpha(PremultiplyAlpha::None);
    let promises = Array::new();
    let mut pending = Vec::new();
    let maps = images(&asset, &bin)?;
    for &image in &maps {
        if cache.contains_key(image) || pending.contains(&image) {
            continue;
        }
        let blob = Blob::new_with_u8_array_sequence(&Array::of1(&Uint8Array::from(image)))?;
        let promise =
            window.create_image_bitmap_with_blob_and_image_bitmap_options(&blob, &options)?;
        promises.push(&promise);
        pending.push(image);
    }
    let decoded = Array::from(&JsFuture::from(Promise::all(&promises)).await?);
    for (image, handle) in pending.into_iter().zip(decoded.iter()) {
        let bitmap = handle.dyn_into::<ImageBitmap>()?;
        cache.insert(image.to_vec(), Texture::from_bitmap(bitmap).map_err(error)?);
    }
    let textures = maps
        .into_iter()
        .map(|data| cache.get(data).cloned().ok_or("missing texture"))
        .collect::<Result<Vec<_>, _>>()?;
    let model = import_animated_decoded(&asset, &[bin], &textures).map_err(error)?;
    Ok(validate(model)?)
}
