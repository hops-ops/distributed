// What a lit shader knows of the fitting room, in place of the rooms, caves and street
// lamps of the pit (climate.wgsl, homeless.wgsl).
const STAGE:bool=true;
struct Stage {
    // Where the middle of the softbox hangs, and the square of how far the face is from it.
    lamp:vec4<f32>,
    // Half of its width and half of its height, in metres.
    across:vec4<f32>,
    along:vec4<f32>,
    // Turns the grain of the soft edges, another way in each frame of a still picture.
    turn:vec4<f32>,
}
@group(1) @binding(0) var<uniform> stage:Stage;
fn grain_turn()->f32{return stage.turn.x;}
fn evening()->f32{return 0.;}
fn indoors(p:vec3<f32>)->f32{return 0.;}
fn of_room(c:vec4<f32>)->vec4<f32>{return c;}
fn vanished(p:vec3<f32>)->bool{return false;}
// A lamp two metres away gives the feet less than the face, and the paper behind less again:
// by the square of the distance, and by how far aside of its front a place lies. The rim
// lamp hangs about as high and shares it.
fn below_clouds(p:vec3<f32>)->f32{
    let way=p-stage.lamp.xyz;
    let near=dot(way,way);
    let front=normalize(cross(stage.across.xyz,stage.along.xyz));
    return min(stage.lamp.w/near*max(dot(front,way),0.)*inverseSqrt(near),3.);
}
// The softbox along a ray from a place: a hot middle over the bulb, and nothing beside it.
// Times the colour of the key light it is what a mirror shows there; a wet eye mirrors a
// fortieth of that, and more towards its rim. In the pit it is nothing.
fn softbox(at:vec3<f32>,ray:vec3<f32>)->f32{
    let front=cross(stage.across.xyz,stage.along.xyz);
    let facing=dot(front,ray);
    if facing>=0. {return 0.;}
    let hit=at+ray*(dot(front,stage.lamp.xyz-at)/facing)-stage.lamp.xyz;
    let p=vec2(dot(hit,stage.across.xyz)/dot(stage.across.xyz,stage.across.xyz),
        dot(hit,stage.along.xyz)/dot(stage.along.xyz,stage.along.xyz));
    let inside=1.-smoothstep(vec2(.94),vec2(1.),abs(p));
    let area=4.*length(front);
    return inside.x*inside.y*(.83+.56*exp(-2.5*dot(p,p)))*stage.lamp.w/area;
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
    for(var i=0u;i<light_count();i++) {
        let way=u.light_position[i].xyz;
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
            open+=much*open_around(map,place,.5*u.shadow_filters[i].x,4.);
        }
    }
    let v=open/around;
    let c=fragment_diffuse.rgb/vesper_own;
    let share=max(vec3(v),((v*(2.0404*c-.3324)-4.7951*c+.6417)*v+2.7552*c+.6903)*v);
    // The renderer adds `fill` itself. Nobody scatters it: skin gives back all of it here.
    m.light_map=share*(m.light_map+fill)/vesper_own-fill;
    return m;
}
