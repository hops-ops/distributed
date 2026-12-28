// For what is drawn without the climate, and so does not know where a house is.
fn indoors(p:vec3<f32>)->f32{return 0.;}
fn without_sky(s:VertexOut,input:LitSurface,keep:f32)->LitSurface{return input;}
