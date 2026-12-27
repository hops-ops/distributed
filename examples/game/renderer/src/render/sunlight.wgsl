// The sun, or the moon at night, throws its shadows through two maps: the first of
// all that is around, the second of what is close to the eye (shade.rs).

// Half of how wide the sun is, for each metre to what stands in its way.
const SUN:f32=.0047;
// How much of it is seen from a place through one of the maps. `n` is the way out
// of the surface there.
fn seen(map:i32,at:vec3<f32>,n:vec3<f32>)->f32{
    let m=u.shadow_matrices[map];
    let q=(m*vec4(at,1.)).xyz;
    if any(abs(q.xy)>vec2(1.)) || q.z>1. {return 1.;}
    let right=vec3(m[0].x,m[1].x,m[2].x);
    let up=vec3(m[0].y,m[1].y,m[2].y);
    let down=vec3(m[0].z,m[1].z,m[2].z);
    let deep=length(down);
    let facing=-dot(n,down)/deep;
    if facing<=0. {return 0.;}
    let wide=length(right);
    let size=f32(textureDimensions(shadow_atlas).x);
    // Of the map, for each metre.
    let scale=.5*wide;
    let texel=1./(size*scale);
    let uv=q.xy*vec2(.5,-.5)+.5;
    // The surface itself goes up and down across a texel and across the light
    // that is gathered: compare with where it is.
    let slope=vec2(dot(n,right),-dot(n,up))/(wide*max(facing,.12));
    let here=q.z-deep*texel*(.5+abs(slope.x)+abs(slope.y));
    let turn=6.2831853*fract(52.9829189*fract(dot(noise_coordinate(),vec2(.06711056,.00583715))));
    // How far away is what stands in its way?
    let reach=max(.08,2.*texel);
    var way=vec2(cos(turn),sin(turn));
    var gap=0.;
    var hits=0.;
    for(var k=0;k<12;k++){
        way=mat2x2(-.7373688,.6754902,-.6754902,-.7373688)*way;
        let o=way*reach*(f32(k)+.5)/12.;
        let there=here+deep*dot(o,slope);
        let stands=textureLoad(shadow_atlas,vec2<i32>((uv+o*scale)*size),map,0);
        if stands<there {gap+=there-stands; hits+=1.;}
    }
    if hits==0. {return 1.;}
    if hits==12. {return 0.;}
    let soft=clamp(SUN*gap/(hits*deep),.8*texel,reach);
    var lit=0.;
    for(var k=0;k<16;k++){
        way=mat2x2(-.7373688,.6754902,-.6754902,-.7373688)*way;
        let o=way*soft*sqrt((f32(k)+.5)/16.);
        lit+=textureSampleCompareLevel(shadow_atlas,shadow_sampler,uv+o*scale,map,here+deep*dot(o,slope));
    }
    return lit/16.;
}
fn sunlit(at:vec3<f32>,n:vec3<f32>)->f32{
    if !RECEIVE_SHADOW {return 1.;}
    let q=abs((u.shadow_matrices[1]*vec4(at,1.)).xy);
    let far=smoothstep(.85,.97,max(q.x,q.y));
    var lit=0.;
    if far<1. {lit+=(1.-far)*seen(1,at,n);}
    if far>0. {lit+=far*seen(0,at,n);}
    return lit;
}
// The way to the sun, or to the moon.
fn sun_ray()->vec3<f32>{
    let m=u.shadow_matrices[0];
    return -normalize(vec3(m[0].z,m[1].z,m[2].z));
}
// How much brighter the sun is on a surface to an eye that is used to a room.
var<private> dazzle:f32=1.;
// How much of the light of a lamp gets to a place: none through the walls of a house.
// A flame is no point, and does not shine on what faces away from it, however rough
// that is.
fn lamplit(lamp:vec3<f32>,at:vec3<f32>,n:vec3<f32>)->f32{
    let to=lamp-at;
    let near=dot(to,to);
    let through=1.-abs(indoors(at+.1*n)-indoors(lamp));
    return through*smoothstep(-.05,.15,dot(n,to)/sqrt(near))*near/(near+.25);
}
fn transform_light_color(s:VertexOut,i:u32,color:vec3<f32>)->vec3<f32>{
    if all(color<=vec3(0.)) {return color;}
    let out=normalize((vec4(s.normal,0.)*u.view).xyz)*select(-1.,1.,fragment_front);
    if light_type(i)==1. {return lamplit(u.light_position[i].xyz,s.position,out)*color;}
    if light_type(i)!=0. {return color;}
    if u.shadow_params[i].x==0. {return dazzle*color;}
    return dazzle*sunlit(s.position,out)*color;
}
// The light that comes through a leaf with this normal from the other side. Against
// the sun it is brightest. The sky shines through whichever way the leaf hangs.
fn through_leaf(at:vec3<f32>,n:vec3<f32>)->vec3<f32>{
    let sun=climate.sun.xyz;
    let toward=max(dot(normalize(at-u.camera.xyz),sun),0.);
    let through=max(0.,-dot(n,sun))*(.40+.55*toward*toward*toward);
    var beam=vec3(0.);
    if through>.02 {beam=climate.solar.rgb*climate.solar.w*through*sunlit(at,sun);}
    return beam+mix(vec3(.022,.048,.094),vec3(.56,.62,.48),climate.sun.w);
}
