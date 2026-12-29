// For what is drawn without the climate, and so does not know where a house is.
fn evening()->f32{return 0.;}
fn indoors(p:vec3<f32>)->f32{return 0.;}
fn below_clouds(p:vec3<f32>)->f32{return 1.;}
fn without_sky(s:VertexOut,input:LitSurface,keep:f32)->LitSurface{return input;}
fn air_at(p:vec3<f32>,end:f32)->vec3<f32>{return u.fog_color.rgb;}
