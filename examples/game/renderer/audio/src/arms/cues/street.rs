//! Street contacts and nonverbal effort. Close, dry mono samples let
//! the shared listener, walls and early reflections place each sound.
use super::{Paint, Timbre::Pcm};

// PCM16 at 24 kHz. Each slot includes its own attack and a tapered tail.
const CONTACTS: &[u8; 44 + 24 * SHORT] = include_bytes!("../../../clips/street-contacts.wav");
const VOICES: &[u8; 44 + 14 * LONG] = include_bytes!("../../../clips/street-voices.wav");
const SHORT: usize = 144 * 48;
const LONG: usize = 384 * 48;

fn slot(bank: &'static [u8], width: usize, i: usize) -> &'static [u8] {
    let start = 44 + i * width;
    &bank[start..start + width]
}

impl Paint<'_> {
    // Each group remembers its last take. A jab and a cross are close
    // enough together that the same breath twice sounds like a stutter.
    fn different_take(&mut self, group: usize, count: usize) -> usize {
        let last = &mut self.mix.street_takes[group];
        let previous = usize::from(*last);
        let choice = self.mix.seed as usize % (count - usize::from(previous < count));
        let index = choice + usize::from(choice >= previous);
        *last = index as u8;
        index
    }

    fn texture(&mut self, first: usize, count: usize, after: f32, gain: f32) {
        let i = first + self.different_take(first, count);
        let take = slot(CONTACTS, SHORT, i);
        self.voice(after, Pcm(take), 1., 1., gain, 0., 0., 0., 0., 0.47);
    }

    pub(super) fn street(&mut self, id: u32, kind: u32) {
        // Vary the surface and force independently. Avoid adding a
        // synthetic bass note or a hit marker to every touch.
        match id {
            35 => {
                // Cheek, with a little skin slap on a committed strike.
                self.pitch *= [1.05, 1., 0.94][kind.min(2) as usize];
                self.texture(0, 5, 0.003, 0.57);
                self.texture(5, 3, 0., [0.34, 0.45, 0.53][kind.min(2) as usize]);
            }
            36 => {
                // Cloth over ribs. The fabric keeps moving after the blow.
                self.texture(8, 4, 0., 0.83);
                self.texture(19, 5, 0.009, 0.19);
            }
            37 => {
                self.texture(12, 4, 0., 0.59);
                self.texture(19, 5, 0.012, 0.11);
            }
            38 => {
                self.texture(19, 5, 0., 0.39);
                if kind != 0 {
                    self.texture(19, 5, 0.069, 0.22);
                }
            }
            39 => {
                // The torso reaches the ground, then a limb and the shirt.
                self.texture(16, 3, 0., 0.96);
                let delay = 0.048 + self.drift(0.015);
                self.texture(8, 4, delay, 0.38);
                self.texture(19, 5, delay + 0.018, 0.19);
            }
            40 | 41 => {
                // Low bit selects the rig's voice, second bit the effort.
                // Keep a small, consistent register difference per actor.
                let profile = (kind & 1) as usize;
                let force = kind & 2 != 0;
                let (index, delay, gain) = if id == 40 {
                    let base = profile * 4 + 2 * usize::from(force);
                    (base + self.different_take(24 + base, 2), 0., 0.24)
                } else {
                    let base = 8 + profile * 3;
                    // A hard hit favours the strongest take. Let a second
                    // hit catch a shorter breath before the full wince.
                    let last = &mut self.mix.street_takes[24 + base];
                    let take = if force {
                        *last = if *last == 2 { 1 } else { 2 };
                        usize::from(*last)
                    } else {
                        self.different_take(24 + base, 2)
                    };
                    (base + take, 0.034 + self.drift(0.012), 0.35)
                };
                self.pitch *= 0.958 + ((kind >> 2) & 7) as f32 * 0.012;
                self.voice(
                    delay,
                    Pcm(slot(VOICES, LONG, index)),
                    1.,
                    1.,
                    gain,
                    0.,
                    0.,
                    0.,
                    0.,
                    0.38,
                );
            }
            _ => {}
        }
    }
}
