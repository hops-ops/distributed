// Gray-Scott reaction-diffusion: one chemical feeds on the other and both
// spread. The feed and kill rates drift slowly over the tile, so spots, mazes
// and coral meet and never settle. The tile wraps at every edge.
@group(0) @binding(0) var<uniform> now:vec4<f32>; // seconds, 1 to sow afresh
@group(0) @binding(1) var<storage,read> before:array<vec2<f32>>;
@group(0) @binding(2) var<storage,read_write> after:array<vec2<f32>>;
const N:i32=256;
fn at(p:vec2<i32>)->vec2<f32>{
    let q=p&vec2(N-1);
    return before[q.x+q.y*N];
}
fn roll(p:vec2<f32>)->f32{return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
@compute @workgroup_size(8,8) fn main(@builtin(global_invocation_id) id:vec3<u32>){
    let p=vec2<i32>(id.xy);
    if now.y>.5 {
        let sown=.5*step(.94,roll(floor(vec2<f32>(p)/5.)));
        after[p.x+p.y*N]=vec2(1.-sown,sown);
        return;
    }
    let here=at(p);
    let near=at(p+vec2(1,0))+at(p-vec2(1,0))+at(p+vec2(0,1))+at(p-vec2(0,1));
    let far=at(p+vec2(1,1))+at(p-vec2(1,1))+at(p+vec2(1,-1))+at(p-vec2(1,-1));
    let spread=.2*near+.05*far-here;
    let uv=vec2<f32>(p)*6.2831853/f32(N);
    let zone=.5+.5*sin(uv.x+1.2*sin(uv.y+now.x*.031)+now.x*.043);
    let feed=mix(.0367,.0545,zone);
    let kill=mix(.0615,.0620,zone);
    let made=here.x*here.y*here.y;
    after[p.x+p.y*N]=clamp(here+vec2(spread.x-made+feed*(1.-here.x),
        .5*spread.y+made-(feed+kill)*here.y),vec2(0.),vec2(1.));
}
