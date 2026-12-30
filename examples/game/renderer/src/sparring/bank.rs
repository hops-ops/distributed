//! This bank belongs to the optional sparring page. Never link it into
//! regular gameplay. Validate the complete layout once before any sampling.
use crate::motion_bank::{Frame, SIZE};

#[derive(Clone, Copy)]
pub(super) enum Take {
    Boxing,
    Uppercut,
    Cover,
    Clinch,
    Knee,
    Shoulder,
    Reap,
    Shot,
    Bridge,
    Slam,
    PushKick,
    Sprawl,
    BodyShot,
    Hip,
    Ground,
    Stand,
}

const LENGTHS: [usize; 16] = [
    111, 63, 55, 151, 83, 137, 137, 131, 155, 197, 77, 65, 85, 137, 91, 38,
];

pub struct Bank {
    bytes: Vec<u8>,
    start: [usize; LENGTHS.len()],
}

impl Bank {
    pub fn parse(bytes: Vec<u8>) -> Result<Self, &'static str> {
        let mut start = [0; LENGTHS.len()];
        let header = 8 + 8 * LENGTHS.len();
        if bytes.len() < header
            || bytes[0..4] != *b"MAT1"
            || bytes[4..8] != (LENGTHS.len() as u32).to_le_bytes()
        {
            return Err("Unexpected mat motion header");
        }
        // The packer keeps a NUL-terminated credit between the index and
        // first frame, so the source travels with a detached bank.
        let notice = bytes[header..]
            .split(|&byte| byte == 0)
            .next()
            .filter(|slice| !slice.is_empty() && slice.len() < bytes.len() - header)
            .ok_or("Missing mat credits")?;
        let mut next = header + notice.len() + 1;
        for (i, chunk) in bytes[8..header].as_chunks::<8>().0.iter().enumerate() {
            let offset = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as usize;
            let count = u16::from_le_bytes([chunk[4], chunk[5]]) as usize;
            let roles = u16::from_le_bytes([chunk[6], chunk[7]]) as usize;
            if next != offset
                || offset > bytes.len()
                || count != LENGTHS[i]
                || roles
                    != if (Take::Clinch as usize..Take::Stand as usize).contains(&i) {
                        2
                    } else {
                        1
                    }
            {
                return Err("Malformed mat motion index");
            }
            start[i] = offset;
            let size = SIZE * count * roles;
            if size > bytes.len() - offset {
                return Err("Truncated mat motion");
            }
            next = offset + size;
        }
        if next != bytes.len() {
            return Err("Unexpected mat motion length");
        }
        for frame in bytes[start[0]..].as_chunks::<SIZE>().0 {
            for q in frame[6..].as_chunks::<8>().0 {
                let norm = q
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|v| {
                        let x = f64::from(i16::from_le_bytes(*v)) / 32767.;
                        x * x
                    })
                    .sum::<f64>();
                if (norm - 1.).abs() > 0.001 {
                    return Err("Invalid mat rotation");
                }
            }
        }
        Ok(Self { bytes, start })
    }

    pub(super) fn sample(&self, take: Take, second: bool, phase: f64) -> Frame {
        let index = take as usize;
        let count = LENGTHS[index];
        let base = self.start[index] + usize::from(second) * SIZE * count;
        let read = |i: usize| {
            let at = base + i * SIZE;
            Frame::decode(&self.bytes[at..at + SIZE])
        };
        let point = phase.clamp(0., 1.) * (count - 1) as f64;
        let mut pose = read(point as usize);
        if point.fract() > 0. {
            pose.blend(&read(point as usize + 1), point.fract());
        }
        pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MAT: &[u8] = include_bytes!("../../vesper/motion/sparring/poses.bin");

    #[test]
    fn validates_the_bank_before_access_including_untrusted_lengths() {
        let bank = Bank::parse(MAT.to_vec()).unwrap();
        for len in [0, 7, 40, 100, MAT.len() - 1] {
            assert!(Bank::parse(MAT[..len].to_vec()).is_err());
        }
        let mut bytes = MAT.to_vec();
        bytes[bank.start[0] - 1] = 1;
        assert!(Bank::parse(bytes).is_err());
        let mut bytes = MAT.to_vec();
        bytes[8..12].fill(255);
        assert!(Bank::parse(bytes).is_err());
        let mut bytes = MAT.to_vec();
        bytes[bank.start[1] + 6..bank.start[1] + 14].fill(0);
        assert!(Bank::parse(bytes).is_err());
    }
}
