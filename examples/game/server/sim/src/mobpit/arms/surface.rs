//! What a surface is made of, as a round meets it (ARMS-REQ-008). The room
//! reports it with every hit so each client marks, bursts and sounds it
//! alike. A collider carries its tag in its user data; anything untagged
//! reads as stone. Flight (ARMS-REQ-016) adds a thickness to the same tag.

/// The six things a round can strike, as the reported byte.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Stuff {
    /// Masonry, concrete, rock, and anything not tagged.
    #[default]
    Stone = 0,
    Metal = 1,
    Wood = 2,
    /// The land and anything dug from it.
    Earth = 3,
    Water = 4,
    /// A body.
    Flesh = 5,
}

impl Stuff {
    pub const ALL: [Stuff; 6] = [
        Stuff::Stone,
        Stuff::Metal,
        Stuff::Wood,
        Stuff::Earth,
        Stuff::Water,
        Stuff::Flesh,
    ];

    /// From the reported byte: an unknown value is stone.
    pub fn from_byte(b: u8) -> Self {
        Self::ALL.get(usize::from(b)).copied().unwrap_or_default()
    }
}

/// A tagged surface. Small and `Copy` so a collider can carry it.
/// `thickness`: the millimetres of `stuff` a round crosses passing through the
/// piece (a crate's two boards, a sheet's skin), or 0 for a piece no round
/// passes (solid, or too thick): ARMS-REQ-016, `ballistics::cost`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Surface {
    pub stuff: Stuff,
    pub thickness: u16,
}

impl Surface {
    pub const fn new(stuff: Stuff) -> Self {
        Surface {
            stuff,
            thickness: 0,
        }
    }

    /// A piece a round may pass through: `mm` of `stuff` to cross.
    pub const fn thin(stuff: Stuff, mm: u16) -> Self {
        Surface {
            stuff,
            thickness: mm,
        }
    }
}
