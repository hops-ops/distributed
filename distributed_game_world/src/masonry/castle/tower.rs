//! Round towers: rings of big stones, each of which goes through the wall. The
//! wall walk leads through their upper rooms, and those have floors of oak.
use super::{
    curtain::{Round, FLAT, GAP},
    *,
};

/// How much thinner the ring is above the ledge that carries the floor.
const REST: i16 = 130;
/// About how long a stone is outside.
const ABOUT: f32 = 1050.;
/// How far the battlements reach out, on corbels.
pub(super) const OUT: i16 = 200;

/// Something that is left open in a ring.
pub(super) struct Gap {
    /// Which way it looks, and half of the angle that it takes.
    pub toward: f32,
    pub half: f32,
    pub up: Span,
    /// Only a slit outside, with a niche behind it.
    pub slit: bool,
}

/// A wall that ends at a tower.
pub(super) struct Meets {
    pub toward: f32,
    /// Half of the flat face for it, without a batter.
    pub half: i16,
    pub top: i16,
    /// The part of it that is open above the walk, across it, counted from its
    /// middle the way that angles go.
    pub open: Option<Span>,
}

pub(super) struct Tower {
    /// Its middle on the lattice of the castle.
    pub at: [i16; 2],
    pub radius: i16,
    /// How thick its ring is.
    pub thick: i16,
    /// The level of the walk around its top.
    pub top: i16,
    pub gaps: Vec<Gap>,
    pub walls: Vec<Meets>,
    /// How high it still stands toward each side.
    pub stands: fn(f32) -> i16,
}

/// A ring of a tower between two levels.
struct Ring {
    up: Span,
    radii: Span,
    lean: f32,
    /// By how much of a stone it is turned.
    shift: f32,
    paint: u8,
}

/// What takes the place of some stones of a ring.
enum Part {
    Open,
    /// Two thin stones outside, with a loop between them.
    Slit,
    /// One stone over an opening.
    Lintel,
    /// One with a flat face that a wall ends at, so far from the middle.
    Flat(i16),
    Corbel,
}

impl Tower {
    /// A door so wide on each side of its middle.
    pub fn door(&self, toward: f32, half: f32, up: Span) -> Gap {
        Gap {
            toward,
            half: (half / f32::from(self.radius - self.thick)).asin(),
            up,
            slit: false,
        }
    }

    pub fn slit(&self, toward: f32, up: Span) -> Gap {
        Gap {
            toward,
            half: 330. / f32::from(self.radius),
            up,
            slit: true,
        }
    }

    fn hub(&self) -> Frame {
        let [x, y] = self.at.map(|v| f32::from(v) * 1e-3);
        Frame::level([x, y, 0.])
    }

    /// How many stones a ring has.
    fn count(&self) -> u16 {
        (TAU * f32::from(self.radius) / ABOUT).round() as u16
    }

    /// What is not a plain stone in a ring: which way, half of its angle, what.
    fn parts(&self, ring: &Ring) -> Vec<(f32, f32, Part)> {
        let mut parts = Vec::new();
        let [low, high] = ring.up;
        let middle = low / 2 + high / 2;
        for wall in self.walls.iter().filter(|w| high <= w.top) {
            let out = if low == PLINTH { JUT } else { batter(low) };
            let half = f32::from(wall.half + out);
            let far = Round::new(0, self.radius, wall.half).face();
            parts.push((wall.toward, half.atan2(f32::from(far)), Part::Flat(far)));
        }
        for gap in &self.gaps {
            let [from, to] = gap.up;
            if (from..to).contains(&middle) {
                let part = if gap.slit { Part::Slit } else { Part::Open };
                parts.push((gap.toward, gap.half, part));
            } else if (to..to + if gap.slit { 450 } else { 850 }).contains(&middle) {
                parts.push((gap.toward, gap.half + 0.1, Part::Lintel));
            }
        }
        parts
    }
}

impl Works {
    /// The four towers at the corners.
    pub(super) fn corners(&mut self) {
        let far = LONG - LINE;
        let places = [[LINE, LINE], [far, LINE], [far, far], [LINE, far]];
        for (corner, at) in places.into_iter().enumerate() {
            // From here the walls lead along +x and +y of the first corner.
            let turned = FRAC_PI_2 * corner as f32;
            let sides = [turned, turned + FRAC_PI_2];
            let mut tower = Tower {
                at,
                radius: RADIUS,
                thick: 750,
                top: 8850,
                gaps: Vec::new(),
                walls: Vec::new(),
                stands: if corner == 2 { broken } else { |_| i16::MAX },
            };
            tower.walls.extend(sides.map(|toward| Meets {
                toward,
                half: FLAT,
                top: WALK,
                open: None,
            }));
            let walk = [WALK, WALK + 2150];
            tower.gaps = sides.map(|toward| tower.door(toward, 600., walk)).into();
            let yard = turned + 0.25 * PI;
            tower.gaps.push(tower.door(yard, 560., [0, GRASS + 2150]));
            for (toward, up) in [
                (PI, [2400, 3700]),
                (1.5 * PI, [2400, 3700]),
                (1.25 * PI, [6000, 7300]),
                (0.80 * PI, [6000, 7300]),
                (1.70 * PI, [6000, 7300]),
            ] {
                tower.gaps.push(tower.slit(turned + toward, up));
            }
            self.tower(&tower);
        }
    }

    pub(super) fn tower(&mut self, tower: &Tower) {
        let Tower { radius, top, .. } = *tower;
        let within = radius - tower.thick;
        // Above a ledge that carries a floor the wall is thinner.
        let above = within + REST;
        let plain = |up, radii| Ring {
            up,
            radii,
            lean: 0.,
            shift: 0.,
            paint: 0,
        };
        // Carved stones that stand out, and shed the rain.
        let band = |low: i16, within| {
            let out = f32::from(radius + JUT);
            Ring {
                lean: f32::from(JUT - 20) / out,
                paint: CARVED,
                ..plain([low, low + BAND], [within, radius + JUT])
            }
        };
        let mut rings = Vec::new();
        for up in courses([0, GRASS], 500) {
            if up[0] == 0 {
                self.footing(tower, up);
            } else {
                rings.push(plain(up, [within, radius + BATTER]));
            }
        }
        for up in courses([GRASS, PLINTH], 480) {
            let [foot, head] = up.map(|z| radius + batter(z));
            rings.push(Ring {
                lean: 1. - f32::from(head) / f32::from(foot),
                ..plain(up, [within, foot])
            });
        }
        rings.push(band(PLINTH, within));
        rings.extend(body().into_iter().map(|up| plain(up, [within, radius])));
        let mut rows = vec![[WALK - SLAB, WALK]];
        rows.extend(courses([WALK, top - 450 - BAND], 455));
        rings.extend(rows.into_iter().map(|up| plain(up, [above, radius])));
        rings.push(band(top - 450 - BAND, above));
        for (i, ring) in rings.iter_mut().enumerate() {
            ring.shift = 0.5 * (i % 2) as f32;
            let parts = tower.parts(ring);
            self.ring(tower, ring, parts);
        }
        self.floor(tower, WALK);
        self.crown(tower, above);
        // Nobody lives in the one that came down.
        let door = tower.gaps.iter().find(|g| g.up[0] == 0);
        if let Some(door) = door.filter(|_| (tower.stands)(0.) >= WALK) {
            self.quarters(tower, door);
        }
    }

    /// Blocks under all of a tower, but not where its corners would be.
    fn footing(&mut self, tower: &Tower, up: Span) {
        let half = tower.radius + BATTER;
        let row = half / 2;
        let mut below = Vec::new();
        for i in -2..2 {
            let half = if i == -2 || i == 1 { half - 1100 } else { half };
            let [x, y] = tower.at;
            let ends = self.bond([x - half, x + half], [900, 1600], &below);
            for &[from, to] in &ends {
                let size = [to - from, row, up[1] - up[0]];
                let at = [from, y + i * row, up[0]];
                self.put(Seat::new(at, size, STONE));
            }
            below = ends.iter().map(|e| e[1]).collect();
        }
    }

    /// One course of a tower. Its parts lie clear of each other.
    fn ring(&mut self, tower: &Tower, ring: &Ring, parts: Vec<(f32, f32, Part)>) {
        let count = tower.count();
        let step = TAU / f32::from(count);
        // All angles from the first part on, so that none goes around.
        let origin = parts.first().map_or(0., |p| p.0 - p.1);
        let from = |angle: f32| (angle - origin).rem_euclid(TAU);
        let mut joints: Vec<f32> = (0..count)
            .map(|i| {
                let stray = 0.32 * (self.chance() - 0.5);
                from((f32::from(i) + ring.shift + stray) * step)
            })
            .collect();
        for &(toward, half, _) in &parts {
            let near = half + 0.45 * step;
            joints.retain(|&j| (j - from(toward) + near).rem_euclid(TAU) > 2. * near);
        }
        for &(toward, half, _) in &parts {
            let first = from(toward - half + 1e-3) - 1e-3;
            joints.extend([first, first + 2. * half]);
        }
        joints.sort_by(f32::total_cmp);
        joints.push(joints[0] + TAU);
        let hub = tower.hub();
        for pair in joints.windows(2) {
            let stone = [pair[0] + origin, pair[1] + origin];
            let toward = 0.5 * (stone[0] + stone[1]);
            if ring.up[1] > (tower.stands)(toward.rem_euclid(TAU)) {
                continue;
            }
            let on = |p: &&(f32, f32, Part)| (p.0 - toward + PI).rem_euclid(TAU) - PI;
            let part = parts.iter().find(|p| on(p).abs() < 1e-2);
            let Ring {
                up,
                radii,
                lean,
                paint,
                ..
            } = *ring;
            // What frames an opening is carved as well.
            let half = 0.5 * (stone[1] - stone[0]);
            let frames = |p: &(f32, f32, Part)| match p.2 {
                Part::Open | Part::Slit => (on(&p).abs() - p.1 - half).abs() < 1e-2,
                Part::Lintel | Part::Corbel => on(&p).abs() < 1e-2,
                Part::Flat(..) => false,
            };
            let paint = if parts.iter().any(frames) {
                CARVED
            } else {
                paint
            };
            let seat = match part.map(|p| &p.2) {
                Some(Part::Open) => continue,
                Some(Part::Slit) => {
                    let slit = 60. / f32::from(radii[1]);
                    let thin = [radii[1] - 280, radii[1]];
                    for side in [[stone[0], toward - slit], [toward + slit, stone[1]]] {
                        let seat = self.arc(&hub, side, thin, up, lean);
                        self.put(seat.paint(CARVED));
                    }
                    continue;
                }
                Some(Part::Corbel) => {
                    let out = radii[1] + OUT;
                    let lean = -f32::from(OUT - 20) / f32::from(out);
                    self.arc(&hub, stone, [radii[0], out], up, lean)
                }
                Some(&Part::Flat(far)) => {
                    let foot = (f32::from(radii[0]) * half.cos()).round() as i16;
                    let wide = (2. * f32::from(far) * half.tan()).round() as i16;
                    let size = [wide, up[1] - up[0], far - foot];
                    let form = Form::Wedge(f32::from(foot) / f32::from(far));
                    Seat::new([-wide / 2, up[0], foot], size, STONE)
                        .on(self.toward(&hub, toward, true))
                        .form(form)
                }
                Some(Part::Lintel) | None => self.arc(&hub, stone, radii, up, lean),
            };
            let seat = seat.paint(paint);
            let entry = tower.walls.iter().find_map(|w| Some((w.toward, w.open?)));
            let walk = (WALK..WALK + 1900).contains(&(up[0] / 2 + up[1] / 2));
            let Some((way, [from, to])) = entry.filter(|e| walk && (e.0 - toward).cos() > 0.5)
            else {
                self.put(seat);
                continue;
            };
            // What is left on both sides of the way in from a wall.
            let axis = hub.on(&self.plan.frames[0]);
            let frame = self.plan.frames[usize::from(seat.frame)];
            let across = |p: V3| {
                let [x, y, _] = axis.find(frame.place(p));
                ((y * way.cos() - x * way.sin()) * 1e3) as i16
            };
            let sides = [
                self.cut(seat, |p| across(p) < to),
                self.cut(seat, |p| across(p) >= from),
            ];
            self.plan.seats.extend(sides.into_iter().flatten());
        }
    }

    /// Beams on the ledge of a tower, and boards across them.
    fn floor(&mut self, tower: &Tower, top: i16) {
        let Tower { at, radius, .. } = *tower;
        if (tower.stands)(0.) < top {
            return;
        }
        let out = f32::from(radius - tower.thick + REST);
        // How far it reaches toward a side, so far beside the middle. The stones
        // that a wall ends at are flat inside as well.
        let reach = |toward: f32, off: i16| {
            let flat = tower.walls.iter().find(|w| (w.toward - toward).cos() > 0.9);
            let flat = flat.map_or(out, |w| {
                let face = Round::new(0, radius, w.half).face();
                out * f32::from(w.half).atan2(f32::from(face)).cos()
            });
            let round = (out * out - f32::from(off).powi(2)).max(0.).sqrt();
            // The wall does not lean on it.
            round.min(flat) as i16 - GAP
        };
        let [east, north, west, south] = [0., 0.5, 1., 1.5].map(|half| half * PI);
        for off in [-1, 0, 1].map(|i| i * radius * 2 / 5) {
            let [from, to] = [south, north].map(|side| reach(side, off.abs() + 110));
            let size = [220, from + to, SLAB - 50];
            let at = [at[0] + off - 110, at[1] - from, top - SLAB];
            self.put(Seat::new(at, size, Material::Oak));
        }
        let ends = [-reach(south, 0), reach(north, 0)];
        let count = (ends[1] - ends[0]) / 290 + 1;
        for i in 0..count {
            let low = ends[0] + i * 290;
            let high = (low + 290).min(ends[1]);
            let off = low.abs().max(high.abs());
            let [from, to] = [west, east].map(|side| reach(side, off));
            if high - low > 60 && from > 150 {
                let at = [at[0] - from, at[1] + low, top - 50];
                let size = [from + to, high - low, 50];
                self.put(Seat::new(at, size, Material::Oak));
            }
        }
        // The room below it.
        let half = radius - tower.thick;
        self.plan.halls.push(Hall {
            frame: 0,
            from: [at[0] - half, at[1] - half, GRASS],
            to: [at[0] + half, at[1] + half, top - 50],
            pitch: 0.,
            between: None,
            ahead: None,
        });
    }

    /// Battlements on corbels.
    fn crown(&mut self, tower: &Tower, within: i16) {
        let Tower { radius, top, .. } = *tower;
        let hub = tower.hub();
        let count = tower.count();
        let step = TAU / f32::from(count);
        let out = radius + OUT;
        let stands = |angle: f32, z: i16| z <= (tower.stands)(angle.rem_euclid(TAU));
        let ring = Ring {
            up: [top - 450, top],
            radii: [within, radius],
            lean: 0.,
            shift: 0.5,
            paint: 0,
        };
        let mut parts = tower.parts(&ring);
        let slim = 160. / f32::from(radius);
        for i in 0..count {
            let at = step * f32::from(i);
            let clear = |p: &(f32, f32, Part)| {
                ((p.0 - at + PI).rem_euclid(TAU) - PI).abs() > p.1 + 2. * slim
            };
            if parts.iter().all(clear) {
                parts.push((at, slim, Part::Corbel));
            }
        }
        self.ring(tower, &ring, parts);
        let parapet = [out - 600, out];
        let sill = top + 880;
        // Where a wall comes up to the top there are none.
        let walls = || {
            let up = tower.walls.iter().filter(|w| w.top == top);
            up.map(|w| {
                let far = f32::from(Round::new(0, radius, w.half).face());
                (w.toward, f32::from(w.half).atan2(far), Part::Open)
            })
        };
        for (row, up) in courses([top, sill], 440).into_iter().enumerate() {
            let ring = Ring {
                up,
                radii: parapet,
                lean: 0.,
                shift: 0.5 * row as f32,
                paint: 0,
            };
            self.ring(tower, &ring, walls().collect());
        }
        let merlons = count / 2;
        let step = TAU / f32::from(merlons);
        for i in 0..merlons {
            let from = step * f32::from(i);
            let to = from + 0.62 * step;
            let middle = 0.5 * (from + to);
            let apart = |angle: f32| ((angle - middle + PI).rem_euclid(TAU) - PI).abs();
            if walls().any(|w| apart(w.0) < w.1 + 0.31 * step) {
                continue;
            }
            let worn = self.chance() < 0.1;
            let mut lay = |stone, radii, up: Span, lean| {
                if stands(middle, up[1]) {
                    let seat = self.arc(&hub, stone, radii, up, lean);
                    self.put(seat.paint(if lean > 0. { CARVED } else { 0 }));
                }
            };
            let [low, high]: [Span; 2] = [[sill, sill + 380], [sill + 380, sill + 740]];
            lay([from, to], parapet, low, 0.);
            if worn {
                continue;
            }
            lay([from, middle], parapet, high, 0.);
            lay([middle, to], parapet, high, 0.);
            let cap = [parapet[0] - 40, out + 50];
            let over = 0.02;
            let lean = 170. / f32::from(cap[1]);
            lay(
                [from - over, to + over],
                cap,
                [high[1], high[1] + 180],
                lean,
            );
        }
    }
}

/// The tower next to the breach came down on the side of that.
fn broken(toward: f32) -> i16 {
    // Toward the yard and the wall behind it still stands.
    let near = 0.5 + 0.5 * (toward - 1.1 * PI).cos();
    let step = 500. * (roll(11, (toward * 4.) as u32) - 0.5);
    (f32::from(WALK) - 1900. + 4300. * near * near + step) as i16
}
