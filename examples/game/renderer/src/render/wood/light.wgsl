// Shared by the air of a wood and what floats in it.
fn camera_right()->vec3<f32>{return vec3(u.view[0].x,u.view[1].x,u.view[2].x);}
fn camera_up()->vec3<f32>{return vec3(u.view[0].y,u.view[1].y,u.view[2].y);}
fn camera_forward()->vec3<f32>{return -vec3(u.view[0].z,u.view[1].z,u.view[2].z);}
// A sheet a metre before the eye that fills the view.
fn pane(uv:vec2<f32>)->vec3<f32>{
    return u.camera.xyz+camera_forward()+camera_right()*uv.x/u.projection[0].x+camera_up()*(2.*uv.y-1.)/u.projection[1].y;
}
// How much of the sun reaches a point in the air, from the shadow map.
fn sunbeam(at:vec3<f32>)->f32{
    for(var i=0u;i<light_count();i++){
        let settings=u.shadow_params[i];
        if settings.x<=0. {continue;}
        let layer=u32(settings.x)-1u;
        let q=u.shadow_matrices[layer]*vec4(at,1.);
        let uv=q.xy/q.w*vec2(.5,-.5)+.5;
        if any(uv<vec2(0.)) || any(uv>vec2(1.)) || q.z>q.w {return 0.;}
        return textureSampleCompareLevel(shadow_atlas,shadow_sampler,shadow_map_uv(i,uv*u.shadow_scales[i].xy),i32(layer),q.z/q.w+settings.y);
    }
    return 0.;
}
