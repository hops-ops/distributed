// Fetch one of the volume's horizontal slices. Integrating at voxel
// centres removes the need to interpolate vertically on the dense path.
fn layerIndex(coord:vec2<u32>,layer:u32)->u32{
    let q=coord&vec2(255u);
    return q.x+q.y*256u+layer*65536u;
}
fn cloudLayer(p:vec2<f32>,layer:u32)->vec4<f32>{
    let point=(p+clockTime()*vec2(-5.2,2.71))*.05-.5;
    let i=vec2<u32>(floor(fract(point/256.)*256.));
    let f=fract(point);
    let a=unpack4x8unorm(cloudCells[layerIndex(i,layer)]);
    let b=unpack4x8unorm(cloudCells[layerIndex(i+vec2(1u,0u),layer)]);
    let c=unpack4x8unorm(cloudCells[layerIndex(i+vec2(0u,1u),layer)]);
    let d=unpack4x8unorm(cloudCells[layerIndex(i+vec2(1u,1u),layer)]);
    return mix(mix(a,b,f.x),mix(c,d,f.x),f.y);
}
fn cloudShadow(p:vec3<f32>)->f32{
    let projection=p.xz+SUN.xz*((790.-p.y)/SUN.y);
    return (.698+.302*cloudLayer(projection,0u).z)*(1.-.793*rainAt(p.xz*vec2(1.,-1.)));
}
fn mirroredSky(p:vec3<f32>,ray:vec3<f32>)->vec3<f32>{
    let air=twilight(ray);
    let uv=p.xz+ray.xz*((964.-p.y)/max(.091,ray.y));
    let vapor=cloudLayer(uv,0u);
    let mask=smoothstep(.08,.374,ray.y)*vapor.w;
    let lit=mix(vec3(.47,.56,.662),vec3(.946,.897,.793),vapor.z);
    let edge=max(0.,-ray.x)*vec3(.379,.137,.084)*vapor.z;
    let dusk=vec3(.08,.105,.191)+vec3(.146,.176,.25)*vapor.z+edge;
    return mix(air,mix(lit,dusk,flight.light.x),mask*.761);
}
