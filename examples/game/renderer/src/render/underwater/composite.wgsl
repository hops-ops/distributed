// A late viewport material captures the resolved opaque and transparent
// landscape. The retained depth determines the real submerged ray length.
fn viewport_read_color(at:vec2<f32>)->vec3<f32> {
    let size=vec2<i32>(textureDimensions(viewport_color));
    let xy=at*vec2<f32>(size)-.5;
    let q=clamp(vec2<i32>(floor(xy)),vec2(0),size-2);
    let f=fract(xy);
    return mix(mix(textureLoad(viewport_color,q,0).rgb,textureLoad(viewport_color,q+vec2(1,0),0).rgb,f.x),
        mix(textureLoad(viewport_color,q+vec2(0,1),0).rgb,textureLoad(viewport_color,q+vec2(1),0).rgb,f.x),f.y);
}
fn viewport_read_depth(at:vec2<f32>)->f32 {
    let size=vec2<i32>(textureDimensions(viewport_depth));
    let z=textureLoad(viewport_depth,clamp(vec2<i32>(at*vec2<f32>(size)),vec2(0),size-1),0).x;
    return abs(u.projection[3][2]/(z+u.projection[2][2]));
}
fn camera_right()->vec3<f32>{return vec3(u.view[0].x,u.view[1].x,u.view[2].x);}
fn camera_up()->vec3<f32>{return vec3(u.view[0].y,u.view[1].y,u.view[2].y);}
fn camera_forward()->vec3<f32>{return -vec3(u.view[0].z,u.view[1].z,u.view[2].z);}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    return u.camera.xyz+camera_forward()+camera_right()*uv.x/u.projection[0].x+camera_up()*(2.*uv.y-1.)/u.projection[1].y;
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let uv=vec2(s.uv.x*.5+.5,1.-s.uv.y);
    let v=vec3(s.uv.x/u.projection[0].x,(2.*s.uv.y-1.)/u.projection[1].y,-1.);
    let ray=normalize(camera_right()*v.x+camera_up()*v.y+camera_forward());
    let depth=viewport_read_depth(uv);
    let distance_to_hit=depth*length(v);
    let eye_depth=max(0.,column.surface.x-u.camera.y);
    let exit=select(80.,eye_depth/max(.00001,ray.y),ray.y>.00001);
    let path=min(45.,min(distance_to_hit,exit));
    let immersion=water_immersion();
    let t=column.origin.z;
    let phase=vec2(uv.y*24.+t*1.24+column.origin.x*.03,uv.x*29.-t*.96+column.origin.y*.03);
    let motion=column.origin.w*(.25+.75*column.surface.z)*smoothstep(.06,2.,path)*immersion;
    let edge=smoothstep(0.,.04,min(min(uv.x,1.-uv.x),min(uv.y,1.-uv.y)));
    let warp=vec2(sin(phase.x)+.42*sin(phase.y*1.8),cos(phase.y)+.38*cos(phase.x*1.7))*.00185*motion*edge;
    let warped=uv+warp;
    let valid=1.-smoothstep(.08,.42+depth*.035,abs(viewport_read_depth(warped)-depth));
    let raw=viewport_read_color(uv+warp*valid);
    let absorption=water_absorption();
    let transmission=exp(-absorption*path);
    let daylight=water_light();
    let beam=clamp(climate.solar.w,0.,1.);
    let clarity=column.surface.z;
    let ambient=daylight*exp(-eye_depth*(.065+.14*(1.-clarity)));
    // More light arrives from the ceiling of the column. At grazing
    // angles the full length of water still veils distant silhouettes.
    let sky_fill=.83+.40*smoothstep(-.34,.42,ray.y);
    let scatter=water_scatter()*ambient*sky_fill;
    // Play's retained viewport contains linear radiance. The original
    // palette path uses its existing approximate transfer here. Shorten
    // the effective exposure near the bright air/water boundary.
    let adaptation=1.+(.27+.33*clarity)*smoothstep(.03,.9,eye_depth);
    let incident=select(raw*raw,raw,cinematic())*adaptation;
    var color=incident*transmission+select(scatter*scatter,palette_radiance(scatter),cinematic())*(1.-transmission);
    let sunray=water_refracted_sun();
    let hit=u.camera.xyz+ray*distance_to_hit;
    let reached=distance_to_hit<exit && distance_to_hit<40. && hit.y<column.surface.x-.02;
    let depth_below=max(0.,column.surface.x-hit.y);
    let projected=water_world(hit.xz-sunray.xz*depth_below/max(.15,-sunray.y));
    // Different facets receive the refracted sunlight. Derivatives recover
    // a normal from the actual retained depth (terrain, masonry and actors).
    let dx=dpdx(hit);let dy=dpdy(hit);
    let normal=cross(dx,dy);
    let facing=abs(dot(normal/max(.00001,length(normal)),-sunray));
    let net=light_net(projected,depth_below,.0012*distance_to_hit,t);
    if reached && climate.sun.y>.025 {
        let depth_gain=exp(-depth_below*(.145+.32*(1.-clarity)));
        let focus=net*depth_gain*facing*daylight*clarity*(.17+.83*beam);
        let tint=mix(vec3(.50,.91,1.),vec3(.95,.85,.48),water_fresh());
        color+=(incident+vec3(.046))*tint*focus*4.2*transmission;
    }
    // Integrate shafts through the same clipped view segment, projecting
    // suspended scattering to the current wave-focusing pattern above it.
    // A short deterministic quadrature avoids shimmer from random jitter.
    if path>.09 && climate.sun.y>.035 {
        let phase_gain=.26+.74*pow(max(0.,dot(ray,-sunray)),2.6);
        var shafts=0.;
        for(var i=0;i<4;i++){
            let d=(f32(i)+.5)*path/4.;
            let point=u.camera.xyz+ray*d;
            let h=max(0.,column.surface.x-point.y);
            let at=water_world(point.xz-sunray.xz*h/max(.18,-sunray.y));
            let focus=min(light_net(at,h,.06,t),1.);
            let broad=pow(.5+.5*sin(dot(at*.024543693,vec2(33.,19.))+t*.43+.62*sin(dot(at*.024543693,vec2(-17.,43.))-t*.35)),4.);
            let beam=pow(focus,1.8)*.43+broad*.57;
            let layer=exp(-h*(.24+.27*(1.-column.surface.z))-d*.19);
            shafts+=beam*layer;
        }
        let gain=shafts*.53*(1.-exp(-path*.72))*phase_gain*daylight*(.11+.89*beam);
        let tint=mix(mix(vec3(.13,.39,.54),vec3(.19,.53,.58),column.surface.w),vec3(.42,.42,.20),water_fresh());
        color+=select(tint*tint,palette_radiance(tint),cinematic())*gain*(.55+.45*clarity);
    }
    // Tiny wave lensing and absorption rise smoothly through the meniscus.
    return vec4(select(sqrt(max(color,vec3(0.))),color,cinematic()),immersion);
}
