//! Surface contacts for the local ground companion. These short layers
//! go through the field mixer's distance, two ears and room returns.
use super::{
    Paint,
    Timbre::{Band, Pcm},
};
use crate::layout::paw;

// Original dry contacts, each 128 ms at 24 kHz. Preserve the leading
// edge, then blend the tail down before the next slot. In order: three
// padded steps and three clops, then two of each surface and two swishes.
const CLIPS: &[u8] = include_bytes!("../../../clips/footfalls.wav");
const SLOT: usize = 3072 * 2;

impl Paint<'_> {
    fn contact(&mut self, start: usize, count: usize, delay: f32, gain: f32) {
        let index = start + self.mix.seed as usize % count;
        let at = 44 + index * SLOT;
        let clip = &CLIPS[at..at + SLOT];
        self.voice(delay, Pcm(clip), 1., 1., gain, 0., 0., 0., 0., 0.46);
    }

    pub(in crate::arms) fn paw(&mut self, animal: u8, surface: u8) {
        let (weight, pitch): (f32, f32) = match animal {
            paw::CAT => (0.48, 1.21),
            paw::GOAT => (0.95, 1.06),
            _ => (1., 1.),
        };
        self.pitch *= pitch * (1. + self.drift(0.078));
        self.level *= (if surface == paw::SHAKE {
            weight.sqrt()
        } else {
            weight
        }) * (1. + self.drift(0.13));
        if surface == paw::SHAKE {
            // Ears slap at the reversal. The head sheds droplets
            // and the tag occasionally strikes the buckle.
            let lag = 0.037 + self.drift(0.012);
            self.thud(0., 770., 0.38, 0.168);
            self.knock(lag * 0.47, 540., 0.74, 0.22, 0.128);
            self.contact(12, 2, 0., 0.214);
            self.voice(0.002, Band, 2430., 0.62, 0.151, lag, 0.014, 0.174, 0., 0.38);
            if self.drift(1.) > -0.26 {
                self.tone(lag, 2310., 2301., 0.026, 0.168);
                self.knock(lag, 3540., 3.2, 0.119, 0.065);
            }
            return;
        }

        let heel = 0.009 + self.drift(0.005);
        self.thud(0., 458., 0.234, 0.13);
        let firm = surface == paw::FIRM;
        if animal == paw::GOAT {
            let level = if firm { 1. } else { 0.52 };
            self.contact(3, 3, 0., 0.176 * level);
            self.knock(0., 1420., 2.3, 0.23 * level, 0.068);
            self.tone(0., 746., 677., 0.028 * level, 0.043);
            self.knock(heel, 2170., 2.9, 0.28 * level, 0.042);
        } else {
            self.contact(0, 3, 0., if firm { 0.109 } else { 0.071 });
            // Miso keeps her claws sheathed.
            if animal == paw::DOG && firm {
                self.knock(0., 2790., 3.4, 0.24, 0.042);
                self.tone(0., 1490., 1410., 0.016, 0.032);
                self.knock(heel, 2410., 2.3, 0.151, 0.034);
            }
        }
        match surface {
            paw::LOOSE => {
                self.contact(6, 2, heel, 0.098);
                self.voice(heel, Band, 1720., 0.7, 0.066, 0.013, 0., 0.148, 0., 0.2);
            }
            paw::SNOW => {
                self.contact(8, 2, heel, 0.134);
                self.voice(0., Band, 1110., 1.2, 0.127, 0.026, 0., 0.179, 0., 0.19);
            }
            paw::WADE => {
                self.contact(10, 2, 0., 0.119);
                self.contact(12, 2, heel, 0.115);
                let bubble = 564. + self.drift(211.);
                self.tone(0.03 + heel, bubble, bubble * 2.2, 0.022, 0.057);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contact_bank_has_fourteen_separate_mono_attacks_with_quiet_edges() {
        assert_eq!(&CLIPS[8..16], b"WAVEfmt ");
        assert_eq!(&CLIPS[20..24], &[1, 0, 1, 0]);
        assert_eq!(&CLIPS[24..28], &24000u32.to_le_bytes());
        assert_eq!(&CLIPS[34..40], &[16, 0, b'd', b'a', b't', b'a']);
        assert_eq!(CLIPS.len(), 44 + 14 * SLOT);
        for slot in CLIPS[44..].as_chunks::<SLOT>().0 {
            assert_eq!(&slot[..2], &[0; 2]);
            assert!(slot.iter().any(|v| *v != 0));
            assert_eq!(&slot[SLOT - 2..], &[0; 2]);
        }
    }
}
