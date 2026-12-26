//! Extract reproducible facade proportions, color samples and a material
//! patch from a concept image. The observed features condition the original
//! Caldera equations and the independent, collision-sized building grammar.
use super::{bake, BakeError, ConceptPatch, Crop, Maps, Material};
use crate::architecture::{BuildingStyle, Color, RoofForm};
use std::collections::VecDeque;

/// One observed facade in image coordinates. The roofline is a series of
/// top-edge samples, ordered left to right. Coordinates are normalized by
/// the source image dimensions and crops refer to the original RGB pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct ConceptAnalysis {
    pub style: BuildingStyle,
    pub material: Material,
    pub confidence: f32,
    pub bounds: [f32; 4],
    pub facade: [f32; 4],
    pub storey_lines: Vec<f32>,
    pub roofline: Vec<[f32; 2]>,
    pub wall_crop: Crop,
    pub windows: Vec<[f32; 4]>,
    pub columns: Vec<[f32; 4]>,
}

#[derive(Clone, Copy, Debug)]
struct Rect {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl Rect {
    fn width(self) -> usize {
        self.x1 - self.x0
    }
    fn height(self) -> usize {
        self.y1 - self.y0
    }
    fn area(self) -> usize {
        self.width() * self.height()
    }
    fn normalized(self, raster: &Raster) -> [f32; 4] {
        [
            self.x0 as f32 / raster.width as f32,
            self.y0 as f32 / raster.height as f32,
            self.x1 as f32 / raster.width as f32,
            self.y1 as f32 / raster.height as f32,
        ]
    }
}

struct Raster {
    width: usize,
    height: usize,
    pixels: Vec<Color>,
}

fn image_size(width: u32, height: u32, rgb: &[u8]) -> Result<(), BakeError> {
    if width == 0
        || height == 0
        || (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(3))
            != Some(rgb.len())
    {
        return Err(BakeError::InvalidImage);
    }
    Ok(())
}

impl Raster {
    fn from_rgb(width: u32, height: u32, rgb: &[u8]) -> Self {
        let scale = (256. / width.max(height) as f32).min(1.);
        let w = (width as f32 * scale).round().max(1.) as usize;
        let h = (height as f32 * scale).round().max(1.) as usize;
        let mut pixels = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let u = (((x as f32 + 0.5) / w as f32) * width as f32).floor() as usize;
                let v = (((y as f32 + 0.5) / h as f32) * height as f32).floor() as usize;
                let i =
                    (v.min(height as usize - 1) * width as usize + u.min(width as usize - 1)) * 3;
                pixels.push([rgb[i], rgb[i + 1], rgb[i + 2]].map(|v| v as f32 / 255.));
            }
        }
        Self {
            width: w,
            height: h,
            pixels,
        }
    }
    fn get(&self, x: usize, y: usize) -> Color {
        self.pixels[y * self.width + x]
    }
    fn colors(&self, rect: Rect) -> impl Iterator<Item = Color> + '_ {
        (rect.y0..rect.y1).flat_map(move |y| (rect.x0..rect.x1).map(move |x| self.get(x, y)))
    }
}

fn luma([r, g, b]: Color) -> f32 {
    r * 0.30 + g * 0.59 + b * 0.11
}

fn color_distance(a: Color, b: Color) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() * 0.57735
}

fn mean(colors: impl Iterator<Item = Color>) -> Color {
    let mut sum = [0.; 3];
    let mut n = 0_f32;
    for p in colors {
        for c in 0..3 {
            sum[c] += p[c];
        }
        n += 1.;
    }
    sum.map(|c| c / n.max(1.))
}

/// Robust local pigment mode, computed from a coarse RGB histogram without
/// sampling the background or averaging together deep windows and wall paint.
fn dominant(colors: impl Iterator<Item = Color>) -> Color {
    let mut buckets = [(0_u32, [0_f32; 3]); 512];
    for p in colors {
        let [r, g, b] = p.map(|c| (c * 7.99) as usize);
        let bucket = &mut buckets[r * 64 + g * 8 + b];
        bucket.0 += 1;
        for (dst, src) in bucket.1.iter_mut().zip(p) {
            *dst += src;
        }
    }
    let (n, sum) = buckets.into_iter().max_by_key(|b| b.0).unwrap();
    sum.map(|c| c / n.max(1) as f32)
}

fn rect(x0: usize, y0: usize, x1: usize, y1: usize, r: &Raster) -> Rect {
    let x0 = x0.min(r.width - 1);
    let y0 = y0.min(r.height - 1);
    Rect {
        x0,
        y0,
        x1: x1.clamp(x0 + 1, r.width),
        y1: y1.clamp(y0 + 1, r.height),
    }
}

fn roof_edge(r: &Raster) -> (Rect, Vec<[usize; 2]>, f32) {
    let top_band = (r.height / 14).max(1);
    let background = dominant(r.colors(rect(0, 0, r.width, top_band, r)));
    let sky_agreement = r
        .colors(rect(0, 0, r.width, top_band, r))
        .filter(|&p| color_distance(p, background) < 0.13)
        .count() as f32
        / (r.width * top_band) as f32;
    let foreground = |x: usize, y: usize| color_distance(r.get(x, y), background) > 0.13;
    let mut edge = vec![None; r.width];
    // Look for a sustained run below the sky. The minimum three pixels in
    // the neighbouring columns suppress isolated branches and cloud streaks.
    let stop = (r.height * 3 / 4).max(1);
    let run = (r.height / 45).max(2).min(r.height);
    for (x, top) in edge.iter_mut().enumerate() {
        let x0 = x.saturating_sub(1);
        let x1 = (x + 2).min(r.width);
        *top = (top_band.saturating_sub(1)..stop.saturating_sub(run)).find(|&y| {
            (y..y + run).all(|v| (x0..x1).filter(|&u| foreground(u, v)).count() * 2 >= x1 - x0)
        });
    }
    // A central continuous silhouette is the photographed building. The
    // longest supported run excludes stray foreground at either margin.
    let mut spans = Vec::new();
    let mut start = None;
    for (x, top) in edge.iter().chain(std::iter::once(&None)).enumerate() {
        if top.is_some() {
            start.get_or_insert(x);
        } else if let Some(a) = start.take() {
            spans.push((a, x));
        }
    }
    let best = spans
        .into_iter()
        .filter(|&(a, b)| b - a >= r.width / 6)
        .max_by(|&(a, b), &(c, d)| {
            let score = |a: usize, b: usize| {
                (b - a) as f32 - ((a + b) as f32 / 2. - r.width as f32 / 2.).abs() * 0.45
            };
            score(a, b).total_cmp(&score(c, d))
        });
    let (left, right) = best.unwrap_or((r.width / 10, r.width - r.width / 10));
    let confident = best.is_some() && sky_agreement > 0.58;
    let roofline = (0..17)
        .map(|i| {
            let x = left + (right - left).saturating_sub(1) * i / 16;
            let mut heights = edge[x.saturating_sub(2)..(x + 3).min(r.width)]
                .iter()
                .filter_map(|&v| v)
                .collect::<Vec<_>>();
            heights.sort_unstable();
            [
                x,
                heights
                    .get(heights.len() / 2)
                    .copied()
                    .unwrap_or(r.height / 6),
            ]
        })
        .collect::<Vec<_>>();
    let top = roofline.iter().map(|p| p[1]).min().unwrap_or(0);
    // Locate the base with a coherent horizontal boundary. A grass/stone
    // transition often provides both a color edge and a contiguous run.
    let last_zone =
        ((top + (r.height - top) * 55 / 100).max(top + 2)).min(r.height.saturating_sub(1));
    let bottom = (last_zone..r.height.saturating_sub(1))
        .map(|y| {
            let n = (left..right)
                .filter(|&x| color_distance(r.get(x, y), r.get(x, y + 1)) > 0.12)
                .count();
            (y + 1, n)
        })
        .filter(|&(_, n)| n as f32 > (right - left) as f32 * 0.38)
        .max_by_key(|&(y, n)| n * 4 + y / 4)
        .map(|(y, _)| y)
        .unwrap_or(r.height - r.height / 12)
        .max(top + 1);
    let bounds = rect(left, top, right, bottom, r);
    (
        bounds,
        roofline,
        if confident {
            sky_agreement * 0.75 + 0.20
        } else {
            0.28
        },
    )
}

fn roof_form(line: &[[usize; 2]], bounds: Rect) -> (RoofForm, usize) {
    let mut heights = line.iter().map(|p| p[1]).collect::<Vec<_>>();
    heights.sort_unstable();
    let top = heights[1];
    let eave = heights[heights.len() * 8 / 10];
    let rise = eave.saturating_sub(top) as f32;
    if rise < bounds.height() as f32 * 0.045 {
        return (RoofForm::Terraced, eave);
    }
    let span = heights.last().unwrap().saturating_sub(top).max(1) as f32;
    let normalized = |y: usize| y.saturating_sub(top) as f32 / span;
    let plateau = line.iter().filter(|p| p[1] <= top + 1).count();
    let mut gable_error = 0.;
    let mut dome_error = 0.;
    for (i, p) in line.iter().enumerate().skip(1).take(15) {
        let u = (i as f32 / 8. - 1.).abs();
        let y = normalized(p[1]);
        gable_error += (y - u).abs();
        dome_error += (y - (1. - (1. - u * u).sqrt())).abs();
    }
    let form = if span / bounds.width().max(1) as f32 > 0.42 && plateau < 6 {
        RoofForm::Spire
    } else if plateau >= 6 {
        RoofForm::Hipped
    } else if dome_error + 0.8 < gable_error {
        RoofForm::Dome
    } else {
        RoofForm::Gabled
    };
    (form, eave)
}

/// Recognise saturated, readable glazing in the facade crop, including
/// cooler stained glass. The dark muntin/trim mask still outlines panes.
fn colored_glass(p: Color, wall: Color) -> bool {
    let hi = p.iter().copied().fold(0., f32::max);
    let lo = p.iter().copied().fold(1., f32::min);
    hi - lo > 0.22 && luma(p) > 0.24 && color_distance(p, wall) > 0.21
}

fn components(r: &Raster, area: Rect, wall: Color) -> Vec<Rect> {
    let mut mask = vec![false; r.width * r.height];
    let wall_luma = luma(wall);
    for y in area.y0..area.y1 {
        for x in area.x0..area.x1 {
            let p = r.get(x, y);
            let dark = luma(p) < wall_luma * 0.69 && color_distance(p, wall) > 0.12;
            mask[y * r.width + x] = dark || colored_glass(p, wall);
        }
    }
    let mut features = Vec::new();
    for y in area.y0..area.y1 {
        for x in area.x0..area.x1 {
            let i = y * r.width + x;
            if !mask[i] {
                continue;
            }
            mask[i] = false;
            let mut queue = VecDeque::from([i]);
            let mut bounds = Rect {
                x0: x,
                x1: x + 1,
                y0: y,
                y1: y + 1,
            };
            let mut count = 0;
            while let Some(i) = queue.pop_front() {
                let (u, v) = (i % r.width, i / r.width);
                count += 1;
                bounds.x0 = bounds.x0.min(u);
                bounds.x1 = bounds.x1.max(u + 1);
                bounds.y0 = bounds.y0.min(v);
                bounds.y1 = bounds.y1.max(v + 1);
                for (a, b) in [
                    (u.wrapping_sub(1), v),
                    (u + 1, v),
                    (u, v.wrapping_sub(1)),
                    (u, v + 1),
                ] {
                    if a < r.width && b < r.height && mask[b * r.width + a] {
                        mask[b * r.width + a] = false;
                        queue.push_back(b * r.width + a);
                    }
                }
            }
            let w = bounds.width() as f32 / area.width() as f32;
            let h = bounds.height() as f32 / area.height() as f32;
            let aspect = bounds.width() as f32 / bounds.height() as f32;
            if (0.035..=0.29).contains(&w)
                && (0.07..=0.50).contains(&h)
                && (0.20..=2.8).contains(&aspect)
                && count * 3 >= bounds.area()
                && bounds.y0 > area.y0
                && bounds.x0 > area.x0
                && bounds.x1 < area.x1
            {
                features.push(bounds);
            }
        }
    }
    features
}

/// Repeated vertical contrasts outside the observed window rectangles are
/// potential piers, columns or pilasters. Keep only tall narrow runs with
/// coherent edges, rather than mistaking rows of windows for supports.
fn column_rhythm(r: &Raster, facade: Rect, wall: Color, windows: &[Rect]) -> Vec<Rect> {
    let mut support = Vec::with_capacity(facade.width());
    for x in facade.x0..facade.x1 {
        let mut count = 0;
        let mut visible = 0;
        for y in facade.y0..facade.y1 {
            if windows
                .iter()
                .any(|w| x >= w.x0 && x < w.x1 && y >= w.y0 && y < w.y1)
            {
                continue;
            }
            visible += 1;
            let p = r.get(x, y);
            if color_distance(p, wall) > 0.14 && (luma(p) - luma(wall)).abs() > 0.095 {
                count += 1;
            }
        }
        support.push(count as f32 >= facade.height() as f32 * 0.64 && count * 4 >= visible * 3);
    }
    let mut runs = Vec::new();
    let mut start = None;
    for (i, &on) in support.iter().chain(std::iter::once(&false)).enumerate() {
        if on {
            start.get_or_insert(i);
        } else if let Some(left) = start.take() {
            let width = i - left;
            if width >= 2
                && width as f32 <= facade.width() as f32 * 0.14
                && left > 0
                && i < facade.width()
            {
                runs.push(rect(
                    facade.x0 + left,
                    facade.y0,
                    facade.x0 + i,
                    facade.y1,
                    r,
                ));
            }
        }
    }
    runs.truncate(6);
    runs
}

fn window_rhythm(features: &[Rect], height: usize) -> (u8, u8) {
    let mut features = features.to_vec();
    features.sort_by_key(|b| b.y0 + b.y1);
    let mut rows: Vec<Vec<Rect>> = Vec::new();
    for feature in features {
        if let Some(row) = rows.last_mut().filter(|row| {
            (row[0].y0 + row[0].y1).abs_diff(feature.y0 + feature.y1) as f32 <= height as f32 * 0.21
        }) {
            row.push(feature);
        } else {
            rows.push(vec![feature]);
        }
    }
    let mut counts = rows.iter().map(|row| row.len()).collect::<Vec<_>>();
    counts.sort_unstable();
    let floors = rows.iter().filter(|row| row.len() >= 2).count().clamp(1, 4) as u8;
    let bays = counts
        .get(counts.len() / 2)
        .copied()
        .unwrap_or(2)
        .clamp(1, 6) as u8;
    (floors, bays)
}

fn select_patch(r: &Raster, wall: Color, facade: Rect) -> (Rect, Color, f32, f32) {
    // Prefer an uninterrupted piece of wall. A small crop between windows
    // retains photographic grain and avoids stamping the entire building
    // into every texture repeat.
    let side = (facade.width().min(facade.height()) / 5)
        .max(2)
        .min(facade.width())
        .min(facade.height());
    let step = (side / 3).max(1);
    let mut best: (f32, Rect, Color, f32, f32) = (f32::INFINITY, facade, wall, 0., 0.);
    for y in (facade.y0..=facade.y1 - side).step_by(step) {
        for x in (facade.x0..=facade.x1 - side).step_by(step) {
            let patch = rect(x, y, x + side, y + side, r);
            let color = mean(r.colors(patch));
            let mut dx = 0.;
            let mut dy = 0.;
            let mut dev = 0.;
            for v in patch.y0..patch.y1 {
                for u in patch.x0..patch.x1 {
                    let p = r.get(u, v);
                    dev += color_distance(p, color);
                    if u + 1 < patch.x1 {
                        dx += color_distance(p, r.get(u + 1, v));
                    }
                    if v + 1 < patch.y1 {
                        dy += color_distance(p, r.get(u, v + 1));
                    }
                }
            }
            let n = patch.area() as f32;
            let score =
                color_distance(color, wall) * 3. + dev / n * 1.2 - ((dx + dy) / n).min(0.08) * 0.2;
            if score < best.0 {
                best = (score, patch, color, dx / n, dy / n);
            }
        }
    }
    (best.1, best.2, best.3, best.4)
}

fn material_for(color: Color, dx: f32, dy: f32) -> Material {
    let [red, green, blue] = color;
    let saturation = red.max(green).max(blue) - red.min(green).min(blue);
    if dx > dy * 1.7 + 0.005 && red > blue * 1.14 {
        return if luma(color) < 0.38 {
            Material::Cedar
        } else {
            Material::Walnut
        };
    }
    if green + blue > red * 2.35 && saturation > 0.13 {
        return Material::Tile;
    }
    if (dx + dy) < 0.065 && luma(color) > 0.44 {
        return Material::Plaster;
    }
    let architectural = [
        Material::Marble,
        Material::Tile,
        Material::Plaster,
        Material::Cedar,
        Material::Walnut,
        Material::Basalt,
        Material::Wetrock,
        Material::Cast,
        Material::Slate,
        Material::Terrazzo,
        Material::Pebbles,
        Material::Hammer,
        Material::Oxide,
    ];
    architectural
        .into_iter()
        .min_by(|a, b| {
            let score = |m: Material| {
                let pigments = m.info().swatches.map(|c| c.map(|p| p as f32 / 255.));
                pigments
                    .into_iter()
                    .map(|p| color_distance(color, p))
                    .fold(1., f32::min)
                    + if m.info().kind == "Metal" { 0.11 } else { 0. }
            };
            score(*a).total_cmp(&score(*b))
        })
        .unwrap_or(Material::Plaster)
}

/// Interpret image evidence using a bounded raster survey. The result
/// includes a confidence estimate for the visible silhouette and facade,
/// so clients can display the approximate nature of inferred dimensions.
pub fn analyze_concept(width: u32, height: u32, rgb: &[u8]) -> Result<ConceptAnalysis, BakeError> {
    image_size(width, height, rgb)?;
    let r = Raster::from_rgb(width, height, rgb);
    let (bounds, line, base_confidence) = roof_edge(&r);
    let (roof, eave) = roof_form(&line, bounds);
    let eave = eave.min(bounds.y1.saturating_sub(1));
    let inset = (bounds.width() / 14).max(1).min(bounds.width() / 3);
    let facade = rect(
        bounds.x0 + inset,
        eave + (bounds.height() / 20).max(1),
        bounds.x1.saturating_sub(inset),
        bounds.y1,
        &r,
    );
    let wall = dominant(r.colors(facade));
    let windows = components(&r, facade, wall);
    let (storeys, window_bays) = window_rhythm(&windows, facade.height());
    let columns = column_rhythm(&r, facade, wall, &windows);
    let (patch, pigment, dx, dy) = select_patch(&r, wall, facade);
    let roof_color = dominant(
        (bounds.x0..bounds.x1)
            .flat_map(|x| {
                let t = (x - bounds.x0) as f32 / bounds.width().max(1) as f32 * 16.;
                let a = (t.floor() as usize).min(15);
                let b = a + 1;
                let top = (line[a][1] as f32 * (1. - t.fract()) + line[b][1] as f32 * t.fract())
                    .ceil() as usize;
                let low = top.saturating_add(1).min(r.height - 1);
                (low..eave.saturating_add(1).max(low + 1).min(r.height)).map(move |y| [x, y])
            })
            .map(|[x, y]| r.get(x, y))
            .filter(|p| color_distance(*p, wall) > 0.12),
    );
    let roof_color = if luma(roof_color) < 0.02 {
        wall.map(|c| c * 0.62)
    } else {
        roof_color
    };
    let trim = dominant(
        windows
            .iter()
            .flat_map(|w| r.colors(*w))
            .filter(|p| luma(*p) < luma(wall) * 0.75),
    );
    let trim = if luma(trim) < 0.02 {
        wall.map(|c| c * 0.48)
    } else {
        trim
    };
    let glow = dominant(
        windows
            .iter()
            .flat_map(|w| r.colors(*w))
            .filter(|&p| colored_glass(p, wall) && luma(p) > 0.32),
    );
    let window_color = if luma(glow) > 0.20 {
        glow
    } else {
        [0.96, 0.58, 0.25]
    };
    let roof_span = line
        .iter()
        .map(|p| p[1])
        .max()
        .unwrap_or(0)
        .saturating_sub(line.iter().map(|p| p[1]).min().unwrap_or(0));
    let roof_rise = (roof_span as f32 / facade.height().max(1) as f32).clamp(0.03, 1.50);
    let style = BuildingStyle {
        height: (storeys as f32 * 2.52).clamp(1.45, 12.),
        storeys,
        frontage: (bounds.width() as f32 / facade.height() as f32 * 0.86).clamp(0.65, 2.4),
        window_bays,
        roof,
        roof_rise,
        columns: columns.len() as u8,
        wall: pigment,
        roof_color,
        trim,
        window_color,
    };
    let source_rect = patch.normalized(&r);
    let x = (source_rect[0] * width as f32).floor() as u32;
    let y = (source_rect[1] * height as f32).floor() as u32;
    let x1 = ((source_rect[2] * width as f32).ceil() as u32).min(width);
    let y1 = ((source_rect[3] * height as f32).ceil() as u32).min(height);
    Ok(ConceptAnalysis {
        style,
        material: material_for(pigment, dx, dy),
        confidence: (base_confidence * 0.72 + windows.len().min(8) as f32 * 0.032)
            .clamp(0.12, 0.97),
        bounds: bounds.normalized(&r),
        facade: facade.normalized(&r),
        storey_lines: (0..=storeys)
            .map(|i| {
                (facade.y0 as f32 + facade.height() as f32 * i as f32 / storeys as f32)
                    / r.height as f32
            })
            .collect(),
        roofline: line
            .iter()
            .map(|&[x, y]| [x as f32 / r.width as f32, y as f32 / r.height as f32])
            .collect(),
        wall_crop: Crop {
            x,
            y,
            width: (x1 - x).max(1),
            height: (y1 - y).max(1),
        },
        windows: windows.iter().map(|&w| w.normalized(&r)).collect(),
        columns: columns.iter().map(|&c| c.normalized(&r)).collect(),
    })
}

/// Bake all six maps through the selected Caldera equation. The sampled
/// wall pigment adapts the generated albedo and the observed patch drives
/// the equation's microstructure response. Specular and relief channels
/// retain the selected material's physical characteristics.
pub fn bake_concept(
    width: u32,
    height: u32,
    rgb: &[u8],
    analysis: &ConceptAnalysis,
    material: Material,
    side: u32,
) -> Result<Maps, BakeError> {
    if !(16..=512).contains(&side) {
        return Err(BakeError::InvalidSize);
    }
    let patch = ConceptPatch::from_rgb8(width, height, rgb, Some(analysis.wall_crop))?;
    let mut maps = bake(material, side, Some(&patch))?;
    let target = analysis
        .style
        .wall
        .map(|c| super::core::srgb_to_linear(c.clamp(0., 1.)));
    let average = mean(
        maps.base_color
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&p| p.map(|c| super::core::srgb_to_linear(c as f32 / 255.))),
    );
    for p in maps.base_color.as_chunks_mut::<3>().0 {
        for c in 0..3 {
            let source = super::core::srgb_to_linear(p[c] as f32 / 255.);
            let pigment = (target[c] + (source - average[c]) * 0.67).clamp(0.001, 1.);
            p[c] = (super::core::linear_to_srgb(pigment) * 255.).round() as u8;
        }
    }
    Ok(maps)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A photo-inspired frontal building: masonry grain, vertical sunlight
    /// gradient, tinted trim, warm window glazing and an unobstructed sky.
    /// Raster construction keeps this fixture reproducible and license-free.
    fn facade_fixture(roof: RoofForm, wall: [u8; 3]) -> (u32, u32, Vec<u8>) {
        let (width, height) = (220, 160);
        let mut rgb = Vec::with_capacity(width * height * 3);
        for y in 0..height {
            for x in 0..width {
                let inside = (39..184).contains(&x);
                let across = (x as f32 - 111.5).abs() / 72.5;
                let top = match roof {
                    RoofForm::Gabled => 17. + across * 41.,
                    RoofForm::Dome => 17. + 41. * (1. - (1. - across.min(1.).powi(2)).sqrt()),
                    RoofForm::Hipped => 25. + ((across - 0.42) / 0.58).max(0.) * 33.,
                    RoofForm::Terraced => 35.,
                    RoofForm::Spire => 6. + across * 52.,
                } as usize;
                let in_roof = inside && y >= top && y < 58;
                let in_wall = inside && (58..143).contains(&y);
                let mut color = if in_roof {
                    [55, 77, 88]
                } else if in_wall {
                    wall
                } else if y >= 143 {
                    [97, 122, 83]
                } else {
                    [165, 192, 209]
                };
                let mut detail = 0_i32;
                if in_roof || in_wall {
                    let random = crate::variation((x as u32).wrapping_mul(0x9e37_79b9) ^ y as u32);
                    detail = (random % 11) as i32 - 5 + (x as i32 - 110) / 70;
                    if in_wall && y % 8 == 0 {
                        detail -= 9;
                    }
                    if in_roof && y % 4 == 0 {
                        detail += 7;
                    }
                }
                if in_wall {
                    for row in [70, 108] {
                        for center in [65, 111, 157] {
                            if (center - 10..center + 10).contains(&x)
                                && (row..row + 25).contains(&y)
                            {
                                color = if (center - 7..center + 7).contains(&x)
                                    && (row + 3..row + 22).contains(&y)
                                    && x != center
                                    && y != row + 12
                                {
                                    [232, 160, 65]
                                } else {
                                    [75, 52, 32]
                                };
                            }
                        }
                    }
                }
                rgb.extend(color.map(|v| (v as i32 + detail).clamp(0, 255) as u8));
            }
        }
        (width as u32, height as u32, rgb)
    }

    #[test]
    fn extracts_roofline_storeys_bays_and_local_pigments_from_a_facade() {
        for expected in [
            RoofForm::Gabled,
            RoofForm::Hipped,
            RoofForm::Terraced,
            RoofForm::Dome,
        ] {
            let (w, h, rgb) = facade_fixture(expected, [191, 165, 123]);
            let analysis = analyze_concept(w, h, &rgb).unwrap();
            assert_eq!(analysis, analyze_concept(w, h, &rgb).unwrap());
            assert_eq!(
                analysis.style.roof, expected,
                "roofline {:?}",
                analysis.roofline
            );
            assert_eq!(analysis.style.storeys, 2, "windows {:?}", analysis.windows);
            assert_eq!(analysis.style.window_bays, 3);
            assert_eq!(analysis.storey_lines.len(), 3);
            assert!(analysis.confidence > 0.65);
            assert!(
                color_distance(analysis.style.wall, [191. / 255., 165. / 255., 123. / 255.]) < 0.06
            );
            assert!(
                color_distance(
                    analysis.style.roof_color,
                    [55. / 255., 77. / 255., 88. / 255.]
                ) < 0.13
            );
            assert!(analysis.style.window_color[0] > 0.80);
            assert!(
                analysis.wall_crop.x >= 39
                    && analysis.wall_crop.x + analysis.wall_crop.width <= 184
            );
            assert!(
                analysis.wall_crop.y >= 58
                    && analysis.wall_crop.y + analysis.wall_crop.height <= 143
            );
        }
    }

    #[test]
    fn a_steep_spired_reference_preserves_columns_and_silhouette_in_3d() {
        use crate::architecture::{Mesh, Surface};
        let (width, height) = (220, 180);
        let mut rgb = Vec::with_capacity(width * height * 3);
        for y in 0..height {
            for x in 0..width {
                let inside = (70..150).contains(&x);
                let u = (x as f32 - 110.).abs() / 40.;
                let roof_y = (8. + u * 67.) as usize;
                let mut c = if y > 160 {
                    [103, 117, 82]
                } else {
                    [156, 185, 205]
                };
                if inside && y >= roof_y && y < 75 {
                    c = [47, 69, 85];
                }
                if inside && (75..160).contains(&y) {
                    c = [197, 174, 138];
                    if (77..83).contains(&x) || (137..143).contains(&x) {
                        c = [98, 77, 53];
                    }
                    for a in [94, 122] {
                        for b in [91, 126] {
                            if (a..a + 12).contains(&x) && (b..b + 20).contains(&y) {
                                c = [56, 43, 30];
                            }
                        }
                    }
                }
                rgb.extend(c);
            }
        }
        let analysis = analyze_concept(width as u32, height as u32, &rgb).unwrap();
        assert_eq!(
            analysis.style.roof,
            RoofForm::Spire,
            "{:?}",
            analysis.roofline
        );
        assert_eq!(analysis.style.storeys, 2);
        assert_eq!(analysis.style.window_bays, 2);
        assert_eq!(analysis.style.columns, 2, "{:?}", analysis.columns);
        assert!(analysis.style.roof_rise > 0.55);
        let style = analysis.style;
        let mut tower = Mesh::default();
        style.emit(&mut tower, [0.; 3], 2.4, 0., 13);
        let mut without_columns = Mesh::default();
        BuildingStyle {
            columns: 0,
            ..style
        }
        .emit(&mut without_columns, [0.; 3], 2.4, 0., 13);
        let mut flat = Mesh::default();
        BuildingStyle {
            roof: RoofForm::Terraced,
            roof_rise: 0.06,
            ..style
        }
        .emit(&mut flat, [0.; 3], 2.4, 0., 13);
        let peak = |mesh: &Mesh| {
            mesh.positions
                .as_chunks::<3>()
                .0
                .iter()
                .map(|p| p[1])
                .fold(0., f32::max)
        };
        assert!(peak(&tower) > peak(&flat) + 1.5);
        assert!(tower.indices.len() > without_columns.indices.len() + 300);
        let mut one_bay = Mesh::default();
        BuildingStyle {
            window_bays: 1,
            ..style
        }
        .emit(&mut one_bay, [0.; 3], 2.4, 0., 13);
        let glass = |mesh: &Mesh| {
            mesh.materials
                .iter()
                .filter(|&&m| m == Surface::Crystal)
                .count()
        };
        assert!(glass(&tower) > glass(&one_bay));
    }

    #[test]
    fn cool_glazing_and_frontal_gables_reach_the_generated_geometry() {
        use crate::architecture::{Mesh, Surface};
        let (w, h, mut rgb) = facade_fixture(RoofForm::Gabled, [191, 165, 123]);
        for color in rgb.as_chunks_mut::<3>().0 {
            if color[0] > 210 && color[1] > 140 && color[2] < 85 {
                color.copy_from_slice(&[36, 132, 211]);
            }
        }
        let analysis = analyze_concept(w, h, &rgb).unwrap();
        assert_eq!(analysis.style.roof, RoofForm::Gabled);
        assert_eq!(analysis.style.window_bays, 3);
        assert!(analysis.style.window_color[2] > analysis.style.window_color[0] * 2.);
        let mut mesh = Mesh::default();
        analysis.style.emit(&mut mesh, [0.; 3], 2.4, 0., 17);
        let eave = 0.25 + analysis.style.height;
        let mut ridge = Vec::new();
        let mut front_glass = 0;
        let half_floor = analysis.style.height / f32::from(analysis.style.storeys);
        let frontage = analysis.style.frontage;
        let depth = (2.4 - 0.08) * 0.88 / (frontage * frontage + 1.).sqrt();
        for ((p, &role), color) in mesh
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .zip(&mesh.materials)
            .zip(mesh.colors.as_chunks::<3>().0)
        {
            if role == Surface::Roof && p[1] > eave + 0.60 {
                ridge.push(*p);
            }
            if role == Surface::Crystal && p[2] > depth && p[1] < 0.25 + half_floor {
                front_glass += 1;
                assert!(color[2] > color[0] * 2.);
            }
        }
        assert!(ridge.iter().all(|p| p[0].abs() < depth * 0.13));
        assert!(ridge.iter().any(|p| p[2] > depth * 0.7));
        // Three observed windows, four panes each, four vertices per pane.
        assert_eq!(front_glass, 3 * 4 * 4);
    }

    #[test]
    fn every_catalog_equation_produces_a_valid_concept_conditioned_pack() {
        let (w, h, rgb) = facade_fixture(RoofForm::Terraced, [159, 86, 51]);
        let evidence = analyze_concept(w, h, &rgb).unwrap();
        for material in Material::ALL {
            let maps = bake_concept(w, h, &rgb, &evidence, material, 16).unwrap();
            let neutral = bake(material, 16, None).unwrap();
            assert_ne!(maps.base_color, neutral.base_color);
            assert_eq!(maps.gpu_pack().unwrap().bytes.len(), 16 * 16 * 12);
            assert!(maps.height.iter().min() < maps.height.iter().max());
            assert!(maps.roughness.iter().all(|&v| v >= 7));
            assert!(maps.normal.as_chunks::<3>().0.iter().all(|&[x, y, z]| {
                let norm = [x, y, z].map(|c| c as f32 / 65535. * 2. - 1.);
                norm[2] > 0. && (norm.iter().map(|&v| v * v).sum::<f32>() - 1.).abs() < 0.00012
            }));
        }
    }

    #[test]
    fn flat_reference_has_low_facade_confidence_and_valid_crop() {
        for (w, h) in [(1, 1), (37, 29)] {
            let image = vec![128; w * h * 3];
            let analysis = analyze_concept(w as u32, h as u32, &image).unwrap();
            assert!(analysis.confidence < 0.5);
            assert!(analysis.wall_crop.x + analysis.wall_crop.width <= w as u32);
            assert!(analysis.wall_crop.y + analysis.wall_crop.height <= h as u32);
        }
        assert!(analyze_concept(10, 10, &[]).is_err());
    }
}
