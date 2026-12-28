//! What a car has in its nose and its tail. All of it lies on the sheet and goes
//! around the corners with it.
use super::*;

const GRILLE: Enamel = Enamel(0x181d23, 13);
const REFLECTOR: Enamel = Enamel(0xcf2418, 14);

impl Model {
    /// A lamp or an intake with a dark rim.
    fn insert(&mut self, end: f32, wide: [f32; 2], high: [f32; 2], skin: Enamel) {
        if self.near {
            self.patch(end, wide, high, 0.003, TYRE);
        }
        let rim = 0.009;
        self.patch(
            end,
            [wide[0] + rim, wide[1] - rim],
            [high[0] + rim, high[1] - rim],
            0.007,
            skin,
        );
    }

    pub(super) fn car_ends(&mut self, paint: Enamel, wagon: bool) {
        // Where air gets in: a grille, or only a slot under the bonnet.
        if wagon {
            self.insert(1., [-0.3, 0.3], [0.645, 0.695], GRILLE);
        } else {
            self.insert(1., [-0.36, 0.36], [0.55, 0.69], GRILLE);
        }
        self.insert(1., [-0.68, 0.68], [0.225, 0.325], GRILLE);
        for side in [-1., 1.] {
            let both = |a: f32, b: f32| if side > 0. { [a, b] } else { [-b, -a] };
            self.insert(1., both(0.42, 0.88), [0.545, 0.7], HEAD);
            self.patch(1., both(0.885, 0.935), [0.56, 0.685], 0.007, AMBER);
            self.insert(-1., both(0.64, 0.92), [0.545, 0.735], TAIL);
            self.patch(-1., both(0.68, 0.85), [0.682, 0.718], 0.011, AMBER);
            self.patch(-1., both(0.6, 0.78), [0.33, 0.365], 0.004, REFLECTOR);
            if self.near {
                self.patch(
                    -1.,
                    both(0.68, 0.76),
                    [0.564, 0.612],
                    0.011,
                    Enamel(0xc4c5cc, 8),
                );
                self.beam(
                    [1.034, 0.888, side * 0.08],
                    [0.962, 0.925, side * 0.6],
                    0.007,
                    BLACK,
                );
            }
        }
        self.plate(2.176, 0.41);
        self.plate(-2.134, 0.62);
        if self.near {
            if !wagon {
                for y in [0.583, 0.62, 0.657] {
                    self.patch(1., [-0.35, 0.35], [y - 0.004, y + 0.004], 0.012, SILVER);
                }
            }
            self.patch(1., [-0.05, 0.05], [0.6, 0.66], 0.014, CHROME);
            self.patch(1., [-0.035, 0.035], [0.612, 0.648], 0.017, paint);
            // The handle of the tailgate, and the light over the plate.
            self.block([-2.122, 0.724, 0.], [0.03, 0.034, 0.46], TYRE);
            self.block(
                [-2.13, 0.706, 0.],
                [0.017, 0.008, 0.097],
                Enamel(0xffebbf, 7),
            );
            self.tube(
                [-2.012, 0.162, 0.521],
                [-2.134, 0.162, 0.521],
                0.03,
                12,
                SILVER,
            );
            self.tube(
                [-2.133, 0.162, 0.521],
                [-2.137, 0.162, 0.521],
                0.025,
                12,
                TYRE,
            );
        }
    }
}
