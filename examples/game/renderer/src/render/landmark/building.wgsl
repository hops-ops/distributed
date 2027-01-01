fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    if absent() {return vec3(0.);}
    return before((u.model*vec4(p,1.)).xyz);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let there=arriving(s);
    let p=s.local_normal;
    let ray=s.position-u.camera.xyz;
    var own=normalize(cross(dpdx(p),dpdy(p)));
    own*=-sign(dot(outward(own),ray));
    if there<=0. {discard;}

    // The picture that looks at this side of it.
    let look=u.custom[0];
    var view=0.;
    var at=vec2(p.x,-p.z);
    if own.y<.35 {
        let front=abs(own.z)>abs(own.x);
        view=select(select(4.,2.,own.x>0.),select(3.,1.,own.z>0.),front);
        at=vec2(select(-p.z,p.x,front),(2.*p.y/look.z-1.)*look.y);
    }
    let inside=clamp(.5+.5*at/look.y,vec2(.005),vec2(.995));
    let pixels=vec2<f32>(textureDimensions(album))/ALBUM;
    let fine=log2(max(1.,length(ray)*.0011*pixels.x/(2.*look.y)));
    let seen=textureSampleLevel(album,album_sampler,(vec2(view,look.x)+inside)/ALBUM,min(fine,3.));
    // One sees through a gate.
    if seen.a<.25 {discard;}

    let load=clamp(climate.ground.x*1.4,0.,1.)*smoothstep(.25,.6,own.y);
    let bricks=u.custom[4];
    let bricked=p.y<bricks.w || (bricks.w<0. && abs(view-1.)<.5);
    let paint=select(select(u.custom[1].rgb,bricks.rgb,bricked),u.custom[2].rgb,view<.5);
    var color=seen.rgb*seen.rgb;
    // How much of it is a door, before its boards are painted, which may be blue too.
    let door=max(0.,color.b-max(color.r,color.g));
    color.b-=door;
    color=color*mix(vec3(1.),paint,clamp((.5-seen.a)*8.,0.,1.))+door*u.custom[3].rgb;
    color=mix(color,SNOW,load);
    var lit=daylit(color,outward(own),ray);
    // Somebody is at home.
    let night=1.-smoothstep(.07,.67,climate.sun.w);
    lit+=vec3(1.,.52,.20)*.8*night*max(0.,2.*seen.a-1.);
    let end=land_end(ray);
    return vec4(mix(palette_radiance(lit),palette_radiance(end),lost(length(ray),p.y)),there);
}
