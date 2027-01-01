//! What is in front of the steps: a fence of pickets around a small yard, its
//! gate open, and slabs from there to the door.
use super::*;
use crate::masonry::Form;
use Material::Iron;

/// The fence stands this far from the edge of the lot, and ends as far from the
/// house.
const LINE: i16 = 60;
/// Undersides of its two rails.
const RAILS: [i16; 2] = [GROUND + 170, GROUND + 640];
/// Voxels of a picket: the last one is its point.
const PICKET: [i16; 3] = [70, 19, 13 * 70];
const POINT: Form = Form::Point(12. / 13.);
/// From the middle of one to that of the next.
const APART: i16 = 126;
/// The middle of rails and posts, behind the faces of the pickets.
const MIDDLE: i16 = PICKET[1] + TWO / 2;

impl House {
    /// Where the fence is open, in front of the door.
    fn gate(&self) -> [i16; 2] {
        let [from, to] = self.door().along;
        [FROM[0] + from - 70, FROM[0] + to + 70]
    }

    /// Hedges to both sides of the steps hide the concrete, and end below the
    /// windows (m).
    pub fn hedges(&self) -> Vec<[[f32; 2]; 2]> {
        const Y: f32 = 3.1;
        let [from, to] = self.door().along.map(|a| 1e-3 * f32::from(a));
        let long = 1e-3 * f32::from(self.long);
        let mut all = vec![
            [[0.45, Y], [from - 1.02, Y]],
            [[to + 1.12, Y], [long - 0.34, Y]],
        ];
        // One goes around a room in front.
        if let Some([[x, y], [to, _]]) = self.room_ahead() {
            all[0][0][0] = to + 0.5;
            all.push([[x + 0.35, y - 0.48], [to - 0.35, y - 0.48]]);
        }
        if self.hedged {
            self.seen(all)
        } else {
            Vec::new()
        }
    }

    /// The house itself, its steps, and the slabs up to them (m).
    pub fn covers(&self) -> Vec<[[f32; 2]; 2]> {
        let [from, to] = self.door().along.map(|a| 1e-3 * f32::from(a));
        let mut all = vec![
            [[0., 3.53], self.size()],
            [[from - 0.72, 2.43], [to + 0.72, 3.53]],
            [[from - 0.22, 0.], [to + 0.22, 2.43]],
        ];
        all.extend(
            self.room_ahead()
                .map(|[[x, y], [to, far]]| [[x - 0.05, y - 0.05], [to + 0.05, far]]),
        );
        self.seen(all)
    }

    /// Outer faces of the studs of a room in front of it (m).
    fn room_ahead(&self) -> Option<[[f32; 2]; 2]> {
        let [from, to] = self.ell()?.map(|a| FROM[0] + a);
        Some([[from, FROM[1] - ell::DEEP], [to, FROM[1]]].map(|p| p.map(|v| 1e-3 * f32::from(v))))
    }

    /// Lines or areas on its lot as they are if it is mirrored.
    fn seen(&self, mut all: Vec<[[f32; 2]; 2]>) -> Vec<[[f32; 2]; 2]> {
        if self.mirrored {
            for [from, to] in &mut all {
                (from[0], to[0]) = (self.size()[0] - to[0], self.size()[0] - from[0]);
            }
        }
        all
    }
}

/// One on the level of the footings, with a cap of two boards.
fn post(wall: &Wall, a: i16, wide: i16) -> [Seat; 3] {
    let top = GROUND + 780 + 2 * wide;
    [(0, 0, top), (15, top, 22), (-15, top + 22, 22)].map(|(over, z, tall)| {
        let size = wide + 2 * over;
        let at = [a - over, MIDDLE - size / 2, z];
        wall.seat(at, [size, size, tall], Pine).paint(WHITE)
    })
}

/// Pickets on two rails, on the lattice of their side.
fn panel([from, to]: [i16; 2]) -> impl Iterator<Item = Seat> {
    let rail = move |z| Seat::new([from, PICKET[1], z], [to - from, TWO, FOUR], Pine);
    let count = (to - from + APART / 2) / APART;
    let pickets = carpentry::parts([from, to], count).map(|[a, long]| {
        let at = [a + (long - PICKET[0]) / 2, 0, GROUND + 50];
        Seat::of(at, PICKET, [1, 1, 13], Pine).form(POINT)
    });
    let all = RAILS.into_iter().map(rail).chain(pickets);
    all.map(|seat| seat.paint(WHITE))
}

/// The fence from one corner of the house to the other: its posts, and what is
/// nailed to them on lattices of its own.
pub fn fence(house: &House, front: &Wall) -> (Vec<Seat>, Vec<(Frame, Vec<Seat>)>) {
    let gate = house.gate();
    let wide = front.long + 2 * front.corner[0];
    let deep = front.corner[1] - THIN - TRIM - 2 * LINE;
    let line = &Wall::new([0, LINE], 0, wide, FOUR);
    let right = &Wall::new([wide, LINE], 1, deep, FOUR);
    let left = &Wall::new([0, LINE + deep], 3, deep, FOUR);
    let mut posts = Vec::new();
    for (wall, a, wide) in [
        (line, 0, FOUR),
        (line, wide - FOUR, FOUR),
        (line, gate[0] - SIX, SIX),
        (line, gate[1], SIX),
        (right, deep - FOUR, FOUR),
        (left, 0, FOUR),
    ] {
        posts.extend(post(wall, a, wide));
    }
    // Between those there are more. The sides begin behind the corner.
    let corner = MIDDLE + FOUR / 2 + 1;
    let mut side = |wall: &Wall, spans: &[[i16; 2]]| {
        let mut panels = Vec::new();
        for &[from, to] in spans {
            let count = (to - from) / 1900 + 1;
            for [a, long] in carpentry::parts([from, to + FOUR], count) {
                let end = a + long - FOUR;
                panels.extend(panel([a, end]));
                if end < to {
                    posts.extend(post(wall, end, FOUR));
                }
            }
        }
        (wall.frame(), panels)
    };
    let mut out = vec![
        side(line, &[[FOUR, gate[0] - SIX], [gate[1] + SIX, wide - FOUR]]),
        side(right, &[[corner, deep - FOUR]]),
        side(left, &[[FOUR, deep - corner]]),
    ];
    // The gate hangs behind its post on two straps, and is not quite open.
    const STRAP: i16 = 16;
    let straps = RAILS.map(|z| {
        let size = [STRAP, TWO, 60];
        Seat::new([-STRAP, PICKET[1], z + 15], size, Iron).paint(CLEAN)
    });
    let hinge = [gate[0] - 10, LINE + MIDDLE + SIX / 2 + STRAP - 2];
    let open = Frame {
        turn: about(2, 1.45),
        ..Wall::new(hinge, 0, 0, FOUR).frame()
    };
    let leaf = panel([0, gate[1] - gate[0] - 20]).chain(straps);
    out.push((open, leaf.collect()));
    (posts, out)
}

/// Slabs up to the steps. The first ones hold the posts of the gate, which pulls
/// at them.
pub fn path(house: &House, front: &Wall) -> Vec<Seat> {
    let [from, to] = house.gate();
    let end = front.corner[1] + house.face(front) - porch::REACH;
    let area = [[from, 0], [to, end]];
    let slabs = cladding::sheets(area, [(to - from) / 2, 430], 0, &[]);
    let flat = |[lo, hi]: Sheet| {
        let size = [hi[0] - lo[0], hi[1] - lo[1] - 8, GROUND + 15];
        Seat::new([lo[0], lo[1], 0], size, Concrete)
    };
    slabs.into_iter().map(flat).collect()
}
