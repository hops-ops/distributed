//! Developer switch for the shared-API Fox guest. Off unless habitats
//! and `guest=fox` are both set, so the live game never loads the model.

/// Whether habitats should spawn the shared Fox guest.
#[must_use]
pub fn guest_fox_enabled(habitats: bool, guest: Option<&str>) -> bool {
    habitats && guest == Some("fox")
}

#[cfg(test)]
mod tests {
    use super::guest_fox_enabled;

    #[test]
    fn default_habitats_path_spawns_no_guest() {
        assert!(!guest_fox_enabled(true, None));
        assert!(!guest_fox_enabled(true, Some("")));
        assert!(!guest_fox_enabled(true, Some("1")));
        assert!(!guest_fox_enabled(false, Some("fox")));
    }

    #[test]
    fn guest_fox_requires_habitats_and_the_explicit_switch() {
        assert!(guest_fox_enabled(true, Some("fox")));
    }

    #[test]
    fn default_renderer_does_not_embed_or_spawn_the_fox() {
        let guest = include_str!("render/guest.rs");
        assert!(!guest.contains("FOX_GLB"));
        assert!(!guest.contains("include_bytes"));
        let render = include_str!("render.rs");
        assert!(render.contains("guest_fox_enabled"));
        assert!(!render.contains("FOX_GLB"));
    }
}
