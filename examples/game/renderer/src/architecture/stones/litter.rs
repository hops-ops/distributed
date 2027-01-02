//! What lies at the foot of something broken: crumbs, splinters, shards, and the
//! powder between them. All of it follows from what is gone and from what lies
//! there, so whoever comes back finds it again, and nobody has to store it.
use super::*;
use distributed_game_world::masonry::{moved, Breaks, Cells};
use std::collections::HashMap;
use std::f32::consts::TAU;

/// The most crumbs that lie about.
const CRUMBS: f32 = 3000.;
/// Between two places where the powder is weighed (m).
const STEP: f32 = 0.16;
/// What powder is for the shader, after the last material.
const POWDER: f32 = 22.;
/// What broke within such a cube makes one heap of powder (m).
const HEAP: f32 = 0.6;
/// The farthest that anything goes from where it broke (m).
const FAR: f32 = 2.5;
/// How much of it plants do not get through.
const DEEP: f32 = 0.5;

#[derive(Default)]
pub(crate) struct Litter {
    pub solid: Skin,
    pub clear: Skin,
    pub powder: Skin,
    /// Where so much of it lies that nothing grows: lowest and highest x and y.
    pub buried: Vec<[[f32; 2]; 2]>,
}

/// Where things come to lie: on the ground, or on what stands level.
struct Floors<'a, G> {
    ground: G,
    /// The tops of all that stands near a place, the highest first.
    near: HashMap<[i32; 2], Vec<Top<'a>>>,
}

/// How high the top of a piece is, and what it covers in its frame.
#[derive(Clone, Copy)]
struct Top<'a> {
    up: f32,
    frame: &'a Frame,
    ends: [V3; 2],
}

const COARSE: f32 = 0.3;

impl<'a, G: Fn(f32, f32) -> f32> Floors<'a, G> {
    /// Those within some lowest and highest x and y.
    fn new(plan: &'a Plan, standing: &[Piece], [from, to]: [[f32; 2]; 2], ground: G) -> Self {
        let mut near: HashMap<_, Vec<Top>> = HashMap::new();
        for piece in standing {
            let frame = plan.frame(piece);
            let [lo, hi] = plan.box_of(piece.seat(plan));
            let tilted = frame.turn[0].hypot(frame.turn[1]) > 0.01;
            if tilted || (0..2).any(|k| hi[k] < from[k] || to[k] < lo[k]) {
                continue;
            }
            let ends = piece.bounds(plan);
            let up = frame.at[2] + ends[1][2];
            let bin = |v: f32| (v / COARSE).floor() as i32;
            for x in bin(lo[0].max(from[0]))..=bin(hi[0].min(to[0])) {
                for y in bin(lo[1].max(from[1]))..=bin(hi[1].min(to[1])) {
                    near.entry([x, y])
                        .or_default()
                        .push(Top { up, frame, ends });
                }
            }
        }
        for tops in near.values_mut() {
            tops.sort_unstable_by(|a, b| b.up.total_cmp(&a.up));
        }
        Self { ground, near }
    }

    /// How high the next thing below a place is.
    fn below(&self, [x, y, z]: V3) -> f32 {
        let ground = (self.ground)(x, y);
        let bin = [x, y].map(|v| (v / COARSE).floor() as i32);
        let Some(tops) = self.near.get(&bin) else {
            return ground;
        };
        let tops = &tops[tops.partition_point(|top| top.up > z + 0.02)..];
        let covers = |top: &&Top| {
            let p = top.frame.find([x, y, z]);
            (0..2).all(|k| (top.ends[0][k]..top.ends[1][k]).contains(&p[k]))
        };
        tops.iter()
            .find(covers)
            .map_or(ground, |top| top.up.max(ground))
    }
}

/// Which part of a material goes to powder where it breaks.
fn powdery(material: Material) -> f32 {
    use Material::*;
    match material {
        Plasterboard => 0.30,
        Brick | Tile | Concrete | Reinforced => 0.09,
        Sandstone | Limestone | Marble => 0.04,
        Granite | Worktop | Slate => 0.02,
        Oak | Pine | Plywood => 0.01,
        _ => 0.,
    }
}

/// Crumbs for each square metre that broke, the least and the most of their size
/// (m), how many corners they have, and how long and how tall they are for that.
fn crumbs(material: Material) -> (f32, [f32; 2], usize, f32, f32) {
    match material.traits().breaks {
        Breaks::Chunks => (350., [0.006, 0.060], 5, 1.3, 0.7),
        Breaks::Crumbles => (350., [0.005, 0.045], 5, 1.5, 0.6),
        Breaks::Splinters => (100., [0.020, 0.110], 4, 9., 0.12),
        Breaks::Shatters => (1200., [0.006, 0.034], 3, 1.9, 0.02),
        Breaks::Flakes => (100., [0.005, 0.032], 5, 1.5, 0.25),
        Breaks::Tears | Breaks::Folds => (20., [0.010, 0.040], 5, 1.6, 0.35),
    }
}

/// Something that lies there: a lump of stone with a slanting top, or a flat cone with
/// few corners. It is a little into the ground so that it does not float.
fn crumb(skin: &mut Skin, at: V3, size: f32, material: Material, inside: bool, key: u32) {
    let roll = |k: u32| unit(key ^ k.wrapping_mul(0x9e37_79b1));
    let (_, _, corners, long, tall) = crumbs(material);
    let (sin, cos) = (TAU * roll(1)).sin_cos();
    let turn = TAU * roll(2);
    let place = |x: f32, y: f32, up: f32| {
        let [x, y] = [x * size, y * size / long];
        [
            at[0] + cos * x - sin * y,
            at[1] + sin * x + cos * y,
            at[2] + up,
        ]
    };
    let corner = |i: u32| {
        let part = turn + TAU * (i as f32 + 0.3 * (roll(10 + i) - 0.5)) / corners as f32;
        let far = 0.7 + 0.5 * roll(20 + i);
        [far * part.cos(), far * part.sin()]
    };
    let ring: Vec<_> = (0..corners as u32).map(corner).collect();
    let peak = size * tall * (0.6 + 0.6 * roll(3));
    let lean = [4, 5].map(|k| roll(k) - 0.5);
    let foot = |i: usize| place(ring[i][0], ring[i][1], -0.002);
    let next = |i: usize| (i + 1) % corners;
    let mut faces = Vec::with_capacity(3 * corners);
    if matches!(material.traits().breaks, Breaks::Chunks | Breaks::Crumbles) {
        let head = |i: usize| {
            let [x, y] = ring[i].map(|v| v * (0.45 + 0.4 * roll(30 + i as u32)));
            place(x, y, peak * (0.7 + 0.8 * (x * lean[0] + y * lean[1])))
        };
        // From its middle, as a corner may lie farther in than those beside it.
        let middle = place(0., 0., peak * 0.7);
        for i in 0..corners {
            faces.push([foot(i), foot(next(i)), head(next(i))]);
            faces.push([foot(i), head(next(i)), head(i)]);
            faces.push([head(i), head(next(i)), middle]);
        }
    } else {
        let [x, y] = lean.map(|v| v * if corners > 4 { 0.6 } else { 0.2 });
        let top = place(x, y, peak + 0.001);
        faces.extend((0..corners).map(|i| [foot(i), foot(next(i)), top]));
    }
    let code = f32::from(material as u8) + 4. * 8192.;
    for face in faces {
        let [u, v] = [1, 2].map(|j: usize| std::array::from_fn(|k| face[j][k] - face[0][k]));
        let [x, y, z] = dressed::norm(dressed::cross(u, v));
        // The other way around, as up and y change places.
        for p in [face[0], face[2], face[1]] {
            skin.indices.push(skin.positions.len() as u32 / 3);
            skin.positions.extend([p[0], p[2], p[1]]);
            skin.normals.extend([x, z, y]);
            skin.uv
                .extend([p[0] - at[0] + roll(6), p[1] - at[1] + roll(7)]);
            skin.uv1.extend([p[2] - at[2], code]);
            skin.uv2.extend([dressed::FAR; 2]);
            // As dusty as its level is wrong.
            let level = p[2] + 0.22 * roll(8);
            let up = if inside { -1. } else { 0. };
            skin.colors.extend([roll(9), level, up, 1.]);
        }
    }
}

/// How much powder lies somewhere, of what most of it is, and how much of that.
#[derive(Clone, Copy)]
struct Film {
    up: f32,
    amount: f32,
    most: (f32, Material),
}

#[derive(Default)]
struct Powder(HashMap<[i32; 2], Vec<Film>>);

impl Powder {
    /// Strew some litres of it around a place.
    fn strew<G: Fn(f32, f32) -> f32>(
        &mut self,
        floors: &Floors<G>,
        at: V3,
        litres: f32,
        of: Material,
    ) {
        let drop = (at[2] - floors.below(at)).max(0.);
        let reach = 0.35 + 0.25 * drop.sqrt() + 0.12 * litres.sqrt().min(5.);
        let ends = |k: usize| {
            let end = |v: f32| (v / STEP).floor() as i32;
            // One more, so that it ends at nothing.
            end(at[k] - reach) - 1..=end(at[k] + reach) + 2
        };
        for i in ends(0) {
            for j in ends(1) {
                let [x, y] = [i, j].map(|v| v as f32 * STEP);
                let far = (x - at[0]).hypot(y - at[1]);
                if far > reach + 1.5 * STEP {
                    continue;
                }
                let part = (1. - (far / reach).powi(2)).max(0.).powi(2);
                let amount = litres * part / (reach * reach);
                // What broke low also lies on a slab beside it that is a little higher.
                let up = floors.below([x, y, at[2] + STEP]);
                let films = self.0.entry([i, j]).or_default();
                match films.iter_mut().find(|f| (f.up - up).abs() < 0.05) {
                    Some(film) => {
                        film.amount += amount;
                        if amount > film.most.0 {
                            film.most = (amount, of);
                        }
                    }
                    None => films.push(Film {
                        up,
                        amount,
                        most: (amount, of),
                    }),
                }
            }
        }
    }

    fn level(&self, at: [i32; 2], up: f32) -> Option<Film> {
        let films = self.0.get(&at)?.iter();
        films.copied().find(|f| (f.up - up).abs() < 0.12)
    }

    /// It ends in nothing where its floor ends.
    fn fade(&mut self) {
        let ends = |[i, j]: [i32; 2], up| {
            let mut around = (0..9).map(|k| [i - 1 + k / 3, j - 1 + k % 3]);
            around.any(|at| self.level(at, up).is_none())
        };
        let mut rims = Vec::new();
        for (&at, films) in &self.0 {
            let films = films.iter().enumerate();
            rims.extend(films.filter(|(_, f)| ends(at, f.up)).map(|(n, _)| (at, n)));
        }
        for (at, n) in rims {
            self.0.get_mut(&at).expect("it lies there")[n].amount = 0.;
        }
    }

    /// Strips along x that are deep in it, told by every other place.
    fn buries(&self) -> Vec<[[f32; 2]; 2]> {
        let deep = self.0.iter().filter(|(at, films)| {
            at.iter().all(|v| v % 2 == 0) && films.iter().any(|f| f.amount > DEEP)
        });
        let mut deep: Vec<_> = deep.map(|(&[i, j], _)| [j, i]).collect();
        deep.sort_unstable();
        let strips = deep.chunk_by(|a, b| a[0] == b[0] && a[1] + 2 == b[1]);
        let strips = strips.map(|strip| {
            let [[j, from], [_, to]] = [strip[0], strip[strip.len() - 1]];
            [[from - 1, j - 1], [to + 1, j + 1]].map(|p| p.map(|v| v as f32 * STEP))
        });
        strips.collect()
    }

    fn skin(&self, plan: &Plan) -> Skin {
        let mut skin = Skin::default();
        // In one order, so that it is the same each time.
        let mut places: Vec<_> = self.0.iter().collect();
        places.sort_unstable_by_key(|p| *p.0);
        for (&[i, j], films) in places {
            for film in films {
                let corners = [[i, j], [i + 1, j], [i + 1, j + 1], [i, j + 1]];
                let films = corners.map(|at| self.level(at, film.up));
                let Some(films) = films.into_iter().collect::<Option<Vec<_>>>() else {
                    continue;
                };
                if films.iter().all(|f| f.amount < 0.02) {
                    continue;
                }
                let most = films.iter().map(|f| f.most);
                let most = most.max_by(|a, b| a.0.total_cmp(&b.0));
                let paint = most.map_or(0., |m| f32::from(m.1 as u8));
                let first = skin.positions.len() as u32 / 3;
                for ([i, j], film) in corners.into_iter().zip(&films) {
                    let [x, y] = [i, j].map(|v| v as f32 * STEP);
                    skin.positions.extend([x, film.up + 0.006, y]);
                    skin.normals.extend([0., 1., 0.]);
                    skin.uv.extend([x, y]);
                    skin.uv1.extend([0., POWDER + 32. * paint + 3. * 8192.]);
                    skin.uv2.extend([dressed::FAR; 2]);
                    let up = if plan.shelters([x, y, film.up + 0.1]) {
                        -1.
                    } else {
                        0.
                    };
                    let thick = 1. - (-film.amount).exp();
                    skin.colors.extend([0.5, film.up, up, thick]);
                }
                skin.indices
                    .extend([0, 2, 1, 0, 3, 2].map(|corner| first + corner));
            }
        }
        skin
    }
}

impl Litter {
    /// What lies about when only some pieces are `standing` of those that nobody has `taken`
    /// down, and around the loose ones that came to rest.
    pub fn of<'a>(
        plan: &Plan,
        standing: &[Piece],
        taken: impl Fn(u16) -> bool,
        lying: impl IntoIterator<Item = (u32, &'a Loose)>,
        ground: impl Fn(f32, f32) -> f32,
    ) -> Self {
        let mut left: Vec<Cells> = vec![Cells::default(); plan.seats.len()];
        for piece in standing {
            let left = &mut left[usize::from(piece.seat)];
            piece.cells.iter().for_each(|i| left.put(i));
        }
        // Where, of what, a number, and how much it was (m2 and litres).
        let mut gone: Vec<(V3, Material, u32, [f32; 2])> = Vec::new();
        for (number, (seat, left)) in plan.seats.iter().zip(&left).enumerate() {
            if *left == seat.cells || taken(number as u16) {
                continue;
            }
            let frame = &plan.frames[usize::from(seat.frame)];
            let [x, y, z] = seat.cell();
            let much = [(x * y).max(y * z).max(z * x), 1e3 * x * y * z];
            for i in seat.cells.iter().filter(|&i| !left.has(i)) {
                let key = hash32(((number as u32) << 8) | i as u32);
                gone.push((frame.place(seat.middle(i)), seat.material, key, much));
            }
        }
        // What fell broke once more where it landed.
        for (id, loose) in lying {
            let frame = moved(plan, &loose.pieces, loose.at, loose.turn);
            for (i, piece) in loose.pieces.iter().enumerate().take(6) {
                let [lo, hi] = piece.bounds(plan);
                let key = hash32(id ^ ((i as u32) << 24) ^ 0x5bd1_e995);
                for k in 0..4 {
                    let key = hash32(key ^ k);
                    let at = std::array::from_fn(|a| {
                        lo[a] + (hi[a] - lo[a]) * unit(key ^ (a as u32 + 1))
                    });
                    gone.push((frame.place(at), piece.seat(plan).material, key, [0.01, 0.4]));
                }
            }
        }

        let mut ends = [[f32::MAX; 2], [f32::MIN; 2]];
        for (at, ..) in &gone {
            for k in 0..2 {
                ends[0][k] = ends[0][k].min(at[k] - FAR);
                ends[1][k] = ends[1][k].max(at[k] + FAR);
            }
        }
        let floors = Floors::new(plan, standing, ends, ground);

        let mut litter = Self::default();
        let all: f32 = gone.iter().map(|g| crumbs(g.1).0 * g.3[0]).sum();
        let share = (CRUMBS / all.max(1.)).min(1.);
        let mut heaps: HashMap<([i32; 3], u8), (V3, f32, Material)> = HashMap::new();
        for &(at, material, key, [area, litres]) in &gone {
            let (count, [least, most], ..) = crumbs(material);
            let lots = count * area * share;
            for n in 0..lots.ceil() as u32 {
                let key = hash32(key ^ n.wrapping_mul(0x85eb_ca77));
                let roll = |k: u32| unit(key ^ (k << 16));
                if roll(1) > lots - n as f32 {
                    continue;
                }
                let drop = (at[2] - floors.below(at)).max(0.);
                let far = 0.05 + (0.30 + 0.35 * drop.sqrt()) * roll(2) * roll(3) * 1.6;
                let (sin, cos) = (TAU * roll(4)).sin_cos();
                let [x, y] = [at[0] + far * cos, at[1] + far * sin];
                let lies = [x, y, floors.below([x, y, at[2]])];
                let size = least + (most - least) * roll(5).powi(2);
                // Some of a brick wall is mortar.
                let of = match material {
                    Material::Brick if roll(6) < 0.35 => Material::Concrete,
                    of => of,
                };
                let skin = if material == Material::Glass {
                    &mut litter.clear
                } else {
                    &mut litter.solid
                };
                let inside = plan.shelters([x, y, lies[2] + 0.1]);
                crumb(skin, lies, size, of, inside, hash32(key));
            }
            let litres = powdery(material) * litres;
            if litres > 0. {
                let cube = at.map(|v| (v / HEAP).floor() as i32);
                let heap = heaps.entry((cube, material as u8));
                let (sum, all, _) = heap.or_insert(([0.; 3], 0., material));
                (0..3).for_each(|k| sum[k] += litres * at[k]);
                *all += litres;
            }
        }
        let mut heaps: Vec<_> = heaps.into_iter().collect();
        heaps.sort_unstable_by_key(|h| h.0);
        let mut powder = Powder::default();
        for (_, (sum, litres, of)) in heaps {
            powder.strew(&floors, sum.map(|v| v / litres), litres, of);
        }
        litter.buried = powder.buries();
        powder.fade();
        litter.powder = powder.skin(plan);
        litter
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game_world::masonry::Building;

    const GROUND: f32 = -0.4;

    /// A shop with a hole in its front, of some size (m).
    fn broken(wide: f32) -> (Plan, Vec<Piece>) {
        let plan = Building::Shop.plan(5, Frame::level([0.; 3]));
        let out = |p: &Piece| {
            let [x, y, z] = p.center(&plan);
            (-0.1..wide).contains(&x) && y < 1.4 && (1. ..1. + wide).contains(&z)
        };
        let all = plan.built().pieces;
        let left: Vec<_> = all.iter().filter(|p| !out(p)).copied().collect();
        (plan, left)
    }

    fn litter(plan: &Plan, left: &[Piece]) -> Litter {
        Litter::of(plan, left, |_| false, [], |_, _| GROUND)
    }

    fn places(skin: &Skin) -> impl Iterator<Item = &[f32; 3]> {
        skin.positions.as_chunks::<3>().0.iter()
    }

    #[test]
    fn nothing_lies_around_what_is_whole() {
        let (plan, _) = broken(0.);
        let whole = litter(&plan, &plan.built().pieces);
        for skin in [whole.solid, whole.clear, whole.powder] {
            assert!(skin.indices.is_empty());
        }
    }

    #[test]
    fn crumbs_lie_below_what_broke() {
        let (plan, left) = broken(1.);
        let litter = litter(&plan, &left);
        assert!(places(&litter.solid).count() > 1000);
        let whole = plan.built().pieces.into_iter();
        let gone = whole.filter(|p| !left.contains(p));
        let high = gone.map(|p| plan.box_of(p.seat(&plan))[1][2]);
        let high = high.fold(0., f32::max) + 0.05;
        for [x, up, y] in places(&litter.solid) {
            assert!((GROUND - 0.01..high).contains(up), "{up}");
            assert!((-2. ..3.).contains(x) && (-1.2..3.4).contains(y), "{x} {y}");
        }
        let low = places(&litter.powder).filter(|p| p[1] < GROUND + 0.1);
        assert!(low.count() > 50, "and powder in front of the wall");
    }

    #[test]
    fn powder_ends_in_nothing() {
        let (plan, left) = broken(1.);
        let powder = litter(&plan, &left).powder;
        let mut sides: HashMap<[[i32; 2]; 2], Vec<f32>> = HashMap::new();
        let corners: Vec<_> = places(&powder)
            .zip(powder.colors.as_chunks::<4>().0)
            .collect();
        for quad in corners.as_chunks::<4>().0 {
            for i in 0..4 {
                let ends = [quad[i], quad[(i + 1) % 4]];
                let mut side = ends.map(|(p, _)| [p[0], p[2]].map(|v| (v / STEP).round() as i32));
                side.sort_unstable();
                sides
                    .entry(side)
                    .or_default()
                    .extend(ends.map(|(_, c)| c[3]));
            }
        }
        let rims = sides.values().filter(|thick| thick.len() == 2);
        let most = rims.flatten().fold(0., |a: f32, &b| a.max(b));
        assert!(!sides.is_empty() && most < 0.03, "{most}");
    }

    #[test]
    fn it_is_the_same_each_time_and_stays_when_more_breaks() {
        let (plan, left) = broken(0.7);
        let [a, b] = [0, 1].map(|_| litter(&plan, &left));
        assert_eq!(a.solid.positions, b.solid.positions);
        assert_eq!(a.powder.positions, b.powder.positions);
        assert_eq!(a.powder.colors, b.powder.colors);
        // Most crumbs on the ground are still there after another blow. Some make
        // room, as there are never more than so many.
        let (_, less) = broken(0.9);
        let more = litter(&plan, &less);
        let bits = |skin: &Skin| -> BTreeSet<[u32; 3]> {
            let low = places(skin).filter(|p| p[1] < GROUND + 0.05);
            low.map(|p| p.map(f32::to_bits)).collect()
        };
        let (had, has) = (bits(&a.solid), bits(&more.solid));
        assert!(has.len() > had.len());
        let stay = had.intersection(&has).count();
        assert!(stay * 4 > had.len() * 3, "{stay} of {}", had.len());
    }

    #[test]
    fn faces_look_up_and_there_are_not_too_many() {
        let (plan, left) = broken(3.);
        let litter = litter(&plan, &left);
        for skin in [&litter.solid, &litter.clear, &litter.powder] {
            let corners: Vec<_> = places(skin).collect();
            for [a, b, c] in skin.indices.as_chunks::<3>().0 {
                let [a, b, c] = [a, b, c].map(|&i| corners[i as usize]);
                let [u, v] = [b, c].map(|p| std::array::from_fn(|k| p[k] - a[k]));
                assert!(dressed::cross(u, v)[1] > 0.);
            }
        }
        let faces = litter.solid.indices.len() / 3;
        assert!(faces < 16 * CRUMBS as usize, "{faces}");
    }
}
