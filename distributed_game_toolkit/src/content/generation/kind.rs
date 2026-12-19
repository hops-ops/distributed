//! Pipeline kinds and the external workers that execute them.

use serde::{Deserialize, Serialize};

/// Photo-to-3D Modal worker (avatars and modular biome kits).
pub const WORKER_PHOTO_TO_3D: &str = "photo-to-3d-modal";
/// Voice and foley Modal worker.
pub const WORKER_VOICE_FORGE: &str = "voice-forge-modal";
/// World-chunk compiler.
pub const WORKER_WORLD_COMPILER: &str = "world-compiler";

/// What a generation job produces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PipelineKind {
    /// Player avatar mesh from a photo.
    #[default]
    Avatar3D,
    /// Modular biome kit from reference photos.
    BiomeKit3D,
    /// Voice lines and foley.
    VoiceAndFoley,
    /// Compiled world chunk.
    WorldChunkCompile,
}

impl PipelineKind {
    /// Parse a pipeline kind from its snake_case or type name.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim() {
            "avatar_3d" | "Avatar3D" | "avatar3d" => Ok(Self::Avatar3D),
            "biome_kit_3d" | "BiomeKit3D" | "biomekit3d" => Ok(Self::BiomeKit3D),
            "voice_and_foley" | "VoiceAndFoley" | "voiceandfoley" => Ok(Self::VoiceAndFoley),
            "world_chunk_compile" | "WorldChunkCompile" | "worldchunkcompile" => {
                Ok(Self::WorldChunkCompile)
            }
            other => Err(format!("unknown pipeline_kind `{other}`")),
        }
    }

    /// Stable snake_case name stored on the aggregate.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Avatar3D => "avatar_3d",
            Self::BiomeKit3D => "biome_kit_3d",
            Self::VoiceAndFoley => "voice_and_foley",
            Self::WorldChunkCompile => "world_chunk_compile",
        }
    }

    /// External worker that executes this pipeline.
    pub fn worker(self) -> &'static str {
        match self {
            Self::Avatar3D | Self::BiomeKit3D => WORKER_PHOTO_TO_3D,
            Self::VoiceAndFoley => WORKER_VOICE_FORGE,
            Self::WorldChunkCompile => WORKER_WORLD_COMPILER,
        }
    }

    /// UGC and avatar output opens a [`crate::ContentReview`] before release.
    pub fn requires_moderation(self) -> bool {
        !matches!(self, Self::WorldChunkCompile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pipeline_kind_maps_to_its_worker() {
        let cases = [
            (PipelineKind::Avatar3D, WORKER_PHOTO_TO_3D, true),
            (PipelineKind::BiomeKit3D, WORKER_PHOTO_TO_3D, true),
            (PipelineKind::VoiceAndFoley, WORKER_VOICE_FORGE, true),
            (
                PipelineKind::WorldChunkCompile,
                WORKER_WORLD_COMPILER,
                false,
            ),
        ];
        for (kind, worker, moderation) in cases {
            assert_eq!(kind.worker(), worker, "{}", kind.as_str());
            assert_eq!(kind.requires_moderation(), moderation, "{}", kind.as_str());
            assert_eq!(PipelineKind::parse(kind.as_str()).unwrap(), kind);
        }
    }
}
