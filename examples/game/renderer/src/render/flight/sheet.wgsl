// One tile of formed sheet metal, shared by every aircraft. Resolve the
// bevels at millimetre scale once. The fragment stage adds local stains,
// changes the paint colour and filters away the subpixel fasteners.
@group(0) @binding(0) var<storage,read_write> sheet:array<u32>;

fn grain(p:vec2<u32>)->f32{
    var h=(p.x*0x8da6b343u) ^ (p.y*0xd8163841u);
    h=(h^(h>>16u))*0x7feb352du;
    h=(h^(h>>15u))*0x846ca68bu;
    return f32(h^(h>>16u))*2.32830644e-10;
}

fn patina(uv:vec2<f32>,period:vec2<u32>)->f32{
    let x=uv*vec2<f32>(period);
    let f=fract(x);
    let t=f*f*(3.-2.*f);
    let i=vec2<u32>(x);
    let j=(i+1u)%period;
    return mix(mix(grain(i%period),grain(vec2(j.x,i.y)),t.x),
               mix(grain(vec2(i.x,j.y)),grain(j),t.x),t.y);
}

@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id:vec3<u32>) {
    let uv=(vec2<f32>(id.xy)+.5)/1024.;
    let spacing=vec2(.768,.528);
    let joint=(fract(uv*2.+.5)-.5)*spacing;
    let dist=abs(joint);
    let edge=min(dist.x,dist.y);
    let lip=1.-smoothstep(.0009,.0032,edge);
    let rim=smoothstep(.0006,.0033,edge)*(1.-smoothstep(.0033,.011,edge));
    let axis=select(vec2(0.,sign(joint.y)),vec2(sign(joint.x),0.),dist.x<dist.y);
    let pinch=1.-smoothstep(.002,.018,edge);
    // Countersunk rivets at the longerons and bulkheads, including a
    // burnished head, an oxide ring and a shallow depression around it.
    let grid=(fract(uv*vec2(24.,16.))-.5)*vec2(.064,.066);
    let along=vec2(dist.x-.022,grid.y);
    let across=vec2(grid.x,dist.y-.018);
    let d=select(across,along,dot(along,along)<dot(across,across));
    let r=length(d);
    let crown=1.-smoothstep(.002,.0061,r);
    let ring=1.-smoothstep(.0006,.0023,abs(r-.0058));
    let dent=1.-smoothstep(.004,.016,r);
    let radial=d/max(.001,r);
    let normal=axis*(.35*rim-.052*pinch)+radial*(.37*crown-.17*ring+.069*dent);
    let broad=patina(uv,vec2(7u,4u))-.5;
    let streak=patina(uv,vec2(110u,9u))-.5;
    let detail=grain(id.xy)-.5;
    let primer=patina(uv,vec2(280u,210u));
    let abrasion=smoothstep(.53,.84,primer+detail*.22)*max(rim,ring);
    let wear=.098*broad+.061*streak+.049*detail;
    let reflectance=.763+wear+.126*abrasion-.452*lip-.079*pinch-.32*ring+.14*crown;
    let polish=.49+.43*streak+.29*detail+.19*abrasion+.19*crown-.31*lip;
    let bump=normal+vec2(detail,primer-.5)*.021;
    sheet[id.y*1024u+id.x]=pack4x8unorm(vec4(.5+bump,reflectance,polish));
}
