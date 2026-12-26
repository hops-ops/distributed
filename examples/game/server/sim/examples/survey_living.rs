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
    writeln!(out,"room,biome,z,min,marginal_ice,permanent_ice,garden,forge,fig,wet_gates,deep_gates,depth_cells,storm_offset,fall_m,fall_facing,fall_cold_min,fall_cold_max,homes,house_m,beach_m2,beach_bearing,contiguous_beach_m2,marine_m2,obstacles,pattern")?;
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
            // Count square metres usable as beach and suggest a view from
            // spawn. Prefer foreground sand with an open approach offshore.
            let coast = mobpit::drainage::coast(ctx.seed, (x, y));
            let mut beach = 0;
            let mut cells = [false; 1600];
            let mut seen = [false; 1600];
            let mut sea_cover = 0;
            let mut views = [0_u32; 4];
            for j in -20..20 {
                for i in -20..20 {
                    let q = [i as f32 + 0.5, j as f32 + 0.5];
                    if coast.exposure(q) < 0.48 {
                        continue;
                    }
                    sea_cover += 1;
                    let above = h(q) - mobpit::drainage::BASIN.level();
                    let sand = (-0.12..0.44).contains(&above);
                    if sand {
                        beach += 1;
                        let free = layout
                            .obstacles
                            .iter()
                            .all(|o| (o.x - q[0]).hypot(o.y - q[1]) > o.r + 1.);
                        cells[((j + 20) * 40 + i + 20) as usize] = free;
                    }
                    let dx = q[0] - p[0];
                    let dy = q[1] - p[1];
                    let depth = dx.abs().max(dy.abs());
                    if !(0.5..=13.).contains(&depth) || dx.abs().min(dy.abs()) > 0.80 * depth + 1. {
                        continue;
                    }
                    let dir = if dx.abs() > dy.abs() {
                        usize::from(dx < 0.)
                    } else {
                        2 + usize::from(dy < 0.)
                    };
                    views[dir] += if sand && depth < 6. {
                        6
                    } else {
                        u32::from(sand || (depth > 6. && above < -0.4))
                    };
                }
            }
            // Estimate the longest usable beach with a flood-fill over
            // accessible sand near the tidal datum. Ignore diagonal contacts.
            let mut longest = 0;
            let mut stack = Vec::new();
            for i in 0..1600 {
                if !cells[i] || seen[i] {
                    continue;
                }
                let mut size = 0;
                stack.push(i);
                while let Some(k) = stack.pop() {
                    if !cells[k] || seen[k] {
                        continue;
                    }
                    seen[k] = true;
                    size += 1;
                    if k % 40 > 0 {
                        stack.push(k - 1);
                    }
                    if k % 40 < 39 {
                        stack.push(k + 1);
                    }
                    if k >= 40 {
                        stack.push(k - 40);
                    }
                    if k < 1560 {
                        stack.push(k + 40);
                    }
                }
                longest = longest.max(size);
            }
            let cols = layout.obstacles.len();
            let pattern = layout.pattern;
            let bearing = if beach > 0 {
                let at = (0..4).max_by_key(|i| views[*i]).unwrap();
                ["east", "west", "north", "south"][at]
            } else {
                ""
            };
            writeln!(out,"{x}.{y},{},{:.2},{deepest:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{wet},{dive},{deep},{lateral:.1},{fall:.2},{facing:.2},{min:.2},{max:.2},{count},{house:.2},{beach},{bearing},{longest},{sea_cover},{cols},{pattern}",layout.biome,h(p),
                cold.iter().copied().fold(0.,f32::max),cold.iter().copied().fold(1.,f32::min),
                nearest(sites.garden.map(|g|g.center)),nearest(sites.smithy),nearest(sites.tree))?;
        }
    }
    Ok(())
}
