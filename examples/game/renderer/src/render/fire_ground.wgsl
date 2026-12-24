// The same continuous field clips living stems and paints the soil beneath.
// Wrapping each neighbour separately interpolates across signed room edges.
fn burn_at(q:vec2<i32>)->vec2<f32>{
    let wrapped=(q+1280)%1280;
    let room=wrapped/40;
    let page=burn_data[1u+u32(room.y*32+room.x)];
    if page==0u {return vec2(0.);}
    let local=wrapped%40;
    let index=u32(local.y*40+local.x);
    let pair=unpack4x8unorm(burn_data[page+(index>>1u)]);
    return select(pair.xy,pair.zw,(index&1u)!=0u);
}

fn fire_ground(p:vec2<f32>,grain:f32,drift:f32)->vec2<f32>{
    // A stationary ripple in the edge breaks up the metre lattice. It is
    // bounded so that a full sample of wet ground remains a firebreak.
    // Most rooms are cold. Away from a doorway the local page alone
    // can reject every root without touching its three neighbours.
    let room=vec2<i32>(floor(p/40.));
    let page=(room+32)%32;
    let inner=abs(p-vec2<f32>(room)*40.-20.);
    if burn_data[1u+u32(page.y*32+page.x)]==0u && max(inner.x,inner.y)<19. {
        return vec2(0.);
    }
    let wave=p*.78539816;
    let curl=sin(2.*wave.yx+sin(wave*3.));
    let q=p-.5+.285*curl+.17*vec2(grain,drift);
    let corner=vec2<i32>(floor(q));
    let f=fract(q);
    let south=mix(burn_at(corner),burn_at(corner+vec2(1,0)),f.x);
    let north=mix(burn_at(corner+vec2(0,1)),burn_at(corner+vec2(1,1)),f.x);
    let cell=mix(south,north,f.y);
    let edge=smoothstep(.03,.92,cell.x);
    return vec2(mix(cell.x,edge,.62),cell.y);
}
