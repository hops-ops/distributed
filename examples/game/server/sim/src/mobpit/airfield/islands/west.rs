//! Between Kestrel and the Coppercross market. All distances are in
//! airfield metres, positive east and north. Runway aprons include a
//! flattened margin one survey cell wider than the paved surface.
use std::cell::RefCell;

use crate::mobpit::{city, ROOM_SIZE};

use super::{fade, noise, shelf, terrace, Building};

pub const BREAKWATER: [f32; 4] = [-8550., 855., -8118., 873.];
pub const BREAKWATER_DECK: f32 = 9.;
pub const COPPERCROSS: [f32; 4] = [-16686., 1609., -15966., 1631.];
pub const TAXI: [f32; 4] = [-16330., 1631., -16310., 1671.];
pub const RAMP: [f32; 4] = [-16414., 1668., -16226., 1712.];
pub const PAD: [f32; 3] = [-16366., 1689., DECK];
pub const DECK: f32 = 16.;
pub const TERMINAL: Building = Building {
    center: [-16320., 1723.],
    half: [22., 9.],
    height: 8.4,
};
pub const BEACON: Building = Building {
    center: [-8360., 901.],
    half: [0.72, 0.72],
    height: 27.,
};
pub const HUB: (i32, i32) = (20, -60);
pub const MARKET: [f32; 2] = [
    (HUB.0 - super::super::ROOM.0) as f32 * crate::mobpit::ROOM_SIZE,
    (HUB.1 - super::super::ROOM.1) as f32 * crate::mobpit::ROOM_SIZE,
];

/// An exterior is tied to the actual shop or hall, including its turn,
/// dimensions and gallery. Interior navigation belongs to the city rooms.
#[derive(Clone, Copy)]
pub struct Lot {
    pub shell: Building,
    pub building: city::Building,
}

fn survey(seed: u32) -> Vec<Lot> {
    let mut lots = Vec::new();
    for i in -2..=2 {
        for j in -2..=2 {
            for building in city::buildings(seed, (HUB.0 + i, HUB.1 + j)) {
                let center = [
                    MARKET[0] + i as f32 * ROOM_SIZE + building.center[0],
                    MARKET[1] + j as f32 * ROOM_SIZE + building.center[1],
                ];
                let [x, y] = building.point(building.width, building.depth);
                let half = [
                    (x - building.center[0]).abs(),
                    (y - building.center[1]).abs(),
                ];
                let shell = Building {
                    center,
                    half,
                    height: building.roof() + 0.44,
                };
                lots.push(Lot { shell, building });
            }
        }
    }
    lots
}

/// Nearby collision probes share the survey. Don't evaluate the city's
/// site selection for pilots who are still on the other side of the sea.
pub fn district<R>(seed: u32, visit: impl FnOnce(&[Lot]) -> R) -> R {
    thread_local! {
        static PORT: RefCell<Option<(u32,Vec<Lot>)>> = const { RefCell::new(None) };
    }
    PORT.with(|port| {
        let mut cache = port.borrow_mut();
        if cache.as_ref().is_some_and(|(key, _)| *key != seed) {
            *cache = None;
        }
        let (_, lots) = cache.get_or_insert_with(|| (seed, survey(seed)));
        visit(lots)
    })
}

pub fn near_market(x: f32, y: f32, r: f32) -> bool {
    (x - MARKET[0]).abs().max((y - MARKET[1]).abs()) < 2.5 * ROOM_SIZE + r
}

pub(super) fn cleared(x: f32, y: f32) -> bool {
    (-16860. ..-15760.).contains(&x) && (1532. ..1712.).contains(&y)
        || (-9180. ..-7550.).contains(&x) && (794. ..949.).contains(&y)
        || (x - MARKET[0]).abs() < 155. && (y - MARKET[1]).abs() < 167.
        || noise(497, x, y, 178.) < if x > -14800. { 0.45 } else { 0.29 }
}

pub(super) fn post(seed: u32, x: f32, y: f32) -> f32 {
    // Landing bands, terminal, market district and service roads.
    let relay = terrace(x, y, [-8640., 816., -8046., 930.], 144.);
    if relay == 1. {
        return BREAKWATER_DECK;
    }
    let port = terrace(x, y, [-16740., 1566., -15912., 1674.], 132.).max(terrace(
        x,
        y,
        [-16488., 1650., -16164., 1980.],
        96.,
    ));
    if port == 1. {
        return DECK;
    }
    let large = noise(seed, x, y, 463.);
    let medium = noise(seed, x + 41., y, 159.);
    let fine = noise(seed, x, y, 58.);
    let u = x + (medium - 0.5) * 139. + (fine - 0.5) * 32.;
    let v = y + (large - 0.5) * 202. + (fine - 0.5) * 43.;
    // Long, oblique watersheds define the summits. Small rock noise
    // cuts ravines without turning every 54 m cell into a separate peak.
    let fault = noise(seed, x + y * 0.34, y * 0.78 - x * 0.22, 679.);
    let folded = 1. - (1.48 * fault + 0.52 * large - 1.).abs();
    let ridge = 0.18 + 0.70 * folded * folded + 0.14 * medium + 0.034 * fine;
    let channels = (large * 1.14 + medium * 0.86 - 1.).abs();
    let roughness = 0.49 + 0.64 * (1. - channels).powi(2) + 0.05 * (fine - 0.5);
    let floor = -38. + (medium - 0.5) * 35. + (fine - 0.5) * 9.;
    let headland = if x > -7100. {
        // Leave an east-west passage along the north side of the cliffs.
        shelf(u, v, -4640., -1730., 1230., 1986.) * 826.
            + shelf(u, v, -4690., 1860., 1120., 809.) * 312.
            + shelf(u, v, -5390., 1391., 604., 695.) * 144.
            + shelf(u, v, -4240., 789., 319., 251.) * 119.
            + shelf(u, v, -6050., -144., 512., 392.) * 103.
    } else if x > -13600. {
        shelf(u, v, -8380., 871., 784., 492.) * 119.
            + shelf(u, v, -8630., 1498., 553., 735.) * 276.
            + shelf(u, v, -8340., 90., 353., 304.) * 99.
            + shelf(u, v, -10020., -430., 913., 814.) * 294.
            + shelf(u, v, -11370., 579., 616., 267.) * 151.
            + shelf(u, v, -11850., 1881., 932., 838.) * 332.
            + shelf(u, v, -12730., 2521., 597., 813.) * 281.
    } else {
        let coast = shelf(u, v, -16470., 1730., 1360., 948.) * 145.
            + shelf(u, v, -15548., 2332., 923., 673.) * 228.
            + shelf(u, v, -17220., 2280., 597., 1026.) * 346.
            + shelf(u, v, -16149., 638., 642., 651.) * 174.
            + shelf(u, v, -14860., 941., 536., 489.) * 134.
            + shelf(u, v, -14534., 684., 216., 247.) * 83.;
        // Suppress peaks on the last kilometre of both approaches.
        let lane = terrace(x, y, [-17820., 1500., -14868., 1740.], 346.);
        // A low coastal terrace under the threshold prevents the
        // intertidal zone from breaking into enclosed, angular pools.
        let beach = terrace(u, v, [-17060., 1488., -15812., 1780.], 284.);
        coast * (1. - 0.68 * lane) + 32. * beach
    };
    let mountains = shelf(u, v, -6100., 4394., 3360., 1320.) * 954.
        + shelf(u, v, -10410., -4213., 4790., 1610.) * 826.
        + shelf(u, v, -12072., 4232., 3488., 1557.) * 747.
        + shelf(u, v, -17311., 4150., 3781., 1322.) * 1188.
        + shelf(u, v, -19505., 348., 1541., 2710.) * 805.
        + shelf(u, v, -16502., -3504., 2174., 1705.) * 969.;
    let coast = floor + headland * roughness + mountains * ridge;
    let edge = fade((-3204. - x) / 420.);
    let h = -23. + (coast + 23.) * edge;
    let approach = terrace(x, y, [-9160., 812., -7530., 916.], 316.);
    let h = h - (h - 12.).max(0.) * approach;
    let h = h * (1. - relay) + BREAKWATER_DECK * relay;
    h * (1. - port) + DECK * port
}
