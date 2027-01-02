// For what is drawn without the climate, and so does not know where a house is.
fn evening()->f32{return 0.;}
fn indoors(p:vec3<f32>)->f32{return 0.;}
fn below_clouds(p:vec3<f32>)->f32{return 1.;}
fn without_sky(s:VertexOut,input:LitSurface,keep:f32)->LitSurface{return input;}
fn cinematic()->bool {return false;}
fn palette_radiance(c:vec3<f32>)->vec3<f32>{return c;}
fn of_room_linear(c:vec4<f32>)->vec4<f32>{return c;}
fn of_room(c:vec4<f32>)->vec4<f32>{return c;}
fn vanished(p:vec3<f32>)->bool{return false;}
// Only the fitting room has lamps of a stated size (stage.wgsl).
const STAGE:bool=false;
// The grain of a figure turns with the frames that the temporal pass adds up (`vesper_frame`).
var<private> grain_turned:f32=0.;
fn grain_turn()->f32{return grain_turned;}
fn turn_grain(to:f32){grain_turned=to;}
fn softbox(lamp:u32,at:vec3<f32>,ray:vec3<f32>,rough:vec2<f32>)->f32{return 0.;}
