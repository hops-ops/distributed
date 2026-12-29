// For what is drawn without the climate, and so does not know where a house is.
fn evening()->f32{return 0.;}
fn indoors(p:vec3<f32>)->f32{return 0.;}
fn below_clouds(p:vec3<f32>)->f32{return 1.;}
fn without_sky(s:VertexOut,input:LitSurface,keep:f32)->LitSurface{return input;}
fn of_room(c:vec4<f32>)->vec4<f32>{return c;}
fn vanished(p:vec3<f32>)->bool{return false;}
