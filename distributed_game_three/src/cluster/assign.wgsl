@group(0) @binding(0) var<storage,read_write> dg_lights: DgLightGrid;

fn dg_unpack(bits: u32) -> vec3<u32> {
    return vec3(bits, bits >> 8u, bits >> 16u) & vec3(255u);
}

// Each invocation owns one list. Source order is deterministic and no
// inter-workgroup synchronization, sort, counter reset or atomic is required.
@compute @workgroup_size(16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let cell = id.x;
    let air = cell == DG_BINS.z;
    let key = vec3(id.y, id.z, select(cell, 0u, air));
    let offset = dg_offset(vec3(id.y, id.z, cell)) * dg_lights.stride;
    var count = 0u;
    var first = 0u;
    for (var i = 0u; i < dg_lights.count; i++) {
        let b = dg_lights.sources[i].bounds;
        let span = select(b.xy, vec2(b.z & 65535u, b.z >> 16u), air);
        if any(key < dg_unpack(span.x)) || any(key > dg_unpack(span.y)) { continue; }
        count++;
        if count > dg_lights.capacity { break; }
        // All source indices fit in 16 bits. Hold the first until its
        // neighbour arrives, writing a pair with a single storage store.
        if (count & 1u) != 0u {
            first = i;
        } else {
            dg_lights.cells[offset + count / 2u] = first | (i << 16u);
        }
    }
    let filled = min(count, dg_lights.capacity);
    if (filled & 1u) != 0u {
        dg_lights.cells[offset + 1u + filled / 2u] = first;
    }
    dg_lights.cells[offset] = count;
}
