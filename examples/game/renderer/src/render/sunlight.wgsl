// The sun, or the moon at night, throws its shadows through two maps: the first of
// all that is around, the second of what is close to the eye (shade.rs).

// Half of how wide the sun is, for each metre to what stands in its way.
const SUN:f32=.0047;
// How a place on a surface lies in one of the maps. `n` is the way out of the surface.
struct Spot {
    // 1 off the map, 0 where the surface faces away, and less where the map has to tell.
    lit:f32,
    uv:vec2<f32>,
    here:f32,
    // Of the depth and of the map, for each metre.
    deep:f32,
    scale:f32,
    // How much deeper the surface is for each metre across the light.
    slope:vec2<f32>,
    // Where the taps around it begin.
    way:vec2<f32>,
}
fn spot(map:i32,at:vec3<f32>,n:vec3<f32>)->Spot{
    var p:Spot;
    let m=u.shadow_matrices[map];
    let q=(m*vec4(at,1.)).xyz;
    p.lit=1.;
    if any(abs(q.xy)>vec2(1.)) || q.z>1. {return p;}
    let right=vec3(m[0].x,m[1].x,m[2].x);
    let up=vec3(m[0].y,m[1].y,m[2].y);
    let down=vec3(m[0].z,m[1].z,m[2].z);
    p.deep=length(down);
    let facing=-dot(n,down)/p.deep;
    p.lit=0.;
    // A lamp near by is wide, and some of it still shines a little past the edge. Its light
    // would end there at a line, which a white shirt shows.
    if facing<=select(0.,-.25,STAGE) {return p;}
    p.lit=-1.;
    let wide=length(right);
    p.scale=.5*wide;
    p.uv=q.xy*vec2(.5,-.5)+.5;
    // The surface itself goes up and down across a texel and across the light
    // that is gathered: compare with where it is.
    p.slope=vec2(dot(n,right),-dot(n,up))/(wide*max(facing,.12));
    let texel=1./(f32(textureDimensions(shadow_atlas).x)*p.scale);
    p.here=q.z-p.deep*texel*(.5+abs(p.slope.x)+abs(p.slope.y));
    let turn=6.2831853*fract(52.9829189*fract(dot(noise_coordinate(),vec2(.06711056,.00583715)))+grain_turn());
    p.way=vec2(cos(turn),sin(turn));
    return p;
}
// How much of `taps` places in a circle so many metres wide has nothing before the light.
fn open_around(map:i32,p:Spot,wide:f32,taps:f32)->f32{
    var way=p.way;
    var lit=0.;
    for(var k=0.;k<taps;k+=1.){
        way=mat2x2(-.7373688,.6754902,-.6754902,-.7373688)*way;
        let o=way*wide*sqrt((k+.5)/taps);
        lit+=textureSampleCompareLevel(shadow_atlas,shadow_sampler,p.uv+o*p.scale,map,p.here+p.deep*dot(o,p.slope));
    }
    return lit/taps;
}
// How much of a light is seen from a place through one of the maps. `lamp` is half of how
// wide the light is, as SUN. The fitting room has two such lamps on large pictures: fewer
// taps for each do, when 64 frames are one picture or the figure moves. The search takes
// more: where it misses a thin lock of hair before a forehead, there is a bright dot. Not
// so inside the hair, which has the most pixels to search for.
fn seen(map:i32,at:vec3<f32>,n:vec3<f32>,lamp:f32)->f32{
    var p=spot(map,at,n);
    if p.lit>=0. {return p.lit;}
    if edge_known>0. {return open_around(map,p,edge_known,16.);}
    let size=f32(textureDimensions(shadow_atlas).x);
    let texel=1./(size*p.scale);
    // How far away is what stands in its way?
    let reach=max(max(.08,.5*lamp)*select(1.,.4,under_hair),2.*texel);
    let search=select(select(select(12.,16.,STAGE),8.,under_hair),3.,hairy);
    var gap=0.;
    var hits=0.;
    for(var k=0.;k<search;k+=1.){
        p.way=mat2x2(-.7373688,.6754902,-.6754902,-.7373688)*p.way;
        let o=p.way*reach*pow((k+.5)/search,.7);
        let there=p.here+p.deep*dot(o,p.slope);
        let stands=textureLoad(shadow_atlas,vec2<i32>((p.uv+o*p.scale)*size),map,0);
        if stands<there {gap+=there-stands; hits+=1.;}
    }
    if hits==0. {return 1.;}
    // Each place there is in the light or not, and that shows as dots between the hairs.
    // What part of the search is open has no edge. The square keeps the gaps as dark.
    if under_hair {let open=1.-hits/search; return open*open;}
    // Narrower than the search, or a pixel here and there finds nothing of an edge
    // that is there, or nothing but it.
    let soft=clamp(lamp*gap/(hits*p.deep),1.4*texel,.75*reach);
    if hits==search && soft<.5*reach {return 0.;}
    // A wide edge shows its grain.
    return open_around(map,p,soft,select(select(select(16.,24.,soft>1.5*texel),8.,STAGE),2.,hairy));
}
fn sunlit(at:vec3<f32>,n:vec3<f32>)->f32{
    if !RECEIVE_SHADOW {return 1.;}
    // three-rs reuses the two-layer atlas even with one active shadow.
    // Inactive matrices are zeroed each frame. Orthographic maps have w=1.
    let close=u.shadow_matrices[1];
    if close[3].w==0. {return seen(0,at,n,SUN);}
    let q=abs((close*vec4(at,1.)).xy);
    let far=smoothstep(.85,.97,max(q.x,q.y));
    var lit=0.;
    if far<1. {lit+=(1.-far)*seen(1,at,n,SUN);}
    if far>0. {lit+=far*seen(0,at,n,SUN);}
    return lit;
}
// The way to the sun, or to the moon.
fn sun_ray()->vec3<f32>{
    let m=u.shadow_matrices[0];
    return -normalize(vec3(m[0].z,m[1].z,m[2].z));
}
// A fire in a bowl shines over its rim, and not on the foot below. Only the light of
// such a fire reaches so far (`REACH` in fire.rs). Its flames are a metre wide: what is
// among them is dark before them.
fn over_rim(i:u32,at:vec3<f32>)->f32{
    if u.light_params[i].x<12. {return 1.;}
    let way=at-u.light_position[i].xyz;
    let far=length(way);
    return smoothstep(.55,1.2,far)*(1.-.97*smoothstep(.38,.80,-way.y/max(far,.01))*smoothstep(.50,.75,far));
}
// How much brighter the sun is on a surface to an eye that is used to a room.
var<private> dazzle:vec3<f32>=vec3(1.);
// The sun gets through what is drawn, and is on both of its sides.
var<private> translucent:bool=false;
// Flesh carries red light a little way under the edge of a shadow, and less of
// the green: the edge is warm, where on cloth or stone it is grey.
var<private> flesh:bool=false;
// Hair has a grain of its own, and nobody sees that of its shadows: few taps do.
var<private> hairy:bool=false;
// The locks under those hairs, of which only gaps are seen.
var<private> under_hair:bool=false;
// How wide the edge of a shadow is, where that is known: what stands before the teeth are the
// lips. Looking for something so close found it in one pixel and not in the next, and that
// was black dots on the teeth.
var<private> edge_known:f32=0.;
// How much of the light on a scalp the single hairs take. No map has a shadow of them.
var<private> combed:f32=0.;
// How much of the light of the lamps a cloth throws into its own folds (stage.wgsl).
var<private> thrown_in:f32=0.;
// How much of the light of a lamp on a place of skin comes out right there. The rest comes
// out nearby, and in the creator `vesper_scatter` adds it (avatar/scattered.wgsl).
var<private> vesper_own:vec3<f32>=vec3(1.);
// A moving surface may provide the world normal of the shadow receiver.
// Use the smooth posed skin before fine coat detail perturbs its normal.
var<private> receiver_normal:vec3<f32>;
// How much of the light of a lamp gets to a place: none through the walls of a house.
// A flame is no point, and does not shine on what faces away from it, however rough
// that is.
fn lamplit(lamp:vec3<f32>,at:vec3<f32>,n:vec3<f32>)->f32{
    let to=lamp-at;
    let near=dot(to,to);
    let through=1.-abs(indoors(at+.1*n)-indoors(lamp));
    return through*smoothstep(-.05,.15,dot(n,to)/sqrt(near))*near/(near+.25);
}
// Skin asks for its second highlight before the light loop does: look for each lamp once.
// It is 1 more than how much of the lamp is seen. The pit has only the sun.
var<private> lamp_seen:array<f32,2>;
fn transform_light_color(s:VertexOut,i:u32,color:vec3<f32>)->vec3<f32>{
    if all(color<=vec3(0.)) {return color;}
    var out=receiver_normal;
    if dot(out,out)<1.e-12 {
        out=normalize((vec4(s.normal,0.)*u.view).xyz)*select(-1.,1.,fragment_front);
    }
    if light_type(i)==1. {return over_rim(i,s.position)*lamplit(u.light_position[i].xyz,s.position,out)*color;}
    if light_type(i)!=0. {return color;}
    if u.shadow_params[i].x==0. {return dazzle*color;}
    // Every lamp of the fitting room has a map of its own, and says how wide it is.
    let map=select(0,i32(u.shadow_params[i].x)-1,STAGE);
    if lamp_seen[map]==0. {
        let far_side=translucent && dot(out,u.light_position[i].xyz)<0.;
        let side=select(out,-out,far_side);
        if STAGE {lamp_seen[map]=1.+seen(map,s.position,side,u.shadow_filters[i].x);}
        else {lamp_seen[map]=1.+sunlit(s.position,side);}
    }
    let lit=lamp_seen[map]-1.;
    return (1.-combed)*dazzle*below_clouds(s.position)*select(vec3(lit),pow(vec3(lit),vec3(.6,.88,1.)),flesh)*color;
}
