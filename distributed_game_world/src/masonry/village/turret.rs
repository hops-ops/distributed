//! A watch turret: walls of rubble, and on beams across them a gallery of oak
//! behind boards, which reaches out on all sides below a roof that comes to a point.
use super::framed::{Fill, Framed, SILL};
use super::joinery::Place;
use super::pyramid::Pyramid;
use super::roof::Cover;
use super::rubble::{Opening, Rubble};
use super::*;
use Material::Oak;

/// How high the door is, in cells.
const DOOR: i16 = 27;
/// Half of how wide it is.
const JAMB: i16 = 4;
/// How thick the beams are (mm).
const BEAM: i16 = 180;

pub fn turret(yard: &mut Yard, village: Village) {
    let side = village.size[0] * MM;
    // How far the gallery reaches out, and how thick the walls are, in cells.
    let [out, thick] = if village.size[0] < 36 { [3, 4] } else { [4, 5] };
    let within = village.size[0] - 2 * out;
    let top = if within > 26 { 48 } else { 44 };
    let middle = within / 2;
    let slit = |wall, low| Opening {
        wall,
        along: [middle - 1, middle + 1],
        up: [low, low + 8],
    };
    let openings = [
        Opening {
            wall: 0,
            along: [middle - JAMB, middle + JAMB],
            // It stands on a slab that ties the walls beside it.
            up: [FLOOR, DOOR],
        },
        slit(1, 18),
        slit(2, 28),
        slit(3, 24),
    ];
    yard.beside([f32::from(out) * CELL; 2], |yard| {
        yard.rubble(
            &Rubble {
                size: [within; 2],
                thick,
                openings: &openings,
                top,
                timbers: &[],
                stone: stone(village.region),
            },
            |_| false,
        );
        yard.door(
            Place {
                size: [within * MM; 2],
                thick: thick * MM,
                deep: thick * MM,
            },
            &openings[0],
        );
    });

    // Two of the beams lie along the walls on the left and the right.
    let low = top * MM;
    let over = (out * MM) + thick * MM / 2;
    let n = (side - 2 * over) / 900 + 1;
    for i in 0..=n {
        let x = over + i * ((side - 2 * over) / n);
        let seat = [[x - BEAM / 2, 0, low], [x + BEAM / 2, side, low + BEAM]];
        yard.put(0, seat, Oak).paint = GREY;
    }
    let size = [side; 2];
    let floor = yard.platform(size, &[SILL / 2, side / 2, side - SILL / 2], low + BEAM);
    let top = yard.framed(&Framed {
        size,
        floor,
        courses: 10,
        fill: Fill::Loops,
        door: false,
        lights: false,
    });
    let roof = Pyramid {
        at: [side / 2; 2],
        half: side / 2,
        top,
        rise: 1.15,
        open: 0,
        eaves: 330,
        timber: 110,
        cover: Cover::flat(village.region),
    };
    yard.frame(&roof);
    yard.cover(&roof.slopes(), roof.eaves, &roof.cover);
    yard.corners(&roof);
    yard.finial(&roof);
}
