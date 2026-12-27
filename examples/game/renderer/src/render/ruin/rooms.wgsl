// What the walls of a house and the glass in them have to know alike.

// Which way a face goes up, along its two sides: `h` is the height of a place
// `on` it. Shorter than 1 the more level the face is.
fn uphill(on:vec2<f32>,h:f32)->vec2<f32>{
    let x=dpdx(on); let y=dpdy(on);
    let d=x.x*y.y-x.y*y.x;
    let g=vec2(dpdx(h)*y.y-dpdy(h)*x.y,dpdy(h)*x.x-dpdx(h)*y.x)/select(d,1.e-12,abs(d)<1.e-12);
    return g/max(length(g),1.);
}
// Where a house opens so that one sees who is in it: its near walls and its
// roof, but not the floor.
fn opened(s:VertexOut)->f32{
    let v=s.view_position;
    let hero=indoors(vec3(climate.wonder.z,climate.house[1].x-1.,climate.wonder.w));
    let room=hero*(1.-smoothstep(2.7,3.4,length(v.xy)))*smoothstep(.2,1.1,climate.edge.z+v.z)*step(.25,climate.edge.z);
    // What one stands on stays.
    let floor=indoors(s.position)*(1.-smoothstep(.02,.10,s.position.y-climate.house[1].z));
    return max(room,sight_mask(vec2(0.),0.,v))*(1.-step(.01,floor));
}
// What a ray meets in a hall: its walls, bright where they have windows.
fn hall(at:vec3<f32>,ray:vec3<f32>,day:f32)->vec3<f32>{
    let walls=mix(climate.house[0].xy,climate.house[0].zw,step(vec2(0.),ray.xz))-at.xz;
    let far=walls/select(ray.xz,vec2(1.e-4),abs(ray.xz)<vec2(1.e-4));
    let high=at.y+ray.y*min(far.x,far.y)-climate.house[1].z;
    let window=smoothstep(.7,1.1,high)*(1.-smoothstep(1.9,2.3,high));
    return vec3(.11,.095,.075)*day+.55*window*climate.haze.rgb;
}
