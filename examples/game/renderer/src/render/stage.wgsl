// What a lit shader knows of the fitting room, in place of the rooms, caves and street
// lamps of the pit (climate.wgsl, homeless.wgsl).
const STAGE:bool=true;
struct Softbox {
    // Where its middle hangs, and the square of how far the face is from it.
    middle:vec4<f32>,
    // Half of its width and half of its height, in metres. The first ends in 1 if it is round.
    across:vec4<f32>,
    along:vec4<f32>,
}
struct Stage {
    // In the order of the lights: the key, and the rim behind the figure.
    lamps:array<Softbox,2>,
    // Turns the grain of the soft edges, another way in each frame of a still picture.
    turn:vec4<f32>,
}
@group(1) @binding(0) var<uniform> stage:Stage;
fn grain_turn()->f32{return stage.turn.x;}
// How far the expression of the face has moved the skin under each hair of a beard
// (`Wardrobe::whiskers`).
@group(1) @binding(1) var<storage,read> whiskers:array<vec4<f32>>;
fn whisker(hair:u32)->vec3<f32>{return whiskers[hair].xyz;}
fn evening()->f32{return 0.;}
fn indoors(p:vec3<f32>)->f32{return 0.;}
fn cinematic()->bool {return false;}
fn palette_radiance(c:vec3<f32>)->vec3<f32>{return c;}
fn of_room_linear(c:vec4<f32>)->vec4<f32>{return c;}
fn of_room(c:vec4<f32>)->vec4<f32>{return c;}
fn vanished(p:vec3<f32>)->bool{return false;}
// A lamp two metres away gives the feet less than the face, and the paper behind less again:
// by the square of the distance, and by how far aside of its front a place lies. The rim
// lamp hangs about as high and shares it.
fn below_clouds(p:vec3<f32>)->f32{
    let key=stage.lamps[0];
    let way=p-key.middle.xyz;
    let near=dot(way,way);
    let front=normalize(cross(key.across.xyz,key.along.xyz));
    return min(key.middle.w/near*max(dot(front,way),0.)*inverseSqrt(near),3.);
}
// A lamp along a ray from a place: a hot middle over the bulb, and nothing beside it.
// Times the colour of its light it is what a mirror shows there. A mirror that is not quite
// smooth blurs it, by `rough` metres for each metre to the lamp, across and up. Only an eye is
// such a mirror. As large as they are, our lamps cover half of a pupil there, with a pale disc:
// it sees them from further away. Much smaller they are pinpoints. In the pit it is nothing.
fn softbox(lamp:u32,at:vec3<f32>,ray:vec3<f32>,rough:vec2<f32>)->f32{
    let box=stage.lamps[lamp];
    let front=cross(box.across.xyz,box.along.xyz);
    let facing=dot(front,ray);
    if facing>=0. {return 0.;}
    let back=1.15*(at-box.middle.xyz);
    let far=-dot(front,back)/facing;
    let hit=back+ray*far;
    let size=vec2(length(box.across.xyz),length(box.along.xyz));
    let p=vec2(dot(hit,box.across.xyz),dot(hit,box.along.xyz))/(size*size);
    let edge=rough*far/size;
    // The wider the blur, the fainter.
    let round=box.across.w==1.;
    let inside=(1.-smoothstep(1.-edge,1.+edge,select(abs(p),vec2(length(p),0.),round)))/max(edge,vec2(1.));
    let area=select(4.,3.14,round)*size.x*size.y;
    return .95*inside.x*inside.y*(.83+.56*exp(-2.5*dot(p,p)))*box.middle.w/area;
}
// The sky and the floor light from everywhere, and a chin, a collar or an arm keeps some of
// that off. Black lamps around the figure (fitting.rs) have only their shadows: how many of
// them a place sees, by how much each would shine on it, is how much of the light it gets.
// Skin gives some of what it gets to the skin beside it, in its own colour: the fit of
// Jimenez and others, Practical Real-Time Strategies for Accurate Indirect Occlusion, 2016.
fn without_sky(s:VertexOut,input:LitSurface,keep:f32)->LitSurface{
    var m=input;
    let n=normalize((vec4(m.normal,0.)*u.view).xyz);
    var out=receiver_normal;
    if dot(out,out)<1.e-12 {out=n;}
    var fill=vec3(0.);
    // Without the lamps, what a place sees on the average.
    var around=.02;
    var open=.015;
    var lamps=vec3(0.);
    for(var i=0u;i<light_count();i++) {
        let way=u.light_position[i].xyz;
        if light_type(i)==0. {lamps+=u.light_color[i].rgb;}
        if light_type(i)==3. {
            fill=mix(u.light_params[i].xyz,u.light_color[i].rgb,.5*dot(n,way)+.5);
        } else if u.shadow_params[i].x>0. && all(u.light_color[i].rgb<=vec3(0.)) {
            let much=dot(n,way);
            if much<=0. {continue;}
            around+=much;
            let map=i32(u.shadow_params[i].x)-1;
            let place=spot(map,s.position,out);
            if place.lit>=0. {open+=much*place.lit; continue;}
            // Four of them, and each so wide that nobody sees an edge.
            open+=much*open_around(map,place,.5*u.shadow_filters[i].x,select(4.,1.,hairy));
        }
    }
    let v=open/around;
    let c=fragment_diffuse.rgb/vesper_own;
    let share=max(vec3(v),((v*(2.0404*c-.3324)-4.7951*c+.6417)*v+2.7552*c+.6903)*v);
    // The renderer adds `fill` itself. Nobody scatters it: skin gives back all of it here.
    m.light_map=share*(m.light_map+fill)/vesper_own-fill;
    // What takes the sky from a fold is cloth with the lamps on it. Without its light a
    // fold in a white shirt is a black smear.
    m.light_map+=thrown_in*max(around-open-.005,0.)/around*c*lamps;
    return m;
}
