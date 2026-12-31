// The whole screen, while the hero stands in a drawn room.
fn camera_right()->vec3<f32>{return vec3(u.view[0].x,u.view[1].x,u.view[2].x);}
fn camera_up()->vec3<f32>{return vec3(u.view[0].y,u.view[1].y,u.view[2].y);}
fn camera_forward()->vec3<f32>{return -vec3(u.view[0].z,u.view[1].z,u.view[2].z);}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    return u.camera.xyz+camera_forward()+camera_right()*uv.x/u.projection[0].x+camera_up()*(2.*uv.y-1.)/u.projection[1].y;
}
// Which gateways the line of sight passes: X on the way in, Y on the way out.
fn passes(eye:vec3<f32>,hit:vec3<f32>)->vec2<bool>{
    var through=vec2(false);
    for(var i=0;i<4;i++){
        let s=f32(i%2)*2.-1.;
        let e=select(eye.zyx,eye,i<2)*vec3(s,1.,1.);
        let h=select(hit.zyx,hit,i<2)*vec3(s,1.,1.);
        if (e.x<20.)==(h.x<20.) {continue;} // both on one side
        let at=mix(e,h,(20.-e.x)/(h.x-e.x));
        if opening(at.zy-vec2(0.,look.sills[i]))>0. {through=through|vec2((h.x<20.),(h.x>20.));}
    }
    return through;
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let at=vec2(s.uv.x*.5+.5,1.-s.uv.y);
    let pixel=1./vec2<f32>(textureDimensions(viewport_depth));
    let place=camera_right()*s.uv.x/u.projection[0].x+camera_up()*(2.*s.uv.y-1.)/u.projection[1].y+camera_forward();
    let hit=u.camera.xyz+place*viewport_read_depth(at);
    let middle=vec3(look.room.x,0.,look.room.y);
    let through=passes(u.camera.xyz-middle,hit-middle);
    if through.y {discard;}
    // It runs out over the world from where the hero came in.
    let q=(at-.5)*vec2(pixel.y/pixel.x,-1.)*5.;
    let ragged=veil_noise(hit.xz*.9)+.5*veil_noise(hit.xz*2.7+hit.y);
    let away=min(distance(hit,look.heart.xyz),70.);
    let within=select(look.room.w-away-3.*ragged*smoothstep(0.,8.,away),9.,through.x);
    if within<0. {discard;}
    front=.05;
    let ray=normalize(place);
    if look.room.z<.5 {
        let wet=smoothstep(1.6,.2,within)*.75;
        return palette_output(vec4(painting(at,q,ray,pixel)*(1.-wet),smoothstep(0.,.35,within)));
    }
    let crest=exp(-within*1.6);
    return palette_output(vec4(neon(at,place*front,ray,pixel,climate.wonder.zw)+mix(NEON_COOL,NEON_WARM,crest)*crest*1.6,1.));
}
