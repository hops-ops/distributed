use super::*;

fn rms(samples: &[f32]) -> f64 {
    (samples.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
}
fn peak(samples: &[f32]) -> f32 {
    samples.iter().map(|x| x.abs()).fold(0., f32::max)
}
fn brightness(samples: &[f32]) -> f64 {
    samples
        .windows(2)
        .map(|q| f64::from(q[1] - q[0]).powi(2))
        .sum::<f64>()
        / samples
            .iter()
            .map(|&v| f64::from(v).powi(2))
            .sum::<f64>()
            .max(1e-12)
}
fn weather(
    state: WeatherAudio,
    rate: u32,
    seconds: usize,
    block: usize,
    flash: Option<[f32; 4]>,
) -> [Vec<f32>; 2] {
    let mut mixer = WeatherMixer::new(rate, 12, state);
    if let Some([arrival, distance, pan, strength]) = flash {
        mixer.strike(arrival, distance, pan, strength);
    }
    let mut l = vec![0.; rate as usize * seconds];
    let mut r = l.clone();
    for (l, r) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
        mixer.render(l, r);
    }
    [l, r]
}

#[test]
fn weather_source_pcm_fixture_and_block_independence() {
    // RMS from AllWeatherJS sound-dsp.js at revision documented in the port,
    // seed 12, Float32 controls, 24 kHz, three seconds, same strike.
    let state = WeatherAudio {
        rain: 0.84,
        wind: 0.82,
        storm: 0.73,
        shelter: 0.63,
        season: 2,
        ..Default::default()
    };
    let flash = Some([0.41, 187., -0.85, 0.93]);
    let first = weather(state, 24000, 3, 128, flash);
    assert_eq!(first, weather(state, 24000, 3, 257, flash));
    assert!((rms(&first[0]) - 0.1729762658).abs() < 1e-6);
    assert!((peak(&first[0]) - 0.845_898_4).abs() < 1e-6);
    assert_ne!(first[0], first[1]);
    assert_eq!(
        peak(&weather(WeatherAudio::default(), 24000, 1, 128, None)[0]),
        0.
    );
}

#[test]
fn weather_thunder_arrives_at_exact_sample_and_loses_treble() {
    let state = WeatherAudio::default();
    let first = (0.41_f64 * 24000.).round() as usize;
    let near = weather(state, 24000, 9, 128, Some([0.41, 187., -0.85, 0.93]));
    let far = weather(state, 24000, 3, 128, Some([0.41, 3700., -0.85, 0.93]));
    assert_eq!(near[0].iter().position(|&v| v != 0.), Some(first + 1));
    assert_eq!(far[0].iter().position(|&v| v != 0.), Some(first + 1));
    let a = &near[0][first..first + 24000];
    let b = &far[0][first..first + 24000];
    assert!(rms(a) > 1.5 * rms(&near[1][first..first + 24000]));
    assert!(rms(b) < 0.55 * rms(a) && brightness(b) < brightness(a));
    assert!(rms(&near[0][first + 48000..first + 72000]) > 0.025);
    assert_eq!(peak(&near[0][first + 192000..]), 0.);
}

#[test]
fn weather_gust_crosses_stereo_and_roof_softens_spray() {
    let mut mix = WeatherMixer::new(
        24000,
        91,
        WeatherAudio {
            gust: 1.,
            wind_pan: -1.,
            ..Default::default()
        },
    );
    let mut l = vec![0.; 48000];
    let mut r = l.clone();
    mix.render(&mut l, &mut r);
    assert!(rms(&l[12000..24000]) > 2.3 * rms(&r[12000..24000]));
    mix.update(WeatherAudio {
        gust: 1.,
        wind_pan: 1.,
        ..Default::default()
    });
    mix.render(&mut l, &mut r);
    assert!(rms(&r[24000..]) > 2.3 * rms(&l[24000..]));
    let open = weather(
        WeatherAudio {
            rain: 0.91,
            ..Default::default()
        },
        24000,
        3,
        128,
        None,
    );
    let roof = weather(
        WeatherAudio {
            rain: 0.91,
            shelter: 1.,
            ..Default::default()
        },
        24000,
        3,
        128,
        None,
    );
    assert!(brightness(&roof[0]) < 0.7 * brightness(&open[0]));
    let tones: Vec<_> = (0..4)
        .map(|season| {
            weather(
                WeatherAudio {
                    season,
                    wind: 0.7,
                    ..Default::default()
                },
                24000,
                3,
                128,
                None,
            )
        })
        .collect();
    assert!(brightness(&tones[0][0]) > brightness(&tones[1][0]));
    assert!(brightness(&tones[1][0]) > brightness(&tones[3][0]));
    assert!(brightness(&tones[2][0]) > 2. * brightness(&tones[3][0]));
}

#[test]
fn all_29_fire_profiles_match_source_rms() {
    // Direct numerical fixture from FireyJS acoustics.js, seed 22, 24 kHz,
    // 3 s, power .82 and wind .2 cast to f32, before spatial gain/limiting.
    let expected = [
        0.025239934,
        0.005330617,
        0.027753166,
        0.056851105,
        0.023719650,
        0.022470170,
        0.031274136,
        0.001211433,
        0.002201536,
        0.004008215,
        0.003661021,
        0.024545221,
        0.107649585,
        0.096163724,
        0.111096680,
        0.083538179,
        0.169819523,
        0.040999527,
        0.044210976,
        0.033049170,
        0.055520034,
        0.041197402,
        0.048882625,
        0.032649118,
        0.144665866,
        0.173186924,
        0.000355912,
        0.006345733,
        0.163756919,
    ];
    for (profile, want) in FireProfile::ALL.into_iter().zip(expected) {
        let mut fire = FireSynth::new(profile, 22, 24000, 0.82, 0.2);
        let mut l = vec![0.; 72000];
        let mut r = l.clone();
        fire.render(&mut l, &mut r, 0.82, 0.2, 1.);
        assert!(
            (rms(&l) - want).abs() < 1e-6,
            "{} got {} expected {want}",
            profile.name(),
            rms(&l)
        );
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        assert_ne!(l, r);
    }
}

#[test]
fn fire_streaming_has_block_invariant_modal_and_vent_history() {
    for profile in [FireProfile::Wood, FireProfile::Lava, FireProfile::Methalox] {
        let render = |block: usize| {
            let mut f = FireSynth::new(profile, 711, 24000, 1., 0.);
            let mut l = vec![0.; 10240];
            let mut r = l.clone();
            for (l, r) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
                f.render(l, r, 1., 0., 1.);
            }
            [l, r]
        };
        assert_eq!(render(10240), render(128));
    }
}

#[test]
fn fire_offline_spatial_controls_and_loop_are_bounded() {
    let options = FireSoundOptions {
        profile: FireProfile::Wood,
        seed: 77,
        duration: 1.,
        sample_rate: 24000,
        intensity: 0.8,
        ..Default::default()
    };
    let near = render_fire_sound(&options).unwrap();
    let far = render_fire_sound(&FireSoundOptions {
        distance: 80.,
        ..options.clone()
    })
    .unwrap();
    let panned = render_fire_sound(&FireSoundOptions {
        pan: -0.85,
        ..options.clone()
    })
    .unwrap();
    assert!(rms(&panned[0]) > 2.2 * rms(&panned[1]));
    assert!(rms(&far[0]) < 0.5 * rms(&near[0]));
    assert!(brightness(&far[0]) < brightness(&near[0]));
    assert!(peak(&near[0]) <= 0.94 && near[0][0] == 0. && near[1][23999] == 0.);
    let looping = render_fire_sound(&FireSoundOptions {
        seed: 4,
        duration: 2.,
        looping: true,
        ..options.clone()
    })
    .unwrap();
    assert_eq!(looping[0].len(), 48000 - 1920);
    assert!((looping[0][0] - looping[0][looping[0].len() - 1]).abs() < 0.07);
    assert_eq!(FireProfile::named("campfire"), Some(FireProfile::Wood));
    assert!(render_fire_sound(&FireSoundOptions {
        sample_rate: 7999,
        ..options.clone()
    })
    .is_err());
    for rate in [8000, 44100, 48000, 96000] {
        let sound = render_fire_sound(&FireSoundOptions {
            sample_rate: rate,
            duration: 0.8,
            ..options.clone()
        })
        .unwrap();
        assert_eq!(sound[0].len(), (rate as f64 * 0.8).ceil() as usize);
        assert!(peak(&sound[0]) <= 0.94);
    }
}

#[test]
fn all_fire_cues_work_and_scored_impacts_preserve_other_samples() {
    let opts = FireSoundOptions {
        profile: FireProfile::Forge,
        seed: 61,
        duration: 1.,
        sample_rate: 24000,
        intensity: 1.,
        ..Default::default()
    };
    let clean = render_fire_sound(&opts).unwrap();
    let struck = render_fire_sound(&FireSoundOptions {
        bursts: vec![
            FireBurst {
                time: 0.25,
                strength: 0.94,
                pan: None,
                cue: FireCue::Impact,
            },
            FireBurst {
                time: 0.25,
                strength: 0.92,
                pan: None,
                cue: FireCue::Impact,
            },
        ],
        ..opts.clone()
    })
    .unwrap();
    assert_eq!(clean[0][..6000], struck[0][..6000]);
    assert_eq!(clean[0][21400..], struck[0][21400..]);
    assert!(rms(&struck[0][6000..7120]) > 2. * rms(&clean[0][6000..7120]));
    assert!(peak(&struck[0]) <= 0.94);
    for cue in FireCue::ALL {
        let [l, r] = super::cues::burst(FireProfile::Forge, 319, 24000, 1., 10., -0.2, cue);
        assert!(rms(&l) > 1e-5, "{}", cue.name());
        assert!(peak(&l) <= 0.94 && peak(&r) <= 0.94);
        assert_eq!(l[0], 0.);
        assert_eq!(r[r.len() - 1], 0.);
    }
}

#[test]
fn mixed_weather_and_spatial_fire_fade_without_clipping_or_block_restarts() {
    let make = |block: usize| {
        let mut s = Soundscape::new(48000, 8);
        s.set_weather(WeatherAudio {
            rain: 1.,
            wind: 1.,
            storm: 1.,
            ..Default::default()
        });
        s.thunder(0.02, 20., -0.4, 1.);
        let sources: Vec<_> = (0..6)
            .map(|id| FireSource {
                id,
                profile: FireProfile::Wild,
                intensity: 1.,
                wind: 0.8,
                drive: 1.,
                distance: 3. + id as f32,
                pan: 0.6 - id as f32 * 0.2,
                gain: 1.,
            })
            .collect();
        s.set_fire_sources(&sources);
        let mut out = vec![0.; 48000];
        for part in out.chunks_mut(block * 2) {
            s.render_interleaved(part);
        }
        s.set_fire_sources(&[]);
        let mut tail = vec![0.; 96000];
        for part in tail.chunks_mut(block * 2) {
            s.render_interleaved(part);
        }
        out.extend(tail);
        out
    };
    let a = make(128);
    assert_eq!(a, make(257));
    assert!(a.iter().all(|x| x.is_finite()));
    assert!(peak(&a) <= 0.96);
}

#[test]
fn weather_overlapping_strikes_keep_headroom_at_common_rates() {
    let state = WeatherAudio {
        rain: 0.84,
        wind: 0.82,
        storm: 0.73,
        shelter: 0.63,
        season: 2,
        ..Default::default()
    };
    for rate in [8000, 44100, 48000, 96000] {
        let mut mix = WeatherMixer::new(rate, 12, state);
        for i in 0..8 {
            mix.strike(i as f32 * 0.031, 187., -0.85, 1.);
        }
        let mut l = vec![0.; rate as usize];
        let mut r = l.clone();
        mix.render(&mut l, &mut r);
        for channel in [&l, &r] {
            assert!(channel.iter().all(|x| x.is_finite()));
            assert!(peak(channel) <= 0.96 && peak(channel) > 0.25);
            assert!((channel.iter().sum::<f32>() / channel.len() as f32).abs() < 0.05);
        }
    }
}
