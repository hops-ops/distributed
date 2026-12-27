// Periodic value noise at four nested scales. World length is 5120 m.
// The base and the tops erode at different rates. The high frequency
// octaves round the sides and punch gaps through thin sections.
@group(0) @binding(0) var<storage,read_write> density:array<f32>;
fn cell(p:vec3<i32>,period:i32)->f32{
    let q=vec3<u32>((p+period*4)%vec3<i32>(period));
    var h=(q.x*0x8da6b343u) ^ (q.y*0xd8163841u) ^ (q.z*0xcb1ab31fu);
    h=(h^(h>>16u))*0x7feb352du;
    h=(h^(h>>15u))*0x846ca68bu;
    return f32(h^(h>>16u))*2.32830644e-10;
}
fn vapor(p:vec3<f32>,n:i32)->f32{
    let x=p*f32(n);
    let a=vec3<i32>(floor(x));
    let f=fract(x);
    let t=f*f*f*(f*(f*6.-15.)+10.);
    let a00=mix(cell(a,n),cell(a+vec3(1,0,0),n),t.x);
    let a10=mix(cell(a+vec3(0,1,0),n),cell(a+vec3(1,1,0),n),t.x);
    let a01=mix(cell(a+vec3(0,0,1),n),cell(a+vec3(1,0,1),n),t.x);
    let a11=mix(cell(a+vec3(0,1,1),n),cell(a+vec3(1,1,1),n),t.x);
    return mix(mix(a00,a10,t.y),mix(a01,a11,t.y),t.z);
}
@compute @workgroup_size(8,8,1)
fn main(@builtin(global_invocation_id) id:vec3<u32>){
    let f=(f32(id.z)+.5)/24.;
    let pos=(vec2<f32>(id.xy)+.5)/256.;
    let p=vec3(pos+vec2(-.036,.019)*f,.037+.088*f)+vec3(.193,.633,.324);
    let warp=vec2(vapor(p,8),vapor(p+.274,8));
    let samplePoint=p+vec3(warp*.041,0.);
    let broad=vapor(samplePoint,5);
    let heap=vapor(samplePoint,12);
    let rough=vapor(p-.064,24);
    let curls=vapor(samplePoint,53);
    let wisps=vapor(p,103);
    let concentration=broad*.449+heap*.242+rough*.155+curls*.097+wisps*.057;
    let base=.072+.093*warp.x;
    let depth=smoothstep(base-.08,base+.11,f)*(1.-smoothstep(.34,1.08,f));
    let mass=concentration-.479-.245*(1.-depth);
    let cloud=smoothstep(.0,.162,mass)*depth;
    density[id.x+id.y*256u+id.z*65536u]=cloud;
}
