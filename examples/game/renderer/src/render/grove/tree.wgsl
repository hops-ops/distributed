// A picture of a tree turns to the eye, and stands in front of the tree that it takes
// over from.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let root=p+u.model[3].xyz;
    if arriving(n)<=0. {return p;}
    let to=root+vec3(0.,.5*n.y,0.)-u.camera.xyz;
    let away=length(to);
    let right=normalize(cross(to,vec3(0.,1.,0.))+vec3(1.e-6,0.,0.));
    let up=cross(right,to/away);
    let near=1.-min(.5,n.x/away);
    return placed(u.camera.xyz+near*(to+n.x*(right*uv.x+up*uv.y)));
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let key=fract(s.local_normal.z);
    // The card is flat. Its normal says how steeply one looks down.
    var toward=normalize(cross(dpdx(s.position),dpdy(s.position)));
    toward*=sign(dot(toward,u.camera.xyz-s.position));
    let steep=asin(clamp(toward.y,-1.,1.))+.10*(key-.5);
    let view=step(.25,steep)+step(.70,steep);
    let corner=vec2(select(-.5,.5,key>.5)*s.uv.x+.5,.5-.5*s.uv.y);
    let seen=textureSample(album,album_sampler,(vec2(s.uv1.x*VIEWS+view,s.uv1.y)+corner)/ALBUM);

    let season=u.custom[0].x;
    let evergreen=s.uv1.y>4.5;
    let birch=s.uv1.y>2.5 && s.uv1.y<3.5;
    // In winter only the wood is left.
    let bare=season>2.5 && !evergreen;
    let leaves=select(seen.a,0.,bare);
    let cover=leaves+seen.r*(1.-leaves);
    let dither=fract(52.982*fract(dot(floor(s.clip.xy),vec2(.06711,.005838))));
    let part=1.25*cover*arriving(s.local_normal);
    if part<.06 {discard;}
    let there=clamp(part+.25*(dither-.5),0.,1.);

    let tone=2.*seen.g/max(seen.a,.01);
    let lift=2.*seen.b/max(seen.a,.01)-1.;
    // As TreeCoverModel::mesh colours them in autumn.
    var green=s.color.rgb;
    if !evergreen && season>1.5 {
        green=green.ggb*vec3(1.08,mix(select(.46,.80,birch),.96,fract(key*17.3)),.62)+vec3(.25*green.r,0.,0.);
    }
    let bark=select(vec3(.27,.225,.175),vec3(.50,.48,.43),birch);
    // Twigs are darker, and where a pixel is not full there are only some.
    let wood=bark*mix(.50,1.,smoothstep(.35,.9,seen.r));
    var color=mix(wood,green*tone,leaves/max(cover,.01));
    // It lies on the tops of tufts, which are the light ones, and dark needles show between.
    // On twigs it lies all over a crown.
    let tufts=.75*smoothstep(.35,1.05,tone+.35*lift);
    let twigs=.62*smoothstep(-1.1,.3,lift+.3*(tone-.7));
    let load=clamp(climate.ground.x*1.4,0.,1.)*select(tufts,twigs,bare);
    color=mix(color,SNOW,load);

    // A crown is round, and so is each of its tufts.
    let side=normalize(cross(vec3(0.,1.,0.),toward)+vec3(1.e-6,0.,0.));
    let round=vec2(.9*s.uv.x,lift);
    let face=normalize(side*round.x+cross(toward,side)*round.y+toward*sqrt(max(.05,1.-dot(round,round))));
    let ray=s.position-u.camera.xyz;
    // Some of the sun comes through the leaves.
    let through=.35*climate.solar.w*far_below_clouds(ray)*vec3(1.,.95,.70)*leaves*(1.-load);
    let lit=daylit(color,face,ray)+color*through;
    let end=land_end(ray);
    return vec4(mix(palette_radiance(lit),palette_radiance(end),lost(length(ray),.5*s.local_normal.y)),there);
}
