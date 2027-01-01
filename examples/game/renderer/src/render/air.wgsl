// A thing in the haze of the weather. That of the temple is thicker.
fn hazed_linear(base:vec3<f32>,s:VertexOut)->vec3<f32> {
    let c=impact_light(base,s.position,s.normal,u.view);
    let thick=smoothstep(climate.fog.x,climate.fog.y,-s.view_position.z);
    if climate.caves[0].z>1.5 {return mix(c,palette_radiance(climate.land.rgb),thick);}
    let ray=s.position-u.camera.xyz;
    if cinematic() {
        // Integrate haze on the actual sightline, including when the eye is
        // above the low-lying layer. The room fade still handles streaming.
        // A sheltered room does not fill with the light of the outdoor sky.
        let away=length(ray);
        if away<.1 {return c;}
        let shelter=1.-.92*max(underground(s.position),min(indoors(s.position),indoors(u.camera.xyz)));
        return aerial_perspective(c,ray,away,u.camera.y,s.position.y,shelter);
    }
    if thick<=0. {return c;}
    let end=palette_radiance(land_end(ray));
    return mix(c,end*(1.-.94*underground(s.position)),thick*lost(length(ray),s.position.y));
}
fn hazed(base:vec3<f32>,s:VertexOut)->vec3<f32> {return hazed_linear(palette_radiance(base),s);}
// And as much of it as its room shows of itself. Behind the rest lies the land far off.
fn seen_by(c:vec4<f32>,s:VertexOut,there:f32)->vec4<f32> {
    let near=hazed_linear(c.rgb,s);
    if there>=1. {return vec4(near,c.a);}
    return vec4(mix(air_at(s.position,climate.fog.y),near,there),c.a);
}
// The last step for what stands or moves in a room.
fn of_room(c:vec4<f32>)->vec4<f32> {
    let s=fragment_surface;
    return seen_by(palette_output(c),s,present(s.position));
}
fn of_room_linear(c:vec4<f32>)->vec4<f32> {
    let s=fragment_surface;
    return seen_by(c,s,present(s.position));
}
fn vanished(p:vec3<f32>)->bool {return present(p)<=0.;}
// The same for the ground, and for what lies or grows on it.
fn aired(c:vec4<f32>,s:VertexOut)->vec4<f32> {return seen_by(palette_output(c),s,ground_present(s.position));}
fn aired_linear(c:vec4<f32>,s:VertexOut)->vec4<f32> {return seen_by(c,s,ground_present(s.position));}
// Foam on the water leaves only the water.
fn thinned(c:vec4<f32>,s:VertexOut)->vec4<f32> {return vec4(hazed(c.rgb,s),c.a*ground_present(s.position));}
fn thinned_linear(c:vec4<f32>,s:VertexOut)->vec4<f32> {return vec4(hazed_linear(c.rgb,s),c.a*ground_present(s.position));}
// What a thing goes over into that is `end` metres off.
fn air_at(p:vec3<f32>,end:f32)->vec3<f32> {
    let ray=p-u.camera.xyz;
    let hill=hidden(ray);
    var air=vec3(0.);
    if hill<1. {air=behind(ray);}
    if hill>0. {
        // As far as the end of the haze, or to where the plain is nearer.
        let far=ray*min(max(1.,end/length(ray)),max(1.,u.camera.y)/max(-ray.y,.0001));
        air=mix(air,hillside(far,u.camera.y+far.y),hill);
    }
    return palette_radiance(air)*(1.-.94*underground(p));
}
// What is brighter than a frame can hold levels off. It keeps its colour longer
// than its light, where each channel by itself would end in white.
fn held(c:vec3<f32>)->vec3<f32> {
    if cinematic() {return c;}
    let most=max(c.r,max(c.g,c.b));
    if most<=.80 {return c;}
    let over=most-.80;
    let level=.80+.20*over/(over+.20);
    return mix(c*(level/most),vec3(level),.35*over/(over+1.));
}
