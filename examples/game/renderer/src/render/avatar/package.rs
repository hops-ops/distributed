//! The download is one Zstandard frame containing two complete GLBs.
//! The GLB header already describes the size of each model. A shared
//! frame allows the second model to reference common images in the first.
use super::super::{PitRenderer, Rc, Texture};
use super::{document, error, images, validate, Models};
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
    prepare_expanded_avatars(expand_avatar_bundle(bytes).await?).await
}

// The short-lived decompression worker reuses the already compiled module.
// It needs neither the renderer nor a second download of the Wasm binary.
#[wasm_bindgen(js_name=avatarModule)]
pub fn avatar_module() -> JsValue {
    wasm_bindgen::module()
}

#[wasm_bindgen(js_name=expandAvatarBundle)]
pub async fn expand_avatar_bundle(bytes: Vec<u8>) -> Result<Vec<u8>, JsValue> {
    expand(&bytes).await
}

#[wasm_bindgen(js_name=prepareExpandedAvatars)]
pub async fn prepare_expanded_avatars(data: Vec<u8>) -> Result<AvatarLibrary, JsValue> {
    if !(40..=64 * 1024 * 1024).contains(&data.len()) {
        return Err("invalid character bundle size".into());
    }
    let split = glb_length(&data)?;
    if !(20..=data.len() - 20).contains(&split) {
        return Err("invalid character boundary".into());
    }
    let (kael, lyra) = data.split_at(split);
    if glb_length(lyra)? != lyra.len() {
        return Err("unexpected character data length".into());
    }
    let (kael, a_bin) = document(kael)?;
    let (lyra, b_bin) = document(lyra)?;
    drop(data);
    // Match the two small image tables once, before creating bitmaps.
    // Borrow the encoded bytes from the BIN chunks until decoding ends.
    let mut maps = images(&kael, &a_bin)?;
    let cut = maps.len();
    maps.extend(images(&lyra, &b_bin)?);
    let textures = decode(maps).await?;
    let a = validate(import_animated_decoded(&kael, &[a_bin], &textures[..cut]).map_err(error)?)?;
    pause().await?;
    let b = validate(import_animated_decoded(&lyra, &[b_bin], &textures[cut..]).map_err(error)?)?;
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
    // Only the fallback on the page shares a thread with player input.
    let on_page = web_sys::window().is_some();
    let mut decoder = FrameDecoder::new();
    decoder.init(&mut bytes).map_err(error)?;
    while !decoder
        .decode_blocks(&mut bytes, BlockDecodingStrategy::UptoBlocks(20))
        .map_err(error)?
    {
        if decoder.can_collect() as u64 > length {
            return Err("oversize character bundle".into());
        }
        if on_page {
            pause().await?;
        }
    }
    if !bytes.is_empty() || decoder.can_collect() as u64 != length {
        return Err("incomplete character bundle".into());
    }
    decoder
        .collect()
        .ok_or_else(|| "missing character data".into())
}

async fn decode(maps: Vec<&[u8]>) -> Result<Vec<Texture>, JsValue> {
    let window = web_sys::window().ok_or("missing browser window")?;
    let options = ImageBitmapOptions::new();
    options.set_color_space_conversion(ColorSpaceConversion::None);
    options.set_premultiply_alpha(PremultiplyAlpha::None);
    let promises = Array::new();
    let mut unique = Vec::new();
    let mut indices = Vec::with_capacity(maps.len());
    for image in maps {
        // Sizes usually differ. Only equal-sized candidates need a byte
        // comparison, and no encoded image needs copying into a map key.
        if let Some(index) = unique.iter().position(|&seen| seen == image) {
            indices.push(index);
            continue;
        }
        indices.push(unique.len());
        unique.push(image);
        let blob = Blob::new_with_u8_array_sequence(&Array::of1(&Uint8Array::from(image)))?;
        let promise =
            window.create_image_bitmap_with_blob_and_image_bitmap_options(&blob, &options)?;
        promises.push(&promise);
    }
    let decoded = Array::from(&JsFuture::from(Promise::all(&promises)).await?);
    let mut textures = Vec::with_capacity(unique.len());
    for handle in decoded.iter() {
        let bitmap = handle.dyn_into::<ImageBitmap>()?;
        textures.push(Texture::from_bitmap(bitmap).map_err(error)?);
    }
    Ok(indices
        .into_iter()
        .map(|index| textures[index].clone())
        .collect())
}
