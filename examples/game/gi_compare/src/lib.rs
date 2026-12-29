//! Isolated bounced-light comparison for [`distributed_game_three`].
//!
//! Host builds expose the room, camera path and mode names so they can be
//! unit-tested without a GPU. The wasm32 module mounts a WebGPU canvas that
//! switches baseline lighting, baked [`three_rs_wasm::light_probe_grid`],
//! and a screen-space GI pass derived from the three-rs-wasm gallery SSGI
//! demo. Solstice stays a labelled fallback: its GI volume voxelises that
//! renderer's own cluster buffers.
//!
//! [`distributed_game_three`]: https://github.com/hops-ops/distributed

#![cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]

pub mod path;
pub mod room;

/// `takahirox/three-rs-wasm` commit this experiment links, matching
/// `distributed_game_three`.
pub const THREE_RS_REV: &str = "e66d38c3fa8d4dfd39464ef38f2b98a950c52f1e";

/// Lighting modes the page can switch among on the shared scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GiMode {
    /// Hemisphere fill plus the strong point light. No bounced light.
    Baseline,
    /// three-rs-wasm `LightProbeGrid`, baked on the GPU.
    Probes,
    /// Screen-space GI after the same direct lighting as [`Self::Baseline`].
    Ssgi,
}

impl GiMode {
    /// Parse a page or query-string name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "baseline" => Some(Self::Baseline),
            "probes" => Some(Self::Probes),
            "ssgi" => Some(Self::Ssgi),
            _ => None,
        }
    }

    /// Query-string and HUD name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Probes => "probes",
            Self::Ssgi => "ssgi",
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod app;
#[cfg(target_arch = "wasm32")]
mod ssgi;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gi_mode_names_round_trip() {
        for mode in [GiMode::Baseline, GiMode::Probes, GiMode::Ssgi] {
            assert_eq!(GiMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(GiMode::parse("solstice"), None);
    }
}
