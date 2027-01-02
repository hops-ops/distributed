//! What pieces are made of, and what holds them together. Strengths are what a
//! blow or a weight in the game meets. They keep the order of the real ones.
use super::{Form, Seat};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Material {
    /// Soft and quick to dress: most of an old wall.
    Sandstone,
    /// Hard: corners, stones that bind a wall, and its coping.
    Granite,
    /// Timbers and boards of old houses.
    Oak,
    /// Large dressed blocks.
    Limestone,
    Marble,
    Brick,
    Concrete,
    /// Granite sawn to a slab and polished.
    Worktop,
    /// Sawn lumber: studs, joists, rafters, siding, floors.
    Pine,
    /// Sheets that brace a wall, a floor or a roof.
    Plywood,
    /// Gypsum between two sheets of paper.
    Plasterboard,
    /// Batts between the studs.
    Glasswool,
    Glass,
    Slate,
    /// Fired clay on a roof.
    Tile,
    /// Asphalt on a roof.
    Shingle,
    Iron,
    /// Fired and glazed: cups, plates and jars. Most of it is hollow.
    Ceramic,
    /// Sheets of metal, drawn into pots, tins and bins.
    Tin,
    /// Books, newspapers, cartons and bags.
    Paper,
    /// Fruit and bread.
    Food,
    /// What grows in a pot.
    Leaf,
    /// Concrete that was cast around bars of steel. It cracks, and hangs on them.
    Reinforced = 24,
    /// Rolled to beams, angles, bars and sheets. It folds.
    Steel = 25,
}

/// How something comes apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breaks {
    /// Into a few large parts, and chips.
    Chunks,
    /// Along its grain.
    Splinters,
    /// All of it at once, into shards.
    Shatters,
    /// To dust where it is hit. Cracks run from there to its edges, and paper holds
    /// what is between them.
    Crumbles,
    /// Off what it was laid on, in plates.
    Flakes,
    /// It tears and never cracks.
    Tears,
    /// It bends for good where it is asked for too much, and is cut only where it
    /// is hit.
    Folds,
}

pub struct Traits {
    /// kg/m³
    pub density: f32,
    /// Work that opens a crack through it (J/m²), along the grain if it has
    /// one.
    pub toughness: f32,
    /// How much more a crack across the grain takes than one along it.
    pub grain: f32,
    /// Stress at which it snaps when it bends (Pa), along the grain.
    pub bends: f32,
    pub breaks: Breaks,
    /// About how large its voxels are across and along the grain (mm).
    pub voxel: [i16; 2],
}

/// The paint of glass that shines in the evening.
pub const LIT: u8 = 1;
/// The paints of pine that is a log in its bark, of one that is on fire, and of
/// old brown boards.
pub const BARK: u8 = 8;
pub const BURNING: u8 = 9;
pub const AGED: u8 = 10;
/// Of oak: posts and beams that were cut for each other.
pub const SQUARED: u8 = 1;
/// Of wood: bare planks and sheets that only cover a frame, with a few nails each. They give
/// a little, and leave the weight to the frame.
pub const DECKING: u8 = 16;
/// The first paint of boards that lap on a house, and of its doors, shutters and
/// cabinets, in eight colours each.
pub const CLAD: u8 = 32;
pub const COAT: u8 = 40;
/// The paint of bricks out of a factory: this many times 1 to 5 for several browns, red,
/// almost black, buff, and white paint on them.
pub const FIRED: u8 = 16;
/// Paints of marble: white without veins, for a statue, and one that has a spiral
/// cut into its ends. What is fluted and has none has the number of its flutes.
pub const STATUARY: u8 = 1;
pub const VOLUTE: u8 = 2;
/// The paint of plasterboard that is old plaster on laths.
pub const LATHED: u8 = 3;
/// Added to the paint of something round that is hollow and open at its top, like
/// a cup.
pub const VESSEL: u8 = 128;
/// Of iron and of tin: black and white enamel, brushed steel, chrome, brass,
/// copper, and the dial of a clock. From the last one on they are lacquered, with
/// a label.
pub const CLEAN: u8 = 1;
pub const ENAMEL: u8 = 2;
pub const STEEL: u8 = 3;
pub const CHROME: u8 = 4;
pub const BRASS: u8 = 5;
pub const COPPER: u8 = 6;
pub const DIAL: u8 = 7;
pub const LACQUER: u8 = 8;
/// Cast iron with a coat of black paint, like a railing, a column or a drainpipe.
pub const PAINTED: u8 = 64;
/// Old bronze, green with age.
pub const BRONZE: u8 = 65;
/// Iron out of the forge that stood in the rain. What is hollow is full of coals.
pub const COALS: u8 = 72;
/// Of slate: sawn and honed for a floor, with mortar around it.
pub const HONED: u8 = 1;
/// Leaf of gold, on the letters over a shop.
pub const GILT: u8 = 66;
/// Of tin, bent out of sheets with a white coat: a pipe for the rain, and a gutter, which
/// got dirty.
pub const COATED: [u8; 2] = [64, 65];
/// Of tin: the shade of a lamp, which hangs, and from the last one on drums that
/// had different colours once.
pub const SHADE: u8 = 12;
pub const DRUM: u8 = 13;
/// Of glass: a pane that nobody washed for long, that of a stove with a fire in it, and a
/// window with no lamp behind it.
pub const GRIME: u8 = 8;
pub const FIRESIDE: u8 = 9;
pub const UNLIT: u8 = 10;

impl Material {
    pub const ALL: [Self; 24] = [
        Self::Sandstone,
        Self::Granite,
        Self::Oak,
        Self::Limestone,
        Self::Marble,
        Self::Brick,
        Self::Concrete,
        Self::Worktop,
        Self::Pine,
        Self::Plywood,
        Self::Plasterboard,
        Self::Glasswool,
        Self::Glass,
        Self::Slate,
        Self::Tile,
        Self::Shingle,
        Self::Iron,
        Self::Ceramic,
        Self::Tin,
        Self::Paper,
        Self::Food,
        Self::Leaf,
        Self::Reinforced,
        Self::Steel,
    ];

    pub const fn traits(self) -> &'static Traits {
        use Breaks::*;
        macro_rules! row {
            ($density:expr, $toughness:expr, $grain:expr, $bends:expr, $breaks:expr, $voxel:expr) => {
                &Traits {
                    density: $density,
                    toughness: $toughness,
                    grain: $grain,
                    bends: $bends,
                    breaks: $breaks,
                    voxel: $voxel,
                }
            };
        }
        match self {
            Self::Sandstone => row!(2250., 110., 1., 5e6, Chunks, [70, 70]),
            Self::Granite => row!(2650., 280., 1., 14e6, Chunks, [70, 70]),
            Self::Oak => row!(720., 150., 20., 60e6, Splinters, [70, 70]),
            Self::Limestone => row!(2350., 130., 1., 7e6, Chunks, [90, 90]),
            Self::Marble => row!(2700., 170., 1., 11e6, Chunks, [90, 90]),
            Self::Brick => row!(1900., 70., 1., 4e6, Chunks, [37, 37]),
            Self::Concrete => row!(2400., 160., 1., 5e6, Chunks, [90, 90]),
            Self::Worktop => row!(2700., 240., 1., 14e6, Chunks, [60, 60]),
            Self::Pine => row!(480., 70., 22., 40e6, Splinters, [25, 90]),
            Self::Plywood => row!(600., 700., 1.5, 30e6, Splinters, [110, 110]),
            Self::Plasterboard => row!(720., 40., 1., 3e6, Crumbles, [100, 100]),
            Self::Glasswool => row!(24., 12., 1., 1e4, Tears, [90, 90]),
            Self::Glass => row!(2500., 9., 1., 30e6, Shatters, [60, 60]),
            Self::Slate => row!(2800., 60., 1., 30e6, Chunks, [60, 60]),
            Self::Tile => row!(2000., 60., 1., 9e6, Chunks, [55, 55]),
            Self::Shingle => row!(1100., 260., 1., 5e6, Tears, [90, 90]),
            Self::Iron => row!(7800., 1e6, 1., 250e6, Tears, [40, 40]),
            Self::Ceramic => row!(1100., 12., 1., 20e6, Shatters, [22, 22]),
            Self::Tin => row!(600., 4e4, 1., 100e6, Tears, [25, 25]),
            Self::Paper => row!(650., 6e3, 1., 5e6, Tears, [30, 30]),
            Self::Food => row!(700., 60., 1., 1e6, Crumbles, [20, 20]),
            Self::Leaf => row!(300., 300., 1., 10e6, Tears, [40, 40]),
            // Bars take the pull that would snap the concrete.
            Self::Reinforced => row!(2400., 160., 1., 10e6, Chunks, [100, 100]),
            Self::Steel => row!(7800., 8e4, 1., 250e6, Folds, [80, 120]),
        }
    }

    /// Whether masons lay it, in rows and in mortar.
    pub const fn is_stone(self) -> bool {
        matches!(
            self,
            Self::Sandstone
                | Self::Granite
                | Self::Limestone
                | Self::Marble
                | Self::Brick
                | Self::Concrete
        )
    }

    /// Whether nails hold in it.
    pub const fn is_wood(self) -> bool {
        matches!(self, Self::Oak | Self::Pine | Self::Plywood)
    }
}

/// What holds two pieces together where they touch.
#[derive(Debug, PartialEq)]
pub struct Bond {
    /// Pull that parts it (Pa).
    pub tension: f32,
    /// Shear that it takes without any pressure (Pa).
    pub cohesion: f32,
    /// More shear per unit of pressure.
    pub friction: f32,
    /// Pressure that crushes it (Pa).
    pub crush: f32,
    /// Work that parts it (J/m²).
    pub toughness: f32,
    /// How stiff it is, as a part of the others.
    pub stiff: f32,
}

const fn bond(tension: f32, cohesion: f32, friction: f32, crush: f32, toughness: f32) -> Bond {
    Bond {
        tension,
        cohesion,
        friction,
        crush,
        toughness,
        stiff: 1.,
    }
}

/// Old lime mortar. It hardly holds against a pull.
pub static MORTAR: Bond = bond(22e3, 32e3, 0.6, 1.4e6, 26.);
/// What younger brickwork is laid in.
pub static CEMENT: Bond = bond(60e3, 90e3, 0.7, 6e6, 34.);
/// The same between a frame that was poured and the blocks that fill it, which
/// leave the weight to it.
pub static INFILL: Bond = Bond {
    stiff: 0.03,
    ..bond(60e3, 90e3, 0.7, 6e6, 34.)
};
/// Drums set on each other without mortar. Their weight holds them.
pub static DRY: Bond = bond(3e3, 6e3, 0.65, 12e6, 10.);
/// What somebody put down. It lies there as long as something is under it, and any
/// blow takes it away. It is so light that the search for the balance ends before
/// it knows what weighs on it, so that is never too much.
pub static LAID: Bond = bond(1e6, 1e6, 0.5, 12e6, 4.);
/// Blocks set dry on each other, with iron dowels between them. Those keep them
/// from sliding: nothing but its weight keeps a block from being lifted, and a
/// beam does not hang from what lies on it.
pub static DOWELS: Bond = bond(12e3, 120e3, 0.7, 12e6, 60.);
/// Blocks set dry beside each other, with iron cramps let into both.
pub static CRAMPS: Bond = bond(45e3, 120e3, 0.7, 12e6, 60.);
/// The big stones of a castle, with cramps set in lead and thin joints.
pub static LEAD: Bond = bond(100e3, 200e3, 0.7, 12e6, 60.);
/// The same between two stones beside each other in a ring. There are cramps at both
/// edges of these joints, as a ring with nothing on it wants to open at its top.
pub static RING: Bond = bond(250e3, 300e3, 0.7, 12e6, 60.);
/// Oak pegs through two timbers, and what stands deep in a pot. They hold alike in
/// every direction.
pub static PEGS: Bond = bond(420e3, 420e3, 0.3, 6e6, 900.);
/// The same where one timber was cut to stand on another: it hardly sinks.
pub static TENON: Bond = Bond {
    stiff: 10.,
    ..bond(420e3, 420e3, 0.3, 6e6, 900.)
};
/// Nails through a board or a stud. They slide out more easily than they shear.
pub static NAILS: Bond = bond(60e3, 110e3, 0.3, 6e6, 260.);
/// A few of them through a plank, which gives when what it is nailed to sinks.
pub static SPIKES: Bond = Bond {
    stiff: 0.05,
    ..bond(60e3, 110e3, 0.3, 6e6, 260.)
};
/// Screws every foot or so. The board tears before they let go.
pub static SCREWS: Bond = bond(30e3, 45e3, 0.3, 3e6, 90.);
/// A timber let into stone, or a board nailed down on it.
pub static NOTCH: Bond = bond(160e3, 160e3, 0.6, 1.4e6, 120.);
/// Strips of steel from sheets on a frame to the bricks in front. They bend up and down, so
/// that each of the two carries only itself.
pub static TIES: Bond = Bond {
    stiff: 0.12,
    ..bond(60e3, 60e3, 0.6, 1.4e6, 60.)
};
/// Slates, tiles and shingles hang on a nail or a hook. They shift a little, so
/// the roof does not lean on them.
pub static HOOK: Bond = Bond {
    stiff: 0.1,
    ..bond(14e3, 26e3, 0.5, 2e6, 14.)
};
/// The same nails in a thin board, which gives more than a batten does. On a steep
/// roof the upper rows would pull themselves off otherwise. Each shingle has four, and
/// tar below its edge, so that a blast does not clear a whole roof.
pub static TACKS: Bond = Bond {
    stiff: 0.05,
    toughness: 60.,
    ..HOOK
};
/// Old plaster on its laths.
pub static KEYS: Bond = bond(30e3, 45e3, 0.3, 3e6, 200.);
/// The paper on a cracked sheet.
pub static PAPER: Bond = bond(60e3, 60e3, 0., 3e6, 800.);
/// Silicone, putty, or paper tape over a joint.
pub static PUTTY: Bond = bond(30e3, 30e3, 0.2, 2e6, 12.);
/// The same around a pane in a frame of steel, which moves more than that bears.
pub static GLAZED: Bond = Bond {
    stiff: 1e-2,
    ..bond(30e3, 30e3, 0.2, 2e6, 12.)
};
/// Wool, squeezed in between two others. It gives way, and carries only itself.
pub static WEDGED: Bond = Bond {
    stiff: 1e-3,
    ..bond(1.2e3, 1.2e3, 0.4, 1e6, 3.)
};
/// Iron let into stone or wood.
pub static BOLTS: Bond = bond(900e3, 900e3, 0.3, 20e6, 2500.);
/// Concrete poured onto concrete, with bars through both. It breaks beside such a
/// joint before it breaks there.
pub static CAST: Bond = bond(20e6, 20e6, 0.8, 60e6, 9e3);
/// Rivets through two members of steel.
pub static RIVETS: Bond = bond(60e6, 60e6, 0.3, 250e6, 16e3);
/// Hooks around a purlin, with a washer on the sheet, or what a gutter hangs in. They shift,
/// so that a sheet carries only itself.
pub static CLIPS: Bond = Bond {
    stiff: 1e-3,
    ..bond(90e3, 90e3, 0.3, 20e6, 900.)
};

impl Bond {
    /// Whether one piece could hang from the other by it. A dry stone only bears
    /// what lies on it.
    pub fn lifts(&self) -> bool {
        ![&DRY, &DOWELS, &LAID].contains(&self)
    }

    /// Between two pieces that touch: one lies on the other, or not. Nothing
    /// holds timbers that only lie side by side.
    pub(super) fn between(
        a: &Seat,
        b: &Seat,
        on_top: bool,
        side_by_side: bool,
    ) -> Option<&'static Self> {
        use Material::*;
        let any = |m: Material| a.material == m || b.material == m;
        let both = |is: fn(Material) -> bool| is(a.material) && is(b.material);
        let roofing = |m: Material| matches!(m, Slate | Tile | Shingle);
        // A spoon or an apple in its pot or bowl.
        let within = |a: &Seat, b: &Seat| a.paint & VESSEL != 0 && b.form.is_round();
        let ware = both(|m| m == Ceramic) || both(|m| m == Tin);
        let coated = |s: &Seat| s.material == Tin && COATED.contains(&s.paint);
        Some(if both(|m| m == Leaf) {
            return None;
        } else if any(Leaf) {
            &PEGS
        } else if any(Glasswool) {
            &WEDGED
        } else if coated(a) || coated(b) {
            &CLIPS
        } else if ware && !on_top {
            // A handle or a spout is one with what it is on.
            &BOLTS
        } else if (a.is_loose() || b.is_loose()) && on_top {
            if within(a, b) || within(b, a) {
                &PEGS
            } else {
                &LAID
            }
        } else if a.is_loose() || b.is_loose() {
            return None;
        } else if any(Glass) && any(Steel) {
            &GLAZED
        } else if [a, b].iter().any(|s| s.breaks() == Breaks::Flakes) {
            &KEYS
        } else if any(Glass) || any(Worktop) {
            &PUTTY
        } else if both(|m| m == Steel) {
            match (a.is_tin(), b.is_tin()) {
                (true, true) => return None,
                (false, false) => &RIVETS,
                _ => &CLIPS,
            }
        } else if [(a, b), (b, a)]
            .iter()
            .any(|(a, b)| a.is_tin() && b.material.is_wood())
        {
            &CLIPS
        } else if any(Iron) || any(Steel) {
            &BOLTS
        } else if both(|m| m == Reinforced) {
            &CAST
        } else if both(|m| m == Tile) && on_top {
            // One that covers the joint between two others.
            &HOOK
        } else if both(roofing) {
            return None;
        } else if roofing(a.material) || roofing(b.material) {
            let thin = |s: &Seat| !roofing(s.material) && s.size.iter().any(|&v| v < 30);
            if thin(a) || thin(b) {
                &TACKS
            } else {
                &HOOK
            }
        } else if any(Plasterboard) {
            if both(|m| m == Plasterboard) {
                &PUTTY
            } else {
                &SCREWS
            }
        } else if both(|m| m == Oak) {
            if side_by_side {
                return None;
            }
            if a.is_board() || b.is_board() {
                &NAILS
            } else if on_top && a.paint == SQUARED && b.paint == SQUARED {
                &TENON
            } else {
                &PEGS
            }
        } else if both(Material::is_wood) {
            if [a, b].iter().any(|s| s.paint == DECKING) {
                &SPIKES
            } else {
                &NAILS
            }
        } else if any(Brick) && any(Plywood) {
            &TIES
        } else if a.material.is_wood() || b.material.is_wood() {
            &NOTCH
        } else if both(|m| m == Marble) {
            if on_top && (a.form.is_round() || b.form.is_round()) {
                &DRY
            } else if on_top {
                &DOWELS
            } else {
                &CRAMPS
            }
        } else if any(Limestone) && both(Material::is_stone) {
            let bent = |s: &Seat| matches!(s.form, Form::Arc { .. });
            if bent(a) && bent(b) && !on_top {
                &RING
            } else {
                &LEAD
            }
        } else if any(Reinforced) && both(|m| matches!(m, Brick | Concrete | Reinforced)) {
            &INFILL
        } else if both(|m| matches!(m, Brick | Concrete)) {
            &CEMENT
        } else {
            &MORTAR
        })
    }
}
