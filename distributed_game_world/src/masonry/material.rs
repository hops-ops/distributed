//! What pieces are made of, and what holds them together. Strengths are what a
//! blow or a weight in the game meets. They keep the order of the real ones.
use super::Seat;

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
/// The paint of plasterboard that is old plaster on laths.
pub const LATHED: u8 = 3;
/// The paint of a round piece of clay that is hollow and open at its top, like a cup.
pub const POTTERY: u8 = 1;

impl Material {
    pub const ALL: [Self; 17] = [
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
/// Drums set on each other without mortar. Their weight holds them.
pub static DRY: Bond = bond(3e3, 6e3, 0.65, 12e6, 10.);
/// Blocks set dry on each other, with iron dowels between them. Those keep them
/// from sliding: nothing but its weight keeps a block from being lifted, and a
/// beam does not hang from what lies on it.
pub static DOWELS: Bond = bond(12e3, 120e3, 0.7, 12e6, 60.);
/// Blocks set dry beside each other, with iron cramps let into both.
pub static CRAMPS: Bond = bond(45e3, 120e3, 0.7, 12e6, 60.);
/// The big stones of a castle, with cramps set in lead and thin joints.
pub static LEAD: Bond = bond(100e3, 200e3, 0.7, 12e6, 60.);
/// Oak pegs through two timbers. They hold alike in every direction.
pub static PEGS: Bond = bond(420e3, 420e3, 0.3, 6e6, 900.);
/// Nails through a board or a stud. They slide out more easily than they shear.
pub static NAILS: Bond = bond(60e3, 110e3, 0.3, 6e6, 260.);
/// Screws every foot or so. The board tears before they let go.
pub static SCREWS: Bond = bond(30e3, 45e3, 0.3, 3e6, 90.);
/// A timber let into stone, or a board nailed down on it.
pub static NOTCH: Bond = bond(160e3, 160e3, 0.6, 1.4e6, 120.);
/// Slates, tiles and shingles hang on a nail or a hook. They shift a little, so
/// the roof does not lean on them.
pub static HOOK: Bond = Bond {
    stiff: 0.1,
    ..bond(14e3, 26e3, 0.5, 2e6, 14.)
};
/// Old plaster on its laths.
pub static KEYS: Bond = bond(30e3, 45e3, 0.3, 3e6, 200.);
/// The paper on a cracked sheet.
pub static PAPER: Bond = bond(60e3, 60e3, 0., 3e6, 800.);
/// Silicone, putty, or paper tape over a joint.
pub static PUTTY: Bond = bond(30e3, 30e3, 0.2, 2e6, 12.);
/// Wool, squeezed in between two others. It gives way, and carries only itself.
pub static WEDGED: Bond = Bond {
    stiff: 1e-3,
    ..bond(1.2e3, 1.2e3, 0.4, 1e6, 3.)
};
/// Iron let into stone or wood.
pub static BOLTS: Bond = bond(900e3, 900e3, 0.3, 20e6, 2500.);

impl Bond {
    /// Whether one piece could hang from the other by it. A dry stone only bears
    /// what lies on it.
    pub fn lifts(&self) -> bool {
        *self != DRY && *self != DOWELS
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
        Some(if [a, b].iter().any(|s| s.breaks() == Breaks::Flakes) {
            &KEYS
        } else if any(Glasswool) {
            &WEDGED
        } else if any(Glass) || any(Worktop) {
            &PUTTY
        } else if any(Iron) {
            &BOLTS
        } else if both(|m| m == Tile) && on_top {
            // One that covers the joint between two others.
            &HOOK
        } else if both(roofing) {
            return None;
        } else if roofing(a.material) || roofing(b.material) {
            &HOOK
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
            } else {
                &PEGS
            }
        } else if both(Material::is_wood) {
            &NAILS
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
            &LEAD
        } else if both(|m| matches!(m, Brick | Concrete)) {
            &CEMENT
        } else {
            &MORTAR
        })
    }
}
