//! The download is one Zstandard frame encoding two complete GLBs.
//! The GLB header already describes the size of each model. A shared
//! frame allows the second model to reference common images in the first.
use super::super::{PitRenderer, Rc, Texture};
use super::{bundle::glb_length, document, error, images, validate, Features, Model, Models};
use distributed_game_three::three_rs_wasm::gltf::import_animated_decoded;
use js_sys::{Array, Promise, Uint8Array};
use ruzstd::{BlockDecodingStrategy, FrameDecoder};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, ColorSpaceConversion, ImageBitmap, ImageBitmapOptions, PremultiplyAlpha};

/// Room for two models that each carry a 4096² photograph. The bundler
/// (`vesper/bundle.mjs`) holds the same limit.
const LARGEST: u64 = 128 * 1024 * 1024;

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

#[wasm_bindgen(js_name=expandAvatarBundle)]
pub async fn expand_avatar_bundle(bytes: Vec<u8>) -> Result<Vec<u8>, JsValue> {
    expand(&bytes).await
}

#[wasm_bindgen(js_name=prepareExpandedAvatars)]
pub async fn prepare_expanded_avatars(mut data: Vec<u8>) -> Result<AvatarLibrary, JsValue> {
    if !(40..=LARGEST).contains(&(data.len() as u64)) {
        return Err("invalid character bundle size".into());
    }
    let split = glb_length(&data)?;
    if !(20..=data.len() - 20).contains(&split) {
        return Err("invalid character boundary".into());
    }
    let kael = document(&data, 0..split)?;
    let lyra = document(&data, split..data.len())?;
    // Match the two small image tables once, before creating bitmaps.
    // Borrow the encoded bytes from the BIN chunks until decoding ends.
    let mut maps = images(&kael, &data)?;
    let cut = maps.len();
    maps.extend(images(&lyra, &data)?);
    let textures = decode(maps).await?;
    // Consume the tail first. Reuse that half of the allocation for the
    // other model's converted geometry before growing Wasm memory.
    let b = validate(
        import_animated_decoded(&lyra, std::slice::from_ref(&data), &textures[cut..])
            .map_err(error)?,
        Model::Lyra,
        Features::new(&lyra)?,
    )?;
    drop(lyra);
    data.truncate(split);
    data.shrink_to_fit();
    if web_sys::window().is_some() {
        pause().await?;
    }
    let a = validate(
        import_animated_decoded(&kael, &[data], &textures[..cut]).map_err(error)?,
        Model::Kael,
        Features::new(&kael)?,
    )?;
    Ok(AvatarLibrary(Rc::new(Models([a, b]))))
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
    if !(40..=LARGEST).contains(&length) || frame.header.window_size().map_err(error)? > length {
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
    let mut pair = decoder.collect().ok_or("missing character data")?;
    drop(decoder);
    let mut unpack = super::bundle::Unpack::default();
    while !unpack.step(&mut pair)? {
        if on_page {
            pause().await?;
        }
    }
    Ok(pair)
}

async fn decode(maps: Vec<&[u8]>) -> Result<Vec<Texture>, JsValue> {
    // The replay worker can use the same compressed wardrobe and browser
    // bitmap decoder as the live game, without fetching the two raw GLBs.
    let window = web_sys::window();
    let worker = js_sys::global()
        .dyn_into::<web_sys::WorkerGlobalScope>()
        .ok();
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
        let promise = if let Some(window) = &window {
            window.create_image_bitmap_with_blob_and_image_bitmap_options(&blob, &options)?
        } else {
            worker
                .as_ref()
                .ok_or("missing bitmap decoder")?
                .create_image_bitmap_with_blob_and_image_bitmap_options(&blob, &options)?
        };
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

#[wasm_bindgen]
impl AvatarLibrary {
    /// A private two-actor scene, independent of any live room.
    #[wasm_bindgen(js_name = openMat)]
    pub async fn open_mat(
        &self,
        canvas: web_sys::HtmlCanvasElement,
        motions: Vec<u8>,
        software: bool,
    ) -> Result<super::super::sparring::OpenMat, JsValue> {
        super::super::sparring::OpenMat::mount(canvas, &self.0, motions, software).await
    }
}
