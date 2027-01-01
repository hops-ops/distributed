@group(0) @binding(0) var<storage,read_write> dg_lights: DgLightGrid;

fn dg_unpack(bits: u32) -> vec3<u32> {
    return vec3(bits, bits >> 8u, bits >> 16u) & vec3(255u);
}

// Each 16-bit entry has four spare bits. Use them to reject a light before
// fetching its 80-byte record. The CPU-supplied bounds, ordering and counts
// are unchanged. A zero tag is conservative for all depths.
const_assert DG_CAPACITY <= 4096u;

struct DgCone {
    scale: vec3<f32>,
    spread: f32,
    ray: vec3<f32>,
    inverse_curvature: f32,
    half_tile: vec2<f32>,
    slope: f32,
    depth_scale: f32,
}

fn dg_cone(tile: vec2<u32>) -> DgCone {
    let m = dg_lights.view_projection;
    let x = vec3(m[0].x, m[1].x, m[2].x);
    let y = vec3(m[0].y, m[1].y, m[2].y);
    let w = vec3(m[0].w, m[1].w, m[2].w);
    let norms = vec3(dot(x,x), dot(y,y), dot(w,w));
    let scale = inverseSqrt(max(norms, vec3(1.e-12)));
    // Normalise the clip X, Y and W rows. For a symmetric perspective lens
    // this gives orthonormal camera coordinates. With jitter or a shifted
    // lens, bound squared stretch by the largest absolute Gram row sum.
    let a = abs(dot(x * scale.x, y * scale.y));
    let b = abs(dot(y * scale.y, w * scale.z));
    let c = abs(dot(w * scale.z, x * scale.x));
    let spread = sqrt(1. + max(a+b, max(b+c, c+a)));
    let size = vec2<f32>(DG_BINS.xy);
    let ndc = (vec2<f32>(tile) + .5) * (2. / size) - 1.;
    let ray = vec3(ndc, 1.) * scale;
    // Include shared tile edges even if roundoff shifts the centre ray.
    let half_tile = scale.xy * (1. / size + 2.e-6);
    let slope = length(half_tile);
    let len2 = dot(ray, ray);
    let curvature = len2 - slope * slope;
    // Fall back to the broad list when an extreme lens makes this
    // quadratic flat or concave. Avoid dividing by a small difference.
    var inverse = 0.;
    if curvature > .25 * len2 && curvature >= 1.e-12 && norms.z >= 1.e-12 {
        inverse = 1. / curvature;
    }
    return DgCone(scale, spread, ray, inverse, half_tile, slope, sqrt(norms.z));
}

struct DgSphere {
    center: vec3<f32>,
    radius: f32,
    margin: f32,
}

fn dg_sphere(cone: DgCone, p: vec3<f32>, radius: f32) -> DgSphere {
    let center = (dg_lights.view_projection * vec4(p, 1.)).xyw * cone.scale;
    let margin = 1.e-4 * (1. + length(p) + length(center) + radius);
    return DgSphere(center, radius, margin);
}

// Which quarters lie entirely behind a one-sided emitter?
fn dg_back_faces(cone: DgCone, cell: u32, sphere: DgSphere, normal: vec3<f32>) -> u32 {
    if cone.inverse_curvature == 0. { return 0u; }
    let m = dg_lights.view_projection;
    let n = (m * vec4(normal, 0.)).xyw * cone.scale;
    // Maximum outward distance per unit depth across this tile.
    let gain = dot(n, cone.ray) + dot(abs(n.xy), cone.half_tile);
    // A shifted or skewed projection may not preserve dot products.
    // Bound the corresponding error anywhere inside the sphere.
    let dual = n * cone.scale;
    let back = (transpose(m) * vec4(dual.xy, 0., dual.z)).xyz;
    let edge = dot(sphere.center, n) - length(normal - back) * sphere.radius - sphere.margin;
    // The far edge maximizes the dot product for a positive gain. With
    // negative gain the near edge does. The last quarter extends forever.
    let step = DG_STEP * .25;
    let depths = f32(cell) * DG_STEP + step * (vec4(0., 1., 2., 3.) + select(0., 1., gain > 0.));
    let behind = select(vec4(0u), vec4(1u, 2u, 4u, 8u), gain * depths < vec4(edge));
    let bits = behind.x | behind.y | behind.z | behind.w;
    return select(bits, bits & 7u, cell + 1u == DG_BINS.z && gain > 0.);
}

fn dg_tag(cone: DgCone, cell: u32, sphere: DgSphere) -> u32 {
    if cone.inverse_curvature == 0. { return 0u; }
    let air = cell == DG_BINS.z;
    let last = cell + 1u == DG_BINS.z;
    let start = f32(cell) * DG_STEP;
    let center = sphere.center;
    // At clip depth w the whole tile is within slope*w of the centre
    // ray. In the normalized basis any possible contact must satisfy
    // |center - w*ray|² <= (r + w*slope)². Bound both roots, including
    // a tangent in both adjacent depth intervals.
    let r = (sphere.radius + sphere.margin) * cone.spread;
    let middle = (dot(center, cone.ray) + r * cone.slope) * cone.inverse_curvature;
    let delta = center - cone.ray * middle;
    let extent = r + middle * cone.slope;
    let square = extent * extent - dot(delta, delta);
    if square < 0. { return 15u; }
    let half = sqrt(square * cone.inverse_curvature) + sphere.margin * cone.depth_scale;
    let hi = middle + half;
    if hi < select(start, 0., air) { return 15u; }
    let lo = middle - half;
    if air {
        // Earliest four-metre interval reachable by this source. Tag 15
        // means the ray misses it altogether.
        return min(u32(max(lo, 0.) * (2. / DG_STEP)), 14u);
    }
    // Mark subdivisions outside [lo, hi]. Subdivision 3 in the last
    // slice stays open at any distance beyond the nominal end of the grid.
    let first = min(u32(max(lo - start, 0.) * (4. / DG_STEP)), select(4u, 3u, last));
    let end = min(u32(max(hi - start, 0.) * (4. / DG_STEP)), 3u) + 1u;
    return ((1u << first) - 1u) | ((15u << end) & 15u);
}

// Counts cannot exceed the broad prefix length. Keep counting a subset
// that fills up so a reader can detect its overflow and use the broad list.
const_assert DG_PREFIX_LIMIT < 256u && DG_PREFIX_LIMIT % 2u == 0u;
const_assert DG_SUBSET_LIMIT % 2u == 0u;

fn dg_store_pairs(first: u32, counts: vec4<u32>, write: vec4<bool>, pairs: vec4<u32>) {
    let room = counts < vec4(DG_SUBSET_LIMIT);
    if write.x && room.x { dg_lights.cells[dg_subset_start(first, 0u) + counts.x / 2u] = pairs.x; }
    if write.y && room.y { dg_lights.cells[dg_subset_start(first, 1u) + counts.y / 2u] = pairs.y; }
    if write.z && room.z { dg_lights.cells[dg_subset_start(first, 2u) + counts.z / 2u] = pairs.z; }
    if write.w && room.w { dg_lights.cells[dg_subset_start(first, 3u) + counts.w / 2u] = pairs.w; }
}

// Each invocation owns one list. Source order is deterministic and no
// inter-workgroup synchronization, sort, counter reset or atomic is required.
@compute @workgroup_size(16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let cell = id.x;
    let air = cell == DG_BINS.z;
    let key = vec3(id.y, id.z, select(cell, 0u, air));
    let offset = dg_offset(vec3(id.y, id.z, cell)) * dg_lights.stride;
    let cone = dg_cone(key.xy);
    let compact = dg_use_subsets();
    var lengths = vec4(0u);
    var pending = vec4(0u);
    var count = 0u;
    var first = 0u;
    for (var i = 0u; i < dg_lights.count; i++) {
        let b = dg_lights.sources[i].bounds;
        let span = select(b.xy, vec2(b.z & 65535u, b.z >> 16u), air);
        if any(key < dg_unpack(span.x)) || any(key > dg_unpack(span.y)) { continue; }
        count++;
        if count > dg_lights.capacity { break; }
        let radius = select(dg_lights.sources[i].range, dg_lights.sources[i].air_range, air);
        let sphere = dg_sphere(cone, dg_lights.sources[i].at, radius);
        let tag = dg_tag(cone, cell, sphere);
        let entry = i | (tag << 12u);
        // Each lane keeps the original order for one depth subdivision.
        // Air lanes cover ray lengths below 8, 16, 24 and 32 metres.
        // Once the broad list grows beyond the prefix, let it overwrite
        // the tail. In that case the reader never consults the tail.
        if compact && count <= DG_PREFIX_LIMIT {
            // Membership already proves the sphere overlaps this quarter.
            // Reuse its spare bits to reject back faces for direct light.
            // Reflections and fog must continue to see the whole sphere.
            var narrow = entry;
            if !air && tag != 15u && dg_lights.sources[i].shape == 2u {
                let behind = dg_back_faces(cone, cell, sphere, dg_lights.sources[i].direction);
                narrow = i | (behind << 12u);
            }
            let outside = (vec4(tag) & vec4(1u, 2u, 4u, 8u)) != vec4(0u);
            let skip = select(outside, vec4(tag) > vec4(1u, 3u, 5u, 7u), air);
            let add = select(vec4(1u), vec4(0u), skip);
            let paired = (lengths & add) != vec4(0u);
            dg_store_pairs(offset + 1u, lengths, paired, pending | vec4(narrow << 16u));
            pending = select(vec4(narrow), pending, skip);
            lengths += add;
        }
        // Hold the first entry until its neighbour arrives.
        if (count & 1u) != 0u {
            first = entry;
        } else {
            dg_lights.cells[offset + count / 2u] = first | (entry << 16u);
        }
    }
    if compact && count <= DG_PREFIX_LIMIT {
        dg_store_pairs(offset + 1u, lengths, (lengths & vec4(1u)) != vec4(0u), pending);
        dg_lights.cells[offset + 1u + DG_SUBSET_COUNTS] =
            lengths.x | (lengths.y << 8u) | (lengths.z << 16u) | (lengths.w << 24u);
    }
    let filled = min(count, dg_lights.capacity);
    if (filled & 1u) != 0u {
        dg_lights.cells[offset + 1u + filled / 2u] = first;
    }
    dg_lights.cells[offset] = count;
}
