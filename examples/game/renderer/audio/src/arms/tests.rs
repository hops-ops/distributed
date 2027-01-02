use super::*;

fn run(
    rate: u32,
    block: usize,
    slot: u32,
    pan: f32,
    distance: f32,
    wall: bool,
) -> (Vec<f32>, Vec<f32>) {
    let mut mixer = Mixer::new(rate, 1234);
    mixer.cue(Cue {
        id: 1,
        kind: slot,
        gain: 1.,
        pan,
        metres: distance,
        enclosure: 0.65,
        blocked: wall,
        rear: 0.,
    });
    let mut l = vec![0.; rate as usize];
    let mut r = l.clone();
    for (a, b) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
        mixer.render(a, b);
    }
    (l, r)
}
fn power(values: &[f32]) -> f32 {
    values.iter().map(|x| x * x).sum::<f32>() / values.len() as f32
}

#[test]
fn reports_have_transients_bodies_space_and_independent_timelines() {
    for rate in [44100, 48000, 96000] {
        let mut takes = Vec::new();
        for slot in [2, 3, 4, 5, 8, 9] {
            let (l, r) = run(rate, 128, slot, 0., 0., false);
            let pair = run(rate, 503, slot, 0., 0., false);
            assert!(l == pair.0 && r == pair.1);
            assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 0.99));
            let n = rate as usize / 100;
            let attack = power(&l[..n]);
            let body = power(&l[n..n * 6]);
            let tail = power(&l[n * 10..n * 35]);
            assert!(
                attack > 0.006 && body > 0.00015 && tail > 1e-7 && attack > tail * 4.,
                "rate {rate}, gun {slot}, powers {attack} {body} {tail}"
            );
            assert_ne!(l, r);
            assert!(takes.iter().all(|v| v != &l));
            takes.push(l);
        }
    }
}

#[test]
fn reports_keep_their_level_across_output_rates() {
    for slot in [2, 3, 4, 5, 8, 9] {
        let energy = |rate| {
            let (l, r) = run(rate, 128, slot, 0., 0., false);
            power(&l) + power(&r)
        };
        let reference = energy(48000);
        for rate in [44100, 96000, 192000] {
            // The noise changes with the clock. A fixed-width band
            // losing 3 dB each time the rate doubles is audible.
            let db = 10. * (energy(rate) / reference).log10();
            assert!(db.abs() < 1.5, "rate {rate}, gun {slot}, change {db} dB");
        }
    }
}

#[test]
fn manual_actions_hit_their_stops_in_sync_with_the_view_model() {
    use crate::action;
    for slot in [3, 5] {
        let stroke = action::manual(slot).unwrap();
        let [pull, back, push, home] = stroke.travel;
        assert!(pull < stroke.eject && stroke.eject < back && back < push);
        for rate in [44100, 48000, 96000] {
            let (near, _) = run(rate, 127, slot as u32, 0., 0., false);
            let (far, _) = run(rate, 127, slot as u32, 0., 13., false);
            let window = |s: &[f32], time: f32| {
                let at = (time * rate as f32).round() as usize;
                // First differences isolate the strike from the long low report.
                let samples = &s[at..at + rate as usize / 100];
                let edge = samples.windows(2).map(|p| p[1] - p[0]).collect::<Vec<_>>();
                power(&edge)
            };
            for t in [back, home]
                .into_iter()
                .chain((slot == 3).then_some(action::BOLT_LIFT[3]))
            {
                let transient = window(&near, t);
                assert!(
                    transient > 1e-6 && transient > window(&near, t - 0.015) * 1.6,
                    "slot {slot} at {t} ({rate} Hz): {transient}"
                );
                assert!(
                    transient > window(&far, t) * 3.,
                    "the action should fall away faster than the muzzle"
                );
            }
        }
    }
}

#[test]
fn only_the_landing_changes_on_different_surfaces() {
    let base = 4u32 | (1 << 8);
    let floor = |n: u32| run(48000, 128, base | (n << 14), 0., 0., false).1;
    let concrete = floor(0);
    let landing = 48000 / 2;
    let mut takes = vec![concrete];
    for material in 1..=4 {
        let take = floor(material);
        assert!(take[..landing] == takes[0][..landing]);
        assert!(takes.iter().all(|old| take[landing..] != old[landing..]));
        takes.push(take);
    }
    assert!(power(&takes[3][landing..]) < power(&takes[0][landing..]) * 0.5);
}

#[test]
fn shots_vary_in_a_burst_and_the_lance_breaks_up_with_heat() {
    let mut mixer = Mixer::new(48000, 1234);
    let mut attack = || {
        let mut l = [0.; 512];
        let mut r = l;
        mixer.cue(Cue {
            id: 1,
            kind: 4,
            gain: 1.,
            pan: 0.,
            metres: 0.,
            enclosure: 0.,
            blocked: false,
            rear: 0.,
        });
        mixer.render(&mut l, &mut r);
        // Compare the direct attacks with no previous shot leaking in.
        mixer.voices.clear();
        l
    };
    let first = attack();
    let next = attack();
    let high = |s: &[f32]| s.windows(2).map(|p| p[1] - p[0]).collect::<Vec<_>>();
    let a = high(&first);
    let b = high(&next);
    // Moving the start of a repeated noise sample would still correlate
    // strongly at short lags.
    for skip in 0..64 {
        let pairs = a.iter().zip(b.iter().skip(skip));
        let cross = pairs.map(|(a, b)| a * b).sum::<f32>() / a.len() as f32;
        assert!(cross.abs() < 0.5 * (power(&a) * power(&b)).sqrt());
    }
    let cold = run(48000, 128, 8, 0., 0., false).0;
    let hot = run(48000, 128, 8 | (15 << 10), 0., 0., false).0;
    let edge = |s: &[f32]| power(&high(&s[2400..4800]));
    assert!(edge(&hot) > edge(&cold) * 1.4);
}

#[test]
fn reports_have_direction_and_distance_and_cover_takes_the_top_off() {
    let (l, r) = run(48000, 128, 4, 0.8, 0., false);
    let (far, other) = run(48000, 128, 4, 0.8, 50., false);
    let (wall, _) = run(48000, 128, 4, 0.8, 0., true);
    let (muted, _) = run(48000, 128, 260, 0.8, 0., false);
    assert!(power(&r) > power(&l) * 4.);
    assert!(
        power(&l) + power(&r) > (power(&far) + power(&other)) * 6.
            && power(&l) > power(&muted) * 3.
    );
    let bright = |signal: &[f32]| {
        signal
            .windows(2)
            .map(|w| (w[1] - w[0]).powi(2))
            .sum::<f32>()
    };
    assert!(bright(&l) > bright(&wall) * 8.);
}

#[test]
fn effects_level_scales_even_the_first_transient_without_muting_the_environment() {
    for rate in [8_000, 44_100, 48_000, 96_000] {
        let render = |level, fade| {
            let mut bus = Mixer::new(rate, 123);
            // Change the level in silence, then again during a loud report.
            bus.listen(0., 0., level);
            bus.render(&mut [0.; 128], &mut [0.; 128]);
            bus.cue(Cue {
                id: 1,
                kind: 5,
                gain: 1.,
                pan: 0.,
                metres: 0.,
                enclosure: 0.4,
                blocked: false,
                rear: 0.,
            });
            let mut samples = Vec::new();
            for block in 0..8 {
                if fade && block == 1 {
                    bus.listen(0., 0., 0.);
                }
                let mut l = [0.125; 128];
                let mut r = [-0.125; 128];
                bus.render(&mut l, &mut r);
                samples.extend(l.into_iter().zip(r).map(|(l, r)| [l - 0.125, r + 0.125]));
            }
            samples
        };
        let full = render(1., false);
        assert!(full.iter().flatten().any(|x| x.abs() > 0.5));
        for level in [0., 0.01, 0.1, 0.5] {
            let quiet = render(level, false);
            for (f, q) in full.iter().flatten().zip(quiet.iter().flatten()) {
                assert!(
                    (f * level - q).abs() < 1e-6,
                    "rate {rate}, level {level}, {f} -> {q}"
                );
            }
        }
        let fade = render(1., true);
        assert_eq!(fade[..128], full[..128]);
        assert!(fade[128..144].iter().flatten().any(|x| x.abs() > 0.001));
        assert!(fade[128 + rate as usize / 125..]
            .iter()
            .flatten()
            .all(|x| *x == 0.));
    }
}

#[test]
fn overlapping_events_remain_bounded_and_release_all_voices() {
    let mut mixer = Mixer::new(44100, 1);
    for id in (1..=41).cycle().take(180) {
        mixer.cue(Cue {
            id,
            kind: 5,
            pan: 0.,
            gain: 1.5,
            metres: 0.,
            enclosure: 1.,
            blocked: false,
            rear: 0.,
        });
    }
    assert_eq!(mixer.voices.len(), VOICES);
    for _ in 0..1800 {
        let mut l = [0.; 128];
        let mut r = [0.; 128];
        mixer.render(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 0.99));
    }
    assert_eq!(mixer.tail, 0);
    assert!(mixer.voices.is_empty());
}

#[test]
fn the_range_ring_arrives_after_the_shot_and_the_hinge_follows_the_plate() {
    let play = |kind| {
        let mut mixer = Mixer::new(48000, 123);
        mixer.cue(Cue {
            id: 32,
            kind,
            gain: 1.,
            metres: 100.,
            pan: -0.37,
            enclosure: 0.11,
            blocked: false,
            rear: 0.,
        });
        let mut l = vec![0.; 48000];
        let mut r = vec![0.; 48000];
        for (l, r) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            mixer.render(l, r);
        }
        l
    };
    let ring = play(0);
    let down = play(2);
    let start = (48000.0_f32 * 100. / 343.).round() as usize;
    assert!(ring[..start].iter().all(|x| *x == 0.));
    assert!(power(&ring[start..start + 5000]) > 1e-5);
    assert_eq!(&ring[..start + 5000], &down[..start + 5000]);
    assert!(
        power(&down[start + 11520..start + 15500])
            > power(&ring[start + 11520..start + 15500]) * 3.
    );
}

#[test]
fn warden_warnings_carry_direction_without_disappearing_in_mono() {
    for rate in [8_000, 44_100, 48_000, 96_000, 192_000] {
        for kind in [0, 1] {
            for pan in [-1., -0.78, -0.56, -0.33, 0.33, 0.56, 0.78, 1.] {
                let mut bus = Mixer::new(rate, 0xc0ffee);
                bus.cue(Cue {
                    id: 31,
                    kind,
                    gain: 1.,
                    pan,
                    metres: 6.,
                    enclosure: 0.42,
                    blocked: false,
                    rear: 0.,
                });
                let mut l = vec![0.; rate as usize / 4];
                let mut r = l.clone();
                for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
                    bus.render(a, b);
                }
                let stereo = (power(&l) + power(&r)) * 0.5;
                let mono = l
                    .iter()
                    .zip(&r)
                    .map(|(a, b)| (a + b) * 0.5)
                    .collect::<Vec<_>>();
                assert!(
                    power(&mono) > 0.56 * stereo,
                    "{rate} Hz, kind {kind}, pan {pan}"
                );
                assert!((power(&r) - power(&l)) * pan.signum() > 0.25 * stereo);
            }
        }
    }
}

#[test]
fn the_far_ear_is_delayed_across_quantum_boundaries() {
    for rate in [8_000, 44_100, 48_000, 96_000, 192_000] {
        let (l, r) = run(rate, 128, 4, 1., 6., false);
        let first = |track: &[f32]| track.iter().position(|x| x.abs() > 1e-9).unwrap();
        let delay = (0.00060 * rate as f32).round() as usize;
        assert_eq!(first(&l), first(&r) + delay, "right at {rate}");
        let (left, right) = run(rate, 16, 4, -1., 6., false);
        assert_eq!(first(&right), first(&left) + delay, "left at {rate}");
        let (a, b) = run(rate, 13, 4, 1., 6., false);
        assert!(a == l && b == r, "delay changed with quantum at {rate}");
    }
}

#[test]
fn pet_steps_have_distinct_surfaces_and_follow_the_same_ears_as_the_player() {
    use crate::layout::paw::*;
    for rate in [8_000, 44_100, 48_000, 96_000] {
        let mut signatures = std::collections::HashSet::new();
        for animal in [DOG, CAT, GOAT] {
            for surface in [FIRM, LOOSE, SNOW, WADE, SHAKE] {
                let pan = if animal == CAT { -0.78 } else { 0.78 };
                let step = [16_777_214., -f32::from(animal + surface), 4., 1.2, pan];
                let take = |block, repeat| {
                    let mut mixer = Mixer::new(rate, 17);
                    mixer.footfalls(&step);
                    let mut left = vec![0.; rate as usize / 4];
                    let mut right = left.clone();
                    for (l, r) in left.chunks_mut(block).zip(right.chunks_mut(block)) {
                        mixer.render(l, r);
                        if repeat {
                            mixer.footfalls(&step);
                        }
                    }
                    assert!(mixer.voices.is_empty());
                    (left, right)
                };
                let (l, r) = take(128, false);
                let (a, b) = take(361, true);
                assert!(
                    l == a && r == b,
                    "repeat or quantum changed {animal} / {surface}"
                );
                let peak = l.iter().chain(&r).fold(0_f32, |v, x| v.max(x.abs()));
                assert!(
                    (0.001..0.25).contains(&peak),
                    "{rate} {animal} / {surface} peak {peak}"
                );
                assert!((power(&r) - power(&l)) * pan > 0.);
                assert!(signatures.insert(power(&l).to_bits()));
            }
        }
    }
}

#[test]
fn a_pet_cannot_replay_old_steps_or_steal_a_busy_voice() {
    use crate::layout::{paw::DOG, SLAM};
    let mut bus = Mixer::new(48_000, 22);
    let step = |id, material| [id, material, 4., 1.8, -0.4];
    let dog = -f32::from(DOG);
    for (id, code) in [
        (0., dog),
        (2., SLAM as f32),
        (4., -10.2),
        (6., -15.),
        (8., f32::NAN),
    ] {
        bus.footfalls(&step(id, code));
    }
    assert!(bus.voices.is_empty());
    let one = step(2., dog);
    let two = step(4., dog);
    bus.footfalls(&[one, two].concat());
    let count = bus.voices.len();
    assert!(count > 0);
    bus.footfalls(&[]);
    bus.footfalls(&[two, one].concat());
    assert_eq!(bus.voices.len(), count);
    for _ in 0..96 {
        bus.cue(Cue {
            id: 14,
            kind: 0,
            gain: 0.1,
            pan: 0.,
            metres: 1.,
            enclosure: 0.,
            blocked: false,
            rear: 0.,
        });
    }
    assert_eq!(bus.voices.len(), VOICES);
    let seed = bus.seed;
    bus.footfalls(&step(6., dog));
    assert_eq!(bus.seed, seed);
}

fn street_take(id: u32, kind: u32, metres: f32, pan: f32) -> Cue {
    Cue {
        id,
        kind,
        gain: 1.,
        pan,
        metres,
        enclosure: 0.25,
        blocked: false,
        rear: 0.,
    }
}

fn street_render(rate: u32, block: usize, seed: u32, cue: Cue) -> (Vec<f32>, Vec<f32>) {
    let mut mixer = Mixer::new(rate, seed);
    mixer.cue(cue);
    let mut l = vec![0.; rate as usize];
    let mut r = l.clone();
    for (a, b) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
        mixer.render(a, b);
    }
    assert!(mixer.voices.is_empty());
    assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 0.99));
    (l, r)
}

#[test]
fn street_contacts_and_effort_have_distinct_takes_and_clean_tails() {
    for rate in [8_000, 44_100, 48_000, 96_000, 192_000] {
        for id in 35..=41 {
            let take =
                |block, seed, kind| street_render(rate, block, seed, street_take(id, kind, 1., 0.));
            let (l, r) = take(128, 18, 2);
            let (other_l, other_r) = take(503, 18, 2);
            assert!(
                l == other_l && r == other_r,
                "cue {id} changed with render block"
            );
            let peak = l.iter().chain(&r).fold(0_f32, |peak, x| peak.max(x.abs()));
            assert!(peak > 0.005, "{rate} Hz, cue {id}, peak {peak}");
            let end = rate as usize * 9 / 10;
            assert!(
                power(&l[end..]) < power(&l) * 0.001,
                "{rate} Hz, cue {id} has a persistent tail"
            );
            assert!(l != take(128, 1234, 2).0, "cue {id} repeats its take");
            if id >= 40 {
                assert!(
                    l != take(128, 18, 3).0,
                    "cue {id} repeats its voice profile"
                );
            }
        }
    }
}

#[test]
fn a_punch_combination_varies_both_the_breath_and_the_contact() {
    let mut mixer = Mixer::new(48_000, 123);
    let mut previous = Vec::new();
    for _ in 0..8 {
        mixer.cue(street_take(40, 0, 0., 0.));
        mixer.cue(street_take(35, 0, 1., 0.));
        mixer.cue(street_take(41, 2, 1., 0.));
        mixer.cue(street_take(41, 3, 1., 0.));
        let clips: Vec<_> = mixer.voices.iter().map(|v| v.clip).collect();
        assert_eq!(clips.len(), 5);
        for (a, b) in clips.iter().zip(&previous) {
            assert_ne!(a.as_ptr(), *b, "successive strikes reused the same take");
        }
        previous = clips.iter().map(|c| c.as_ptr()).collect();
        mixer.voices.clear();
    }
}

#[test]
fn street_sources_follow_the_listener_and_sound_fainter_through_cover() {
    let rate = 48_000;
    let energy = |(l, r): &(Vec<f32>, Vec<f32>)| power(l) + power(r);
    let brightness = |(l, r): &(Vec<f32>, Vec<f32>)| {
        let edge = |signal: &[f32]| {
            signal
                .windows(2)
                .map(|w| (w[1] - w[0]).powi(2))
                .sum::<f32>()
        };
        (edge(l) + edge(r)) / (power(l) + power(r))
    };
    for id in 35..=41 {
        let cue = |metres, pan| street_take(id, 2, metres, pan);
        let render = |cue| street_render(rate, 128, 42, cue);
        for pan in [-0.8, 0.8] {
            let (l, r) = render(cue(2., pan));
            assert!((power(&r) - power(&l)) * pan > 0.25 * (power(&r) + power(&l)));
            // A world source cannot reach either ear before sound has travelled.
            let arrival = (rate as f32 * 2. / 343.).round() as usize;
            assert!(l[..arrival].iter().chain(&r[..arrival]).all(|x| *x == 0.));
        }
        let near = render(cue(2., 0.));
        let far = render(cue(16., 0.));
        let blocked = render(Cue {
            blocked: true,
            ..cue(2., 0.)
        });
        let rear = render(Cue {
            rear: 1.,
            ..cue(2., 0.)
        });
        assert!(
            energy(&near) > energy(&far) * 8.,
            "cue {id} carries too far"
        );
        assert!(
            energy(&near) > energy(&blocked),
            "cue {id} is louder behind a wall"
        );
        assert!(
            brightness(&near) > brightness(&blocked),
            "cue {id} loses no brightness behind cover"
        );
        assert!(
            brightness(&near) > brightness(&rear),
            "cue {id} loses no brightness behind the listener"
        );
    }
}

#[test]
fn street_pcm_slots_start_and_end_without_a_step() {
    for (bank, frames) in [
        (
            include_bytes!("../../clips/street-contacts.wav").as_slice(),
            3_456,
        ),
        (
            include_bytes!("../../clips/street-voices.wav").as_slice(),
            9_216,
        ),
    ] {
        // The mixer reads PCM directly, without a WAV decoder. A format
        // change or an untapered edit can cause a click at every contact.
        assert_eq!(&bank[..4], b"RIFF");
        assert_eq!(&bank[20..24], &[1, 0, 1, 0]); // PCM, mono
        assert_eq!(&bank[24..28], &24_000_u32.to_le_bytes());
        assert_eq!(&bank[34..36], &16_u16.to_le_bytes());
        assert_eq!(&bank[36..40], b"data");
        assert_eq!((bank.len() - 44) % (frames * 2), 0);
        for (i, slot) in bank[44..].chunks_exact(frames * 2).enumerate() {
            let pcm = slot
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&p| i16::from_le_bytes(p) as f32 / 32768.)
                .collect::<Vec<_>>();
            assert!(
                pcm[0].abs() < 0.001 && pcm[frames - 1].abs() < 0.001,
                "slot {i}"
            );
            let peak = pcm.iter().fold(0_f32, |peak, x| peak.max(x.abs()));
            assert!((0.01..0.98).contains(&peak), "slot {i}, peak {peak}");
            // The final millisecond should be close to silence even if
            // resampling skips its very last sample.
            let tail = pcm[frames - 24..]
                .iter()
                .fold(0_f32, |peak, x| peak.max(x.abs()));
            assert!(tail < 0.01, "slot {i}, tail {tail}");
        }
    }
}
