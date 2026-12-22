//! Regional drainage and open-water exposure, independent of tile layout.

#[derive(Clone, Copy)]
pub struct WaterSample {
    pub depth: f32,
    pub sea: f32,
    pub flow: f32,
}

/// Supply a continuous unit noise field sampled at this site, keyed by
/// (channel, wavelength in metres). Depth is signed, in metres. The other
/// channels describe sea exposure and river current on a unit scale.
pub fn sample(n: impl Fn(u32, i32) -> f32) -> WaterSample {
    // A continental-scale water table, broken up by shoals and coastal inlets.
    let continental = 0.72 * n(234, 256) + 0.20 * n(235, 64) + 0.08 * n(236, 16);
    let sea = (0.34 - continental) * 3.0;
    // The narrow contour of this drainage field snakes across room boundaries.
    // Finer features split and reconnect the channel at its shallower edges.
    let drainage = 0.68 * n(204, 64) + 0.25 * n(205, 32) + 0.07 * n(206, 8);
    let river = (0.038 - (drainage - 0.5).abs()) * 4.8;
    // Water retained in smaller closed basins between the larger waterways.
    let basin = (0.31 - (0.72 * n(207, 16) + 0.28 * n(208, 8))) * 1.7;
    let depth = sea.max(river).max(basin);
    WaterSample {
        depth,
        sea: (sea * 4.0).clamp(0.0, 1.0),
        flow: (river * 5.0).clamp(0.0, 1.0),
    }
}
