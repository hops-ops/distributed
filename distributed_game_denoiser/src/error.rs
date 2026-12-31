//! Errors returned by the denoisers.

/// A denoiser input or configuration error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DenoiserError {
    /// [`crate::ShadowDenoiser::dispatch`] or [`crate::ReflectionDenoiser::dispatch`]
    /// ran before [`crate::ShadowDenoiser::configure`].
    #[error("call configure() before dispatch()")]
    NotConfigured,
    /// A texture's size does not match the configured working size.
    #[error("{name} is {got_width}x{got_height}, configured {width}x{height}")]
    SizeMismatch {
        /// Which input was the wrong size.
        name: &'static str,
        /// Texture width.
        got_width: u32,
        /// Texture height.
        got_height: u32,
        /// Configured width.
        width: u32,
        /// Configured height.
        height: u32,
    },
    /// Reflections need a roughness guide.
    #[error("guides.roughness is required for the reflection denoiser")]
    MissingRoughness,
    /// Working size must be at least 1×1.
    #[error("configure() needs a non-zero width and height")]
    EmptySize,
}
