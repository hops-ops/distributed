//! Light and air at the observer in the WebGPU world.
use distributed_game_world::weather::forecast::Light;
use glam::{dvec3, DVec3};
use std::f64::consts::TAU;

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// The replicated year starts at the vernal equinox, day 81 in the
/// astronomical clock. Keep the fractional part even at the year boundary.
pub fn date(year: f32) -> f64 {
    1. + (80. + 365. * f64::from(year)).rem_euclid(365.)
}

/// Same optical column as solar_transmission in panorama.wgsl. The disk is an
/// emitter, but the eye white-balances the things it illuminates at midday.
/// Separate red attenuation from chromaticity for the shared solar uniform.
pub fn transmitted(mut light: Light, height: f64) -> Light {
    let up = light.sun.y;
    let red = 1. - smooth(0.37, 0.56, up);
    let mass = (0.25 + 0.83 * red) * (-height.max(0.) / 9000.).exp()
        / (up.max(0.) + 0.08 + 0.095 * (1. - smooth(0., 0.27, up)));
    let path = (mass - 0.25 / 1.08).max(0.);
    light.tint = dvec3(1., (-0.262 * path).exp(), (-0.804 * path).exp());
    light.sunlight *= (-0.196 * mass).exp() * smooth(0., 0.016, up);
    // Only one shadow map serves the two sources. Let the sun fade out
    // completely before the moon starts projecting in the other direction.
    light.moonlight *= smooth(0., 0.052, -up) * smooth(0., 0.016, light.moon.y);
    light
}

/// Keep shadow projection and the visible source aligned, including long
/// shadows at the horizon. Only a source below the horizon needs a fallback.
pub fn key(light: Light) -> DVec3 {
    if light.sun.y > 0. {
        light.sun
    } else if light.moon.y > 0. {
        light.moon
    } else {
        // Neither source is visible. Keep a valid basis for both shadow
        // cameras, which use world Y as their up vector.
        dvec3(light.sun.x, 0.12, light.sun.z).normalize()
    }
}

/// A broad prevailing current for authored weather. The bands move with the
/// season. Absolute east/south metres keep the bearing continuous when the
/// renderer shifts its origin. Live fronts supply their own air velocity.
pub fn prevailing([east, south]: [f64; 2], season: f32) -> f64 {
    let phase = f64::from(season) * TAU;
    let belt = south + 260. * phase.sin();
    249. + 20. * (TAU * (belt + 0.28 * east) / 3600.).sin()
        + 11. * (TAU * (east - 0.4 * south) / 5200. + phase).cos()
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game_world::weather::forecast::{Clock, Preset};

    fn sky(day: u32, hour: f64, weather: Preset) -> Light {
        let clock = Clock {
            day,
            hour,
            north: 60.,
            ..Clock::default()
        };
        transmitted(clock.light(weather.conditions()), 0.)
    }

    #[test]
    fn the_sun_moves_continuously_across_calendar_days_and_years() {
        let clock = Clock::default();
        let sun = |year| clock.light_on(Preset::Clear.conditions(), date(year)).sun;
        assert_eq!(date(0.), 81.);
        assert_eq!(sun(0.), sun(1.));
        assert!(sun(0.25).y > sun(0.75).y);
        let step = 1. / (8. * distributed_game_world::ecology::PERIOD * 30.) as f32;
        for year in [1. / 365., 285. / 365., 1.] {
            let shift = sun(year).distance(sun(year - step));
            assert!(shift > 0. && shift < 0.0001);
        }
    }

    #[test]
    fn neither_source_casts_a_hard_shadow_at_the_handoff() {
        let mut light = sky(81, 0., Preset::Clear);
        light.moonlight = 1.;
        light.moon = dvec3(0., 0.6, 0.8);
        light.sunlight = 1.;
        for up in [-0.0001, 0., 0.0001] {
            light.sun = dvec3(1., up, 0.).normalize();
            let at = transmitted(light, 0.);
            assert!(at.sunlight + at.moonlight < 0.001);
        }
        light.sun = dvec3(1., -0.06, 0.).normalize();
        assert_eq!(transmitted(light, 0.).moonlight, 1.);
    }

    #[test]
    fn a_low_sun_and_its_shadows_share_a_bearing_and_elevation() {
        let low = sky(81, 6.55, Preset::Clear);
        let noon = sky(81, 12., Preset::Clear);
        assert!((0.05..0.15).contains(&low.sun.y));
        assert_eq!(key(low), low.sun);
        assert!(low.sunlight > 0. && low.sunlight < noon.sunlight);
        assert!(low.tint.x > low.tint.y && low.tint.y > low.tint.z);
        assert!(noon.tint.z > 0.93);
        assert!(sky(81, 12., Preset::Rain).sunlight < noon.sunlight);
        let night = sky(81, 0., Preset::Clear);
        assert_eq!(night.sunlight, 0.);
        assert_eq!(key(night), night.moon);
    }

    #[test]
    fn seasons_change_day_length_and_air_survives_a_room_handoff() {
        let summer = sky(172, 5.5, Preset::Clear);
        let winter = sky(355, 5.5, Preset::Clear);
        assert!(summer.sunlight > 0. && winter.sunlight == 0.);
        let span = f64::from(game_sim::mobpit::ROOM_SIZE);
        let before = prevailing([span / 2. - 0.01, -145.], 0.25);
        let after = prevailing([span - span / 2. + 0.01, -145.], 0.25);
        assert!((before - after).abs() < 0.001);
        assert!((before - prevailing([span / 2., -145.], 0.75)).abs() > 5.);
        assert!((prevailing([0.; 2], 1.) - prevailing([0.; 2], 0.)).abs() < 1e-9);
    }
}
