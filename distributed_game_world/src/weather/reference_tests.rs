//! Numerical regression checks against the original AllWeatherJS runtime.
//! The adjacent reference probe recreates every checked-in expected value.
use super::{
    air::{
        bake_daylight, direct_tint, layer_path, sky_radiance, solar_beam, sun_position, Profile,
        Ray, Tables,
    },
    forecast::{Conditions, Preset, Weather},
    storm::{Front, Lightning, Strike, Stroke},
};
use glam::{dvec2, DVec2};
use serde_json::Value;
use std::sync::OnceLock;

fn reference() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../../tests/references/weather-fixtures.json")).unwrap()
    })
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance * expected.abs().max(1.),
        "actual {actual:0.16e}, expected {expected:0.16e}, tolerance {tolerance}"
    );
}

fn values(actual: &[f64], expected: &Value, tolerance: f64) {
    let expected = expected.as_array().unwrap();
    assert_eq!(actual.len(), expected.len());
    for (a, b) in actual.iter().zip(expected) {
        close(*a, b.as_f64().unwrap(), tolerance);
    }
}

const EXACT: f64 = 1e-10;

#[test]
fn solar_geometry_beam_tint_and_local_air_match_original() {
    let solar = &reference()["solar"];
    for ((hour, day, latitude, north), expected) in [
        (17.4, 217., 39., 60.),
        (4.8, 20., -33., -12.),
        (12., 81., 0., 0.),
    ]
    .into_iter()
    .zip(solar["positions"].as_array().unwrap())
    {
        values(
            &sun_position(hour, day, latitude, north).to_array(),
            expected,
            EXACT,
        );
    }
    for (elevation, expected) in [0.043, 0.25, 0.7, -0.1]
        .into_iter()
        .zip(solar["tints"].as_array().unwrap())
    {
        values(&direct_tint(elevation).to_array(), expected, 2e-8);
    }
    for ((height, mu, steps), expected) in [
        (0.42, 0.04, 96),
        (0.014, -0.002, 64),
        (25., -0.025, 96),
        (1., -0.12, 64),
    ]
    .into_iter()
    .zip(solar["beam"].as_array().unwrap())
    {
        values(&solar_beam(height, mu, steps).to_array(), expected, EXACT);
    }
    let local = &reference()["localAir"];
    let air = Profile::new(157., 0.78, 0.21, 0.66, 0.12);
    close(air.base, local["profile"]["x"].as_f64().unwrap(), EXACT);
    for (actual, key) in air.extinction.to_array().into_iter().zip(["y", "z", "w"]) {
        close(actual, local["profile"][key].as_f64().unwrap(), EXACT);
    }
    for ((distance, a, b, base, height), expected) in [
        (1800., 42., 42., 157., 89.),
        (72., 10., 10.0000001, 4., 270.),
        (1600., -12., 245., 157., 89.),
        (1600., 245., -12., 157., 89.),
    ]
    .into_iter()
    .zip(local["paths"].as_array().unwrap())
    {
        close(
            layer_path(distance, a, b, base, height).unwrap(),
            expected.as_f64().unwrap(),
            EXACT,
        );
    }
    close(
        air.transmission(900., 18., 82.).unwrap(),
        local["transmission"].as_f64().unwrap(),
        EXACT,
    );
    assert!(layer_path(-1., 0., 1., 0., 89.).is_none());
    assert!(layer_path(1., 0., 1., 0., 0.).is_none());
}

#[test]
fn original_single_scattering_sampler_and_volume_match() {
    let legacy = &reference()["legacySky"];
    for ((view, sun, azimuth), expected) in [
        (0.5, 0.71, 0.1),
        (0.02, -0.07, 0.8),
        (0.19, 0.033, -0.3),
        (1., 0.22, 1.),
    ]
    .into_iter()
    .zip(legacy["radiance"].as_array().unwrap())
    {
        values(
            &sky_radiance(view, sun, azimuth).to_array(),
            expected,
            EXACT,
        );
    }
    let bytes = bake_daylight();
    assert_eq!(bytes.len() as u64, legacy["bytes"].as_u64().unwrap());
    for (index, expected) in [0, 1320, 7560, 37000, 87228, 115196]
        .into_iter()
        .zip(legacy["samples"].as_array().unwrap())
    {
        let sample = bytes[index..index + 4]
            .iter()
            .map(|&b| f64::from(b))
            .collect::<Vec<_>>();
        values(&sample, expected, 0.);
    }
    let hash = bytes.into_iter().fold(0xcbf29ce484222325_u64, |hash, b| {
        (hash ^ u64::from(b)).wrapping_mul(0x100000001b3)
    });
    assert_eq!(format!("{hash:x}"), legacy["fnv64"].as_str().unwrap());
}

#[test]
fn higher_order_atmospheric_transport_matches_original() {
    let atmosphere = &reference()["atmosphere"];
    let tables = Tables::bake();
    let rays = [
        (0.42, 0.38, 0.72, 0.31, Ray::default()),
        (0.42, 0.035, -0.075, 0.9, Ray::default()),
        (4.2, -0.32, 0.18, -0.21, Ray::default()),
        (
            1.1,
            0.21,
            0.62,
            0.67,
            Ray {
                steps: 32,
                distance: 12.5,
                multiple: false,
            },
        ),
    ];
    for ((height, view, sun, cosine, ray), expected) in rays
        .into_iter()
        .zip(atmosphere["radiance"].as_array().unwrap())
    {
        values(
            &tables.radiance(height, view, sun, cosine, ray).to_array(),
            expected,
            2e-7,
        );
    }
    for (sun, expected) in [0.72, 0.10, -0.068, -0.19]
        .into_iter()
        .zip(atmosphere["exposure"].as_array().unwrap())
    {
        close(tables.exposure(sun), expected.as_f64().unwrap(), 2e-6);
    }
}

fn preset_name(p: Preset) -> &'static str {
    [
        "clear", "fair", "cloudy", "fog", "drizzle", "rain", "storm", "snow",
    ][Preset::ALL.iter().position(|&x| x == p).unwrap()]
}

fn compare_weather(w: &Weather, expected: &Value) {
    assert_eq!(preset_name(w.preset), expected["preset"].as_str().unwrap());
    close(w.elapsed, expected["time"].as_f64().unwrap(), EXACT);
    close(w.clock.hour, expected["hour"].as_f64().unwrap(), EXACT);
    assert_eq!(u64::from(w.clock.day), expected["day"].as_u64().unwrap());
    let Conditions {
        clouds,
        speed,
        rain,
        fog,
        snow,
        storm,
    } = w.conditions;
    values(
        &[clouds, speed, rain, fog, snow, storm],
        &expected["conditions"],
        EXACT,
    );
    let d = w.deposits;
    values(
        &[d.wetness, d.leaf_water, d.fabric, d.snow_cover],
        &expected["deposits"],
        EXACT,
    );
    values(&w.flow.to_array(), &expected["flow"], EXACT);
    close(w.air_travel, expected["airTravel"].as_f64().unwrap(), EXACT);
    values(&w.wind().to_array(), &expected["wind"], EXACT);
    let light = w.clock.light(w.conditions);
    values(&light.sun.to_array(), &expected["sun"], EXACT);
    values(&light.moon.to_array(), &expected["moon"], EXACT);
    values(
        &[
            light.night,
            light.sunset,
            light.daylight,
            light.moonlight,
            light.sunlight,
            light.ambient,
        ],
        &expected["light"],
        EXACT,
    );
    values(&light.tint.to_array(), &expected["tint"], 2e-8);
    values(&light.horizon.to_array(), &expected["horizon"], EXACT);
}

#[test]
fn climate_transitions_deposits_and_solstice_clock_match_original() {
    let mut w = Weather::new(Preset::Clear, -41_i32 as u32);
    w.clock.hour = 23.98;
    w.clock.day = 365;
    w.clock.time_scale = 60.;
    w.flashes = false;
    let mut expected = reference()["weatherFrames"].as_array().unwrap().iter();
    for (preset, steps) in [
        (Preset::Storm, &[0.1, 0.6, 2.4][..]),
        (Preset::Snow, &[1.7, 5.25]),
        (Preset::Clear, &[8.2]),
    ] {
        w.set(preset, false);
        for &dt in steps {
            assert!(w.advance(dt, dvec2(71., -53.)));
            compare_weather(&w, expected.next().unwrap());
            assert_eq!(w.stroke.source.id, 0);
        }
    }
    assert!(expected.next().is_none());
    assert!(!w.advance(-1., DVec2::ZERO));
    assert!(!w.advance(1., DVec2::NAN));
}

#[test]
fn seeded_forecasts_and_crossed_forecast_windows_match_original() {
    let mut expected = reference()["forecasts"].as_array().unwrap().iter();
    for season in 0..4 {
        for hour in [5.4, 13.2, 22.] {
            let row = expected.next().unwrap().as_array().unwrap();
            for (preset, expected) in Preset::ALL.into_iter().zip(row) {
                let actual: String = (-31_i32..-15)
                    .map(|window| {
                        let next = preset.next(season, hour, 225, window as u32);
                        char::from(
                            b'0' + Preset::ALL.iter().position(|&p| p == next).unwrap() as u8,
                        )
                    })
                    .collect();
                assert_eq!(actual, expected.as_str().unwrap());
            }
        }
    }
    let mut w = Weather::new(Preset::Clear, 7);
    w.clock.hour = 17.2;
    w.clock.day = 180;
    w.flashes = false;
    assert!(w.forecast_every(Some(2.5)));
    for (dt, expected) in [2.5, 4.1, 8.3, 15.8]
        .into_iter()
        .zip(reference()["autoFrames"].as_array().unwrap())
    {
        assert!(w.advance(dt, DVec2::ZERO));
        compare_weather(&w, expected);
    }
}

fn optical(s: Stroke) -> [f64; 6] {
    [
        s.leader,
        s.return_stroke,
        s.impact,
        s.afterglow,
        s.bolt,
        s.charge,
    ]
}

fn compare_source(stroke: Stroke, expected: &Value) {
    if expected.is_null() {
        assert_eq!(stroke.source.id, 0);
        assert_eq!(optical(stroke), [0.; 6]);
    } else {
        values(&stroke.source.cloud.to_array(), &expected["cloud"], EXACT);
        values(&stroke.source.ground.to_array(), &expected["ground"], EXACT);
        values(&optical(stroke), &expected["optical"], EXACT);
    }
}

#[test]
fn descending_leader_and_both_return_patterns_match_original() {
    let ages = [
        -0.14, -0.08, -0.001, 0., 0.04, 0.15, 0.308, 0.38, 0.9, 2.3, 2.4,
    ];
    for (index, expected) in reference()["optical"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let strike = Strike {
            id: index as u32 + 1,
            strength: 0.83,
            ..Strike::default()
        };
        for (age, expected) in ages.into_iter().zip(expected.as_array().unwrap()) {
            values(&optical(strike.at(age)), expected, EXACT);
        }
    }
}

#[test]
fn random_strikes_are_seeded_and_world_anchored_through_listener_motion() {
    let mut lightning = Lightning::new(-41_i32 as u32);
    let observer = dvec2(72., -59.);
    let moved = dvec2(83., 42.);
    let expected = reference()["events"].as_array().unwrap();
    let mut time = 0.;
    let mut s = lightning.sample(time, 0.83, observer);
    while s.source.id == 0 && time < 10. {
        time += 0.02;
        s = lightning.sample(time, 0.83, observer);
    }
    let due = s.source.time;
    let compare = |s: Stroke, expected: &Value| {
        compare_source(s, expected);
        if !expected.is_null() {
            assert_eq!(u64::from(s.source.id), expected["id"].as_u64().unwrap());
            close(s.source.time, expected["time"].as_f64().unwrap(), EXACT);
            close(
                s.source.strength,
                expected["strength"].as_f64().unwrap(),
                EXACT,
            );
        }
    };
    compare(s, &expected[0]);
    close(
        s.source.audible_at(observer),
        due + s.source.ground.distance(observer) / 343.,
        EXACT,
    );
    for (age, expected) in [0.035, 0.167, 0.4, 1.7, 2.5]
        .into_iter()
        .zip(&expected[1..6])
    {
        time = due + age;
        s = lightning.sample(time, 0.83, moved);
        compare(s, expected);
    }
    while s.source.id == 0 && time < 40. {
        time += 0.04;
        s = lightning.sample(time, 0.83, moved);
    }
    compare(s, &expected[6]);
    compare(lightning.sample(time, 0., observer), &expected[7]);
    // A world created during a storm starts the same seeded schedule at t=0.
    let mut weather = Weather::new(Preset::Storm, -41_i32 as u32);
    weather.advance(due - 0.05, observer);
    close(weather.stroke.source.time, due, EXACT);
    assert_eq!(weather.charge(), 0.);
    assert!(weather.stroke.charge > 0.);
    weather.advance(0.08, observer);
    close(weather.charge(), weather.stroke.charge, EXACT);
    weather.flashes = false;
    weather.advance(0., observer);
    assert_eq!(weather.stroke.source.id, 0);
}

#[test]
fn travelling_front_meteorology_integrated_wind_and_strikes_match_original() {
    let front = Front::new(dvec2(230., -148.), 88., 2700., 217., -7_i32 as u32).unwrap();
    for (source, expected) in front
        .strikes
        .iter()
        .zip(reference()["frontEvents"].as_array().unwrap())
    {
        close(source.time, expected["time"].as_f64().unwrap(), EXACT);
        close(source.ground.x, expected["x"].as_f64().unwrap(), EXACT);
        close(source.ground.y, expected["z"].as_f64().unwrap(), EXACT);
        close(source.cloud.y, expected["y"].as_f64().unwrap(), EXACT);
    }
    for expected in reference()["frontFrames"].as_array().unwrap() {
        let time = expected["time"].as_f64().unwrap();
        let p = front.sample(time, dvec2(71., -53.));
        values(
            &[
                p.phase,
                p.weight,
                p.local,
                p.gust,
                p.speed,
                p.wind.x,
                p.wind.y,
                p.curtain,
                p.rain,
                p.spray,
                p.storm,
                p.clouds,
                p.fog,
                p.travel,
                p.covered_time,
            ],
            &expected["values"],
            EXACT,
        );
        compare_source(p.stroke, &expected["stroke"]);
        let moved = front.sample(time, dvec2(730., -530.));
        close(p.travel, moved.travel, EXACT);
        close(p.covered_time, moved.covered_time, EXACT);
    }
    assert!(Front::new(DVec2::ZERO, 7.99, 30., 0., 0).is_none());
    assert!(Front::new(DVec2::ZERO, 8., 29., 0., 0).is_none());
}
