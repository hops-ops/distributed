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
    inverse_len2: f32,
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
    let slope = length(scale.xy / size);
    return DgCone(scale, spread, ray, 1. / dot(ray,ray), slope, sqrt(norms.z));
}

fn dg_tag(cone: DgCone, cell: u32, p: vec3<f32>, radius: f32) -> u32 {
    if cone.depth_scale < 1.e-6 { return 0u; }
    let clip = dg_lights.view_projection * vec4(p, 1.);
    let center = vec3(clip.xy, clip.w) * cone.scale;
    let air = cell == DG_BINS.z;
    let last = cell + 1u == DG_BINS.z;
    let start = f32(cell) * DG_STEP;
    let pad = 1.e-4 * (1. + length(p) + radius);
    let zmax = clip.w + (radius + pad) * cone.depth_scale;
    let limit = select(min(start + DG_STEP, zmax), zmax, air || last);
    // Every point in this tile is within slope * W of the centre ray at
    // depth W. Enlarge the sphere by that upper bound, then intersect it
    // with the centre ray. Keep a shared boundary in both subdivisions.
    let extent = (radius + pad) * cone.spread + max(0., limit) * cone.slope;
    let middle = dot(center, cone.ray) * cone.inverse_len2;
    let delta = center - cone.ray * middle;
    let square = extent * extent - dot(delta, delta);
    if square < 0. { return 15u; }
    let half = sqrt(square * cone.inverse_len2) + pad * cone.depth_scale;
    let lo = middle - half;
    if air {
        // Earliest four-metre interval reachable by this source. Tag 15
        // means the ray misses it altogether.
        return min(u32(max(lo, 0.) * (2. / DG_STEP)), 14u);
    }
    let hi = middle + half;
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
        let tag = dg_tag(cone, cell, dg_lights.sources[i].at, radius);
        let entry = i | (tag << 12u);
        // Each lane keeps the original order for one depth subdivision.
        // Air lanes cover ray lengths below 8, 16, 24 and 32 metres.
        // Once the broad list grows beyond the prefix, let it overwrite
        // the tail. In that case the reader never consults the tail.
        if compact && count <= DG_PREFIX_LIMIT {
            let outside = (vec4(tag) & vec4(1u, 2u, 4u, 8u)) != vec4(0u);
            let skip = select(outside, vec4(tag) > vec4(1u, 3u, 5u, 7u), air);
            let add = select(vec4(1u), vec4(0u), skip);
            let paired = (lengths & add) != vec4(0u);
            dg_store_pairs(offset + 1u, lengths, paired, pending | vec4(entry << 16u));
            pending = select(vec4(entry), pending, skip);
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
