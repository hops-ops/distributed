//! Find starting rooms for an expedition without a browser, server or GPU.
//! Run cargo run -p game_sim --example survey_living -- 12. The final
//! argument supplies the radius in rooms. Each row is one distinct site.
use game_sim::mobpit::{self, living, PitRoomContext, RoomMovement, DEFAULT_SEED};
use std::io::{self, Write};

fn main() -> io::Result<()> {
    let radius = std::env::args()
        .nth(1)
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(9)
        .clamp(0, 100);
    let out = io::stdout();
    let mut out = io::BufWriter::new(out.lock());
    writeln!(out,"room,biome,z,min,marginal_ice,permanent_ice,garden,forge,fig,wet_gates,deep_gates,depth_cells,storm_offset,fall_m,fall_facing,fall_cold_min,fall_cold_max,homes,house_m")?;
    for x in -radius..=radius {
        for y in -radius..=radius {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = mobpit::pit_room(&ctx);
            let m = RoomMovement::new(ctx);
            let sites = m.sites();
            let p = [4.5, 4.5];
            let field = m.ground().terrain().unwrap();
            let h = |position| field.height_at(position).map_or(10., |a| a.0);
            let nearest =
                |where_: Option<[f32; 2]>| where_.map_or(99., |q| (p[0] - q[0]).hypot(p[1] - q[1]));
            let deepest = field
                .samples()
                .iter()
                .copied()
                .filter(|v| *v >= -4.)
                .fold(0., f32::min);
            let deep = field
                .samples()
                .iter()
                .filter(|v| (-3.61..-2.49).contains(*v))
                .count();
            let cold =
                std::array::from_fn::<_, 16, _>(|i| living::ice_cover(&ctx, p, i as f64 * 96.));
            let mut wet = 0;
            let mut dive = 0;
            for (bit, (dx, dy)) in mobpit::DOORWAYS {
                let ground = h([dx as f32 * 20., dy as f32 * 20.]);
                if ground < -0.54 {
                    wet |= bit;
                }
                if ground < -2.3 {
                    dive |= bit;
                }
            }
            let front = distributed_game_world::ecology::Front::at(
                DEFAULT_SEED,
                living::world(&ctx, p),
                0.,
            );
            let lateral = (front.centre[0] - living::world(&ctx, p)[0]) * front.heading[1]
                - (front.centre[1] - living::world(&ctx, p)[1]) * front.heading[0];
            let fall = nearest(sites.fall.map(|s| s.pool));
            let [facing, min, max] = sites.fall.map_or([-1., 0., 0.], |s| {
                let polar = ((p[0] - s.pool[0]) * s.forward[0] + (p[1] - s.pool[1]) * s.forward[1])
                    / fall.max(0.01);
                let q = living::world(&ctx, s.pool);
                let cold =
                    std::array::from_fn::<_, 16, _>(|i| living::cold(ctx.seed, q, i as f64 * 96.));
                [
                    polar,
                    cold.iter().copied().fold(1., f32::min),
                    cold.into_iter().fold(0., f32::max),
                ]
            });
            let homes = layout.obstacles.iter().filter(|o| o.look == 4);
            let house = homes
                .clone()
                .map(|o| nearest(Some([o.x, o.y])))
                .fold(99., f32::min);
            let count = homes.count();
            writeln!(out,"{x}.{y},{},{:.2},{deepest:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{wet},{dive},{deep},{lateral:.1},{fall:.2},{facing:.2},{min:.2},{max:.2},{count},{house:.2}",layout.biome,h(p),
                cold.iter().copied().fold(0.,f32::max),cold.iter().copied().fold(1.,f32::min),
                nearest(sites.garden.map(|g|g.center)),nearest(sites.smithy),nearest(sites.tree))?;
        }
    }
    Ok(())
}
