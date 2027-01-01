//! What sets one house apart from the next.
use super::*;
use crate::masonry::material::{CLAD, COAT, FIRED};

/// Outer faces of the studs, on the lot.
pub const FROM: [i16; 2] = [50, 3580];

/// How large a house is, how its rooms lie, what is in them, and how it is painted. All of
/// that comes from one number.
///
/// From the left to the right it has a bedroom or none, a living room and a kitchen, each
/// as deep as the house. Lengths are from the outer faces of its studs (mm).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct House {
    pub long: i16,
    pub deep: i16,
    /// How much further on everything is because of a bedroom.
    pub wing: i16,
    /// The wall before the kitchen, from that one's side.
    pub inner: i16,
    /// Whether it is built the other way round, with its kitchen at the left.
    pub mirrored: bool,
    /// Whether one gets into the kitchen at its back.
    pub behind: bool,
    /// Whether the large table is in the kitchen.
    pub dines: bool,
    pub corner: Corner,
    /// Whether there is a roof over the steps, a fence, hedges, and shutters.
    pub porch: bool,
    pub fenced: bool,
    pub hedged: bool,
    pub shutters: bool,
    /// How many panes a sash of a common window has.
    pub panes: [i16; 2],
    /// Paint of its bricks, if it has some outside: one with a second storey only in front,
    /// and another one all around, up to its gables.
    pub bricks: Option<u8>,
    /// Whether a room stands in front of its bedroom, and whether it is such a room.
    pub ahead: bool,
    pub joins: bool,
    /// Paints of its boards, and of its front door and shutters.
    pub siding: u8,
    pub accent: u8,
    pub roof: u8,
    /// Paints of the walls: in the living room, in the kitchen and in the bedroom.
    pub walls: [u8; 3],
    /// Paints of the cabinets, and of those in the middle.
    pub units: [u8; 2],
    /// Wool of the curtains, of the sofa, and of some cushions.
    pub cloth: [u8; 3],
}

/// What is in the far corner of the living room.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Corner {
    /// Bare studs, for it is not done yet.
    Work,
    Bed,
    Desk,
    /// Stairs, for there is another storey.
    Stairs,
}

impl House {
    /// How wide the front door and the ways within are.
    pub const DOOR: i16 = 1060;
    /// The one that pictures and tests show.
    pub const PLAIN: Self = Self {
        long: 7 * SHEET[1],
        deep: 5 * SHEET[1],
        wing: 0,
        inner: 4959,
        mirrored: false,
        behind: false,
        dines: false,
        corner: Corner::Work,
        porch: true,
        fenced: true,
        hedged: true,
        shutters: true,
        panes: [3, 2],
        bricks: None,
        ahead: false,
        joins: false,
        siding: RED,
        accent: BLUE,
        roof: 0,
        walls: [WHITE, 2, WHITE],
        units: [WHITE, BLUE],
        cloth: [1, 2, 3],
    };

    /// The same number gives the same house.
    pub fn new(key: u32) -> Self {
        let mut rolls = 0;
        let mut roll = |count: usize| {
            rolls += 1;
            (crate::masonry::roll(key, rolls) * count as f32) as usize
        };
        // Whole sheets, so that studs still stand below rafters.
        let [wing, more] = [[0, 0], [0, 1], [3, 0]][roll(3)].map(|n| n * SHEET[1]);
        let corners = [Corner::Work, Corner::Bed, Corner::Desk];
        let (paints, rooms, cloth) = (roll(OUTSIDE.len()), roll(WITHIN.len()), roll(CLOTH.len()));
        let ([siding, accent, roof], (walls, units)) = (OUTSIDE[paints], WITHIN[rooms]);
        let mut house = Self {
            long: Self::PLAIN.long + wing + more,
            deep: Self::PLAIN.deep + roll(2) as i16 * SHEET[1],
            wing,
            inner: Self::PLAIN.inner + wing + more,
            mirrored: roll(2) == 0,
            behind: roll(2) == 0,
            dines: roll(2) == 0,
            // Whoever has a bedroom is done.
            corner: if wing > 0 {
                Corner::Desk
            } else {
                corners[roll(3)]
            },
            porch: roll(3) > 0,
            fenced: roll(3) > 0,
            hedged: roll(3) > 0,
            shutters: roll(3) > 0,
            panes: [[3, 2], [2, 2], [2, 1], [1, 1]][roll(4)],
            bricks: None,
            ahead: false,
            joins: false,
            siding,
            accent,
            roof,
            walls,
            units,
            cloth: CLOTH[cloth],
        };
        if wing == 0 && roll(3) < 2 {
            house = house.higher();
        }
        if roll(3) == 0 {
            let paints = roll(BRICKED.len());
            house.bricks = Some(FIRED * (1 + paints as u8));
            [house.siding, house.accent, house.roof] = BRICKED[paints];
        }
        // Bricks do not go around such a corner yet.
        house.ahead = wing > 0 && house.bricks.is_none() && roll(3) < 2;
        house
    }

    /// The same one with a second storey. Its stairs are where the large table was.
    pub const fn higher(self) -> Self {
        Self {
            corner: Corner::Stairs,
            dines: true,
            ..self
        }
    }

    /// A plain one with a bedroom and a room in front of that.
    pub const fn angled() -> Self {
        const WING: i16 = 3 * SHEET[1];
        Self {
            long: Self::PLAIN.long + WING,
            wing: WING,
            inner: Self::PLAIN.inner + WING,
            corner: Corner::Desk,
            ahead: true,
            ..Self::PLAIN
        }
    }

    /// How much higher than a house with one storey it is.
    pub fn lift(&self) -> i16 {
        if self.corner == Corner::Stairs {
            STOREY
        } else {
            0
        }
    }

    /// Whether an outer wall has bricks in front.
    pub fn is_brick(&self, wall: &Wall) -> bool {
        self.bricks.is_some() && (self.lift() == 0 || wall.turn == 0)
    }

    /// How high over the grass its bricks reach (m), or less than 0 if they cover its front.
    pub fn bricked(&self) -> f32 {
        match (self.bricks, self.lift()) {
            (None, _) => 0.,
            (_, 0) => 1e-3 * f32::from(row(brick::ROW)) - DEPTH,
            _ => -1.,
        }
    }

    /// How far the outer face of a wall is from its studs: that of its bricks, or of its trim.
    pub fn face(&self, wall: &Wall) -> i16 {
        if self.is_brick(wall) {
            brick::FACE
        } else {
            -THIN - TRIM
        }
    }

    /// Whether the roof stands on this one of its outer walls.
    pub fn is_top(&self, wall: &Wall) -> bool {
        wall.up == self.lift()
    }

    /// How much shorter than its place trim on this wall is.
    pub fn clear(&self, wall: &Wall) -> i16 {
        if self.is_top(wall) {
            0
        } else {
            CLEAR
        }
    }

    pub fn is_gabled(&self, wall: &Wall) -> bool {
        self.is_top(wall) && wall.is_side()
    }

    /// Length and depth, with the yard in front (m).
    pub fn size(&self) -> [f32; 2] {
        [2 * FROM[0] + self.long, FROM[1] + self.deep + 50].map(|v| 1e-3 * f32::from(v))
    }

    /// How high its ridge is over the grass (m).
    pub fn tall(&self) -> f32 {
        1e-3 * (self.under(self.deep / 2) + f32::from(self.lift())) - DEPTH
    }

    /// Half of it along a slope of its roof, from the outer face of the studs.
    pub fn slope(&self) -> i16 {
        (self.deep / 2) * 5 / 4
    }

    /// How high the underside of the rafters is over a place along a gable, from the foot of
    /// the storey below it.
    pub fn under(&self, a: i16) -> f32 {
        FEET + RISE * f32::from(a.min(self.deep - a))
    }

    /// How many rows of siding a gable has.
    pub fn rows(&self) -> i16 {
        (self.under(self.deep / 2) as i16 - FIRST) / SIDING.shows
    }

    /// The four outer walls, from the front one on.
    pub fn walls(&self) -> [Wall; 4] {
        let [x, y] = FROM;
        Wall::around([FROM, [x + self.long, y + self.deep]], SIX)
    }

    /// Where more studs stand in an outer wall, two beside each inner one that meets it.
    pub fn tees(&self, wall: &Wall) -> Vec<[i16; 2]> {
        let all: Vec<i16> = match (wall.up > 0, wall.turn) {
            _ if self.joins => Vec::new(),
            // The sides of a room in front are nailed to some as well.
            (false, 0) => {
                let side = self.ell().map(|[from, _]| from + SIX);
                self.partitions().chain(side).collect()
            }
            (false, 2) => self.partitions().collect(),
            (true, turn) => vec![self.meets(turn)],
            _ => Vec::new(),
        };
        let beside = |at: i16| [at - FOUR - TWO, at];
        let from_right = |a: i16| wall.long - a - TWO;
        let all = all.into_iter().map(beside);
        all.map(|at| {
            if wall.turn < 2 {
                at
            } else {
                at.map(from_right)
            }
        })
        .collect()
    }

    /// Where the walls between the rooms are along the front, from their right sides, that
    /// of the kitchen first.
    pub fn partitions(&self) -> impl Iterator<Item = i16> {
        [Some(self.inner), (self.wing > 0).then_some(self.wing + SIX)]
            .into_iter()
            .flatten()
    }

    /// Those walls, and the way through each.
    pub fn within(&self) -> Vec<(Wall, Opening)> {
        let kitchen = if self.behind { self.deep - 1940 } else { 900 };
        let ways = [kitchen, 2400].map(|a| Opening {
            along: [a, a + 1040],
            up: [DECK, HEAD],
            lights: None,
        });
        let wall = |at| Wall::new([FROM[0] + at, FROM[1]], 1, self.deep, FOUR);
        self.partitions().map(wall).zip(ways).collect()
    }

    /// The wall before the kitchen.
    pub fn before_kitchen(&self) -> Wall {
        self.within()[0].0
    }

    /// From one face of the plasterboard to the other along the front, for each room, and
    /// the paint of its walls: the living room, the kitchen, and a bedroom.
    pub fn rooms(&self) -> Vec<([i16; 2], u8)> {
        let face = rooms::FACE;
        let mut all = vec![
            [self.wing + face, self.inner - FOUR - THIN],
            [self.inner + THIN, self.long - face],
        ];
        if self.wing > 0 {
            all.push([face, self.wing + SIX - FOUR - THIN]);
        }
        all.into_iter().zip(self.walls).collect()
    }

    /// The front door.
    pub fn door(&self) -> Opening {
        let from = self.inner - 2039;
        Opening {
            along: [from, from + Self::DOOR],
            up: [DECK, HEAD],
            lights: None,
        }
    }

    /// All that is open in the outer walls below the first ceiling.
    pub fn openings(&self) -> [Vec<Opening>; 4] {
        let window = |middle, wide, low, lights| self.window(middle, wide, low, lights);
        let common = |middle: i16| window(middle, 1000, 9, self.panes);
        let more = self.inner - self.wing - Self::PLAIN.inner;
        // A longer living room has a wide one.
        let wide = Opening {
            along: [900, 2500],
            ..window(0, 0, 9, [self.panes[0] + 2, self.panes[1]])
        };
        let mut front = vec![if more > 0 {
            wide
        } else {
            common(self.wing + 1200)
        }];
        front.extend([self.door(), common(self.inner + 2031)]);
        let from_right = |a: i16| self.long - a;
        let mut back = vec![common(2290), common(from_right(self.inner - 2509))];
        if more > 0 {
            back.push(common(from_right(2170)));
        }
        if self.wing > 0 {
            // Beside a cupboard.
            front.push(if self.ahead {
                let [from, _] = common(BEDROOM - 425).along;
                Opening {
                    along: [from, from + 1040],
                    up: [DECK, HEAD],
                    lights: None,
                }
            } else {
                common(BEDROOM - 425)
            });
        }
        let sink = window(self.sink(), 1200, 12, [self.panes[0] + 1, self.panes[1]]);
        [
            front,
            vec![sink],
            back,
            vec![if self.lift() > 0 {
                // Before the foot of the stairs.
                window(self.deep - 780, 600, 9, [2, self.panes[1]])
            } else {
                common(self.deep - 1900)
            }],
        ]
    }

    /// The same of the second storey. They are above those of the first where they can.
    pub fn above(&self) -> [Vec<Opening>; 4] {
        let common = |middle: i16| self.window(middle, 1000, 9, self.panes);
        let more = self.inner - Self::PLAIN.inner;
        let from_right = |a: i16| self.long - a;
        let mut back = vec![
            common(from_right(self.inner - 2509)),
            self.window(from_right(self.bath()[0] + 1660), 600, 14, [2, 1]),
        ];
        if more > 0 {
            back.push(common(from_right(2170)));
        }
        [
            vec![
                common(if more > 0 { 1700 } else { 1200 }),
                common(self.inner - 1509),
                common(self.inner + 2031),
            ],
            // Over the tub, and over the sink below.
            vec![common(1900), self.window(self.deep - 1500, 600, 14, [2, 1])],
            back,
            // Somebody on the stairs looks out of it.
            vec![common(self.deep - self.landing() + 900)],
        ]
    }

    /// A small window below each gable.
    pub fn gable(&self) -> Opening {
        Opening {
            up: [row(28), row(36) - 95],
            ..self.window(self.deep / 2, 600, 28, [2, 2])
        }
    }

    pub fn window(&self, middle: i16, wide: i16, low: i16, lights: [i16; 2]) -> Opening {
        Opening {
            along: [middle - wide / 2, middle + wide / 2],
            up: [row(low), HEAD],
            lights: Some(lights),
        }
    }

    /// The middle of the sink along the kitchen's wall.
    pub fn sink(&self) -> i16 {
        self.deep - 1802
    }

    /// From where to where the range is.
    pub fn range(&self) -> [i16; 2] {
        [self.deep - 3612, self.deep - 2852]
    }

    /// Where a table begins in the living room, below its front window.
    pub fn table(&self) -> [i16; 2] {
        let more = self.inner - self.wing - Self::PLAIN.inner;
        let stairs = if self.lift() > 0 { 900 } else { 0 };
        [self.wing + 700 + more / 3 + stairs, 1050]
    }

    /// The middle of the kitchen, where a lamp hangs over an island or a table.
    pub fn middle(&self) -> [i16; 2] {
        // Two can pass each other at an island, but benches need room at the range.
        let away = if self.dines { 1366 } else { 1456 };
        [self.inner + away, self.deep / 2 - 50]
    }

    /// The side of a table there.
    pub fn nook(&self) -> Wall {
        let [x, y] = self.middle();
        Wall::new([FROM[0] + x + 425, FROM[1] + y - 850], 1, 1700, FOUR)
    }

    /// The middle of the shelves for books along the wall before the kitchen.
    pub fn shelves(&self) -> i16 {
        // Where the way into the kitchen is not.
        if self.behind {
            1150
        } else {
            self.deep - 950
        }
    }
}

/// The middle of the bedroom along the front.
pub const BEDROOM: i16 = 1925;

/// Colours on wood: two that were there first, and those that are counted from [`CLAD`] on
/// for boards that lap and from [`COAT`] on for others.
const RED: u8 = 2;
const BLUE: u8 = 3;
const CREAM: u8 = 0;
const YELLOW: u8 = 1;
const SAGE: u8 = 2;
const SLATE: u8 = 3;
const GREY: u8 = 4;
const CHARCOAL: u8 = 5;
const GREEN: u8 = 6;
const OXBLOOD: u8 = 7;

/// What goes together: paints of the boards, of the door with the shutters, and shingles of
/// brown, black or red grains.
const OUTSIDE: [[u8; 3]; 9] = [
    [RED, BLUE, 0],
    [CLAD + CREAM, COAT + GREEN, 2],
    [CLAD + YELLOW, COAT + CHARCOAL, 1],
    [CLAD + SAGE, COAT + OXBLOOD, 0],
    [CLAD + SLATE, COAT + YELLOW, 1],
    [CLAD + GREY, COAT + OXBLOOD, 1],
    [CLAD + CHARCOAL, COAT + YELLOW, 1],
    [CLAD + GREEN, COAT + CREAM, 0],
    [CLAD + CREAM, COAT + SLATE, 1],
];

/// The same around bricks of each paint from [`FIRED`] on.
const BRICKED: [[u8; 3]; 5] = [
    [CLAD + SAGE, COAT + GREEN, 0],
    [CLAD + CREAM, COAT + CHARCOAL, 0],
    [CLAD + GREY, COAT + OXBLOOD, 1],
    [CLAD + CREAM, COAT + SLATE, 1],
    [CLAD + CHARCOAL, COAT + CHARCOAL, 1],
];

/// Paints of plasterboard are white, sage, and from 5 on cream, pale blue, clay and grey: of
/// the living room, the kitchen and the bedroom. With them go those of the cabinets.
type Within = ([u8; 3], [u8; 2]);
const WITHIN: [Within; 6] = [
    ([WHITE, 2, 6], [WHITE, BLUE]),
    ([5, WHITE, 2], [COAT + SAGE, STAIN]),
    ([WHITE, 6, 5], [WHITE, COAT + SLATE]),
    ([8, 5, WHITE], [COAT + SLATE, WHITE]),
    ([7, WHITE, 6], [COAT + CREAM, COAT + GREEN]),
    ([2, 5, 7], [STAIN, COAT + CREAM]),
];

/// Wool is red, cream or blue, and from 16 on moss, ochre or grey.
const CLOTH: [[u8; 3]; 6] = [
    [1, 2, 3],
    [3, 16, 2],
    [17, 18, 1],
    [2, 3, 17],
    [16, 2, 17],
    [2, 1, 2],
];

#[cfg(test)]
impl House {
    /// One of each shape that there is. What else one may have or not comes in turns.
    pub fn shapes() -> Vec<Self> {
        let mut all = Vec::new();
        for (wing, more, corner) in [
            (0, 0, Corner::Work),
            (0, 0, Corner::Bed),
            (0, 0, Corner::Desk),
            (0, 1, Corner::Work),
            (0, 1, Corner::Bed),
            (0, 1, Corner::Desk),
            (3, 0, Corner::Desk),
            (0, 0, Corner::Stairs),
            (0, 1, Corner::Stairs),
        ] {
            for i in 0..8 {
                let [wing, more] = [wing, more].map(|n| n * SHEET[1]);
                let bit = |k: usize| i & k > 0;
                let turn = all.len() / 8 + i;
                all.push(Self {
                    long: Self::PLAIN.long + wing + more,
                    deep: Self::PLAIN.deep + i16::from(bit(1)) * SHEET[1],
                    wing,
                    inner: Self::PLAIN.inner + wing + more,
                    mirrored: turn % 2 == 0,
                    behind: bit(2),
                    dines: bit(4) || corner == Corner::Stairs,
                    corner,
                    porch: turn % 3 > 0,
                    fenced: turn % 4 > 0,
                    shutters: turn % 5 > 1,
                    ..Self::PLAIN
                });
            }
        }
        let ahead = all.iter().filter(|house| house.wing > 0);
        let ahead: Vec<_> = ahead
            .map(|&house| Self {
                ahead: true,
                ..house
            })
            .collect();
        all.extend(ahead);
        all
    }
}
