//! A house of one room, with its door in the long front.
use super::joinery::{Place, DEEP};
use super::roof::{couples, timber, Coping, Cover, Laid, Roof};
use super::rubble::{Opening, Rubble, Stack, BREAST, LINTEL};
use super::{cabin::cabin, *};
use Material::{Granite, Sandstone, Slate, Tile};

/// Tops of the door and the windows, and how high these are.
pub const HEAD: i16 = 30;
const LIGHT: i16 = 9;

const SLAB: i16 = 65;

pub fn house(yard: &mut Yard, village: Village) {
    if village.region == Region::Forest {
        return cabin(yard, village);
    }
    let [mut long, deep] = village.size;
    let hearth = 3 * usize::from(yard.chance() < 0.5);
    // Where it is dry the roof covers the gables, and the chimney is outside.
    let coped = village.region != Region::Steppe;
    if !coped {
        long -= BREAST;
        if hearth == 0 {
            yard.shift(BREAST * MM);
        }
    }
    let size = [long, deep];
    let thick = if deep < 45 { 5 } else { 6 };
    let (stone, rise, cover) = match village.region {
        Region::Highlands => (
            Granite,
            0.95,
            Cover {
                laid: Laid::Flat,
                what: Slate,
                tall: 420,
                shows: 180,
                thick: 7,
                wide: [180, 330],
            },
        ),
        Region::Steppe => (
            Sandstone,
            0.5,
            Cover {
                laid: Laid::Pipes,
                what: Tile,
                tall: 420,
                shows: 330,
                thick: 14,
                wide: [170, 230],
            },
        ),
        _ => (
            Sandstone,
            0.95,
            Cover {
                laid: Laid::Flat,
                what: Tile,
                tall: 330,
                shows: 140,
                thick: 14,
                wide: [190, 230],
            },
        ),
    };
    let mm = size.map(|v| v * MM);
    let top = HEAD + LINTEL;
    let wall = thick * MM;
    let roof = Roof {
        size: mm,
        top: top * MM,
        rise,
        couples: couples([wall, mm[0] - wall]),
        // Coped gables would lean on it if it touched them.
        over: if coped {
            [wall + 38, mm[0] - wall - 38]
        } else {
            [-20, mm[0] + 20]
        },
        eaves: 170,
        timber: timber(deep, rise),
        cover,
    };

    let openings = openings(yard, size, thick);

    // Coped gables are higher than the roof, and one carries the chimney.
    let middle = 0.5 * f32::from(mm[1]);
    // The other one ends above the ridge.
    let peak = roof.peak() / MM + 1;
    let (stack, stub) = (5 * MM - (deep % 2) * MM / 2, 2 * MM - (deep % 2) * MM / 2);
    let smoke = peak + 9;
    let slabs = cover.top() + 12;
    let timbers = roof.timbers();
    let walls = Rubble {
        size,
        thick,
        openings: &openings,
        top,
        timbers: &timbers,
        stone,
    };
    let left = if hearth == 0 { stack } else { stub };
    let right = if hearth == 0 { stub } else { stack };
    yard.rubble(&walls, |p| {
        let [x, y, z] = p;
        let gable = [x, f32::from(mm[0]) - x].map(|d| d < f32::from(thick * MM));
        if !coped || !gable[0] && !gable[1] {
            // No corner of a stone looks through the boards.
            return roof.below(p) > 45.;
        }
        let half = if gable[0] { left } else { right };
        let high = if half == stack { smoke } else { peak };
        if (y - middle).abs() < f32::from(half) {
            z < f32::from(high * MM)
        } else {
            roof.below(p) > -f32::from(slabs)
        }
    });

    let place = Place {
        size: mm,
        thick: wall,
        deep: DEEP,
    };
    yard.door(place, &openings[0]);
    for opening in &openings[1..] {
        yard.window(place, opening);
    }
    flags(yard, size, thick, &openings[0]);

    let slopes = yard.deck(&roof);
    yard.cover(&roof.slopes(), roof.eaves, &roof.cover);
    yard.ridge(&roof);
    if coped {
        for (half, across) in [
            (left, [-35, wall + 70]),
            (right, [mm[0] - wall - 70, mm[0] + 35]),
        ] {
            let coping = Coping {
                over: slabs,
                thick: SLAB,
                middle: 2 * half,
            };
            yard.coping(slopes, &roof, &coping, across);
            let middle = mm[1] / 2;
            let high = if half == stack { smoke } else { peak } * MM;
            let block = [
                [across[0], middle - half - 35, high],
                [across[1], middle + half + 35, high + SLAB],
            ];
            yard.put(0, block, Material::Limestone);
            if half == stack {
                let x = if across[0] < 0 {
                    wall / 2
                } else {
                    mm[0] - wall / 2
                };
                let pot = [
                    [x - 110, middle - 110, high + SLAB],
                    [x + 110, middle + 110, high + SLAB + 420],
                ];
                let pot = yard.put(0, pot, Tile);
                pot.paint = VESSEL;
                pot.form = Form::Round {
                    profile: &POT,
                    flutes: 0,
                };
            }
        }
    } else {
        let stack = Stack {
            middle: deep / 2,
            wide: 18,
            breast: HEAD - 6,
            top: smoke,
            stone,
        };
        yard.stack(&stack, (hearth != 0).then_some(long));
    }
    yard.plan.halls.push(Hall {
        frame: 0,
        from: [wall, wall, FLOOR * MM],
        to: [
            mm[0] - wall,
            mm[1] - wall,
            roof.level(f32::from(wall)) as i16,
        ],
        pitch: rise,
        between: None,
        ahead: None,
    });
}

/// The door is beside the middle of the front, and there are windows wherever
/// there is room for one.
pub fn openings(yard: &mut Yard, [long, _]: [i16; 2], thick: i16) -> Vec<Opening> {
    let half = long / 2;
    let door = yard.roll([thick + 4, half - 10]);
    let mut openings = vec![Opening {
        wall: 0,
        along: [door, door + 13],
        up: [0, HEAD],
    }];
    for (wall, from, to) in [
        (0, door + 20, long - thick - 12),
        (0, thick + 4, door - 18),
        (1, half - 8, half),
    ] {
        if from <= to {
            let from = yard.roll([from, to]);
            openings.push(Opening {
                wall,
                along: [from, from + 8],
                up: [HEAD - LIGHT, HEAD],
            });
        }
    }
    openings
}

static POT: [[f32; 2]; 5] = [[0., 1.], [0.1, 0.92], [0.15, 0.8], [0.88, 0.7], [1., 0.86]];

/// Large flat stones between the walls, and one in the door.
fn flags(yard: &mut Yard, [long, deep]: [i16; 2], thick: i16, door: &Opening) {
    let flag = |yard: &mut Yard, at: [i16; 2], to: [i16; 2]| {
        let size = [to[0] - at[0], to[1] - at[1], FLOOR];
        yard.add(Seat::rough([at[0], at[1], 0], size, Granite));
    };
    flag(yard, [door.along[0], 0], [door.along[1], thick]);
    let mut before = Vec::new();
    for y in yard
        .lengths([thick, deep - thick], [6, 9], &[], 0)
        .windows(2)
    {
        let ends = yard.lengths([thick, long - thick], [6, 9], &before, 2);
        for x in ends.windows(2) {
            flag(yard, [x[0], y[0]], [x[1], y[1]]);
        }
        before = ends;
    }
}
