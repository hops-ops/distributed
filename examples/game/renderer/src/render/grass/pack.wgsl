@group(0) @binding(4) var<storage,read> patches:array<u32>;
@group(0) @binding(6) var<storage,read_write> stems:array<Blade>;
struct DrawIndexed {
    indices: u32, instances: atomic<u32>, first_index: u32,
    base_vertex: i32, first_instance: u32,
}
@group(0) @binding(8) var<storage,read_write> draws:array<DrawIndexed,5>;

// Each ribbon pair shares a range allocated by the CPU. Reserve once per
// nonempty level of the block, then compact its two 32-lane masks in order.
var<workgroup> occupied:array<atomic<u32>,4>;
var<workgroup> first:array<u32,2>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) invocation:vec3<u32>) {
    let id = invocation.x;
    let lane = id & 63u;
    let batch = patches[id >> 6u];
    let level = (batch >> 1u) & 3u;
    let blade = grow(id,batch);
    let bit = 1u << (lane & 31u);
    let alive = blade.root.w != 0.;
    let reach = length(turf.eye.xyz-blade.root.xyz);
    // grass_row has already moved each redundant row exactly onto its
    // neighbour. Distant flowers still need the half-row for the colour dot.
    let dot_head = blade.root.w<0. && blade.tip.w>2.5;
    let merged = (level==0u && reach>=turf.near_end)
              || (level==2u && reach>=turf.far_end && !dot_head);
    let bucket = (level & 1u) | u32(merged);
    let pair = level & 2u;
    if alive { atomicOr(&occupied[2u*bucket+(lane >> 5u)], bit); }
    workgroupBarrier();
    if lane<2u {
        let count = countOneBits(atomicLoad(&occupied[2u*lane]))
                  + countOneBits(atomicLoad(&occupied[2u*lane+1u]));
        if count>0u {
            first[lane] = atomicAdd(&draws[pair+lane].instances,count);
        }
    }
    // Once the entire spike has zero scale, only its ribbon remains.
    if blade.root.w<0. && level<2u && grass_dot(reach)<1. {
        let head = atomicAdd(&draws[4].instances,1u);
        stems[arrayLength(&stems)-1u-head] = blade;
    }
    workgroupBarrier();
    if alive {
        let low = atomicLoad(&occupied[2u*bucket]);
        let high = atomicLoad(&occupied[2u*bucket+1u]);
        let prefix = bit - 1u;
        let rank = select(countOneBits(low & prefix), countOneBits(low) + countOneBits(high & prefix), lane>=32u);
        stems[grass_slot(turf.starts,pair+bucket,first[bucket]+rank)] = blade;
    }
}
