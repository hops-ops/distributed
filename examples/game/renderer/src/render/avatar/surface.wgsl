// A photographed skin is only a color map. Read the rest off its sRGB values:
// fine dark detail is a pit or a hair, and redder skin is smoother.
const VESPER_GRAY=vec3(.299,.587,.114);
fn vesper_photo(uv:vec2<f32>,level:f32)->vec3<f32> {
    return srgb_output(textureSampleLevel(color_map,color_sampler,uv,level).rgb);
}
// The color, with a height in w: how much brighter it is than its surroundings.
// Mip 2.5 blurs by about 2 texels. Anything broader is color, because a vein
// or a patch of hair is dark without being a groove.
fn vesper_height(uv:vec2<f32>,level:f32)->vec4<f32> {
    let color=vesper_photo(uv,level);
    return vec4(color,dot(color-vesper_photo(uv,max(level,2.5)),VESPER_GRAY));
}
fn vesper_oil(color:vec3<f32>,uv:vec2<f32>)->f32 {
    // Mip 5 blurs by about 16 texels.
    let bright=dot(color-vesper_photo(uv,5.),VESPER_GRAY);
    return clamp(.58-.9*bright-.8*max(color.r-color.g-.1,0.),.3,.85);
}
// The slope along +u and +v, then the roughness. Four taps lie one texel out,
// at the mip whose texels span three quarters of a pixel. Magnified, that is
// still a whole texel, as nearer taps would see the step between two. Far
// away both mips of the height meet, so relief fades instead of shimmering.
fn vesper_skin(uv:vec2<f32>)->vec3<f32> {
    let size=vec2<f32>(textureDimensions(color_map));
    let dx=dpdx(uv)*size;
    let dy=dpdy(uv)*size;
    let reach=max(1.,.75*sqrt(max(dot(dx,dx),dot(dy,dy))));
    let level=log2(reach);
    // From here on both heights are the same mip: no relief is left, only roughness.
    if level>=2.5 {return vec3(0.,0.,vesper_oil(vesper_photo(uv,level),uv));}
    let x=vec2(reach/size.x,0.);
    let y=vec2(0.,reach/size.y);
    let left=vesper_height(uv-x,level);
    let right=vesper_height(uv+x,level);
    let above=vesper_height(uv-y,level);
    let below=vesper_height(uv+y,level);
    // Any stronger and stubble reads as sandpaper.
    let slope=vec2(right.w-left.w,below.w-above.w)*3.5/reach;
    return vec3(slope,vesper_oil(.25*(left+right+above+below).rgb,uv));
}

// The imported standard material has already evaluated its normal, color
// and roughness maps. Normals and view vectors below are in view space.
fn vesper_relief(s:VertexOut,n:vec3<f32>,height:f32)->vec3<f32> {
    return vesper_tilt(s,n,vec2(dpdx(height),dpdy(height)));
}
// The same for a height that rises so many metres to the next pixel, right and down.
fn vesper_tilt(s:VertexOut,n:vec3<f32>,rise:vec2<f32>)->vec3<f32> {
    let dx=dpdx(s.view_position);
    let dy=dpdy(s.view_position);
    let a=cross(dy,n);
    let b=cross(n,dx);
    let det=dot(dx,a);
    let gradient=rise.x*a+rise.y*b;
    return normalize(n-gradient*sign(det)/max(1.e-11,abs(det)));
}

// The local sky and ground are already animated by the room clock and
// weather. Broaden the horizon reflection as the surface gets rougher.
fn vesper_horizon(ray:vec3<f32>,rough:f32)->vec3<f32> {
    let world=(transpose(u.view)*vec4(ray,0.)).xyz;
    let width=.09+.71*rough;
    let sky=smoothstep(-width,width,world.y-.053);
    let band=exp(-vesper_sq((world.y-.14)/width));
    var light=u.ambient.rgb;
    for(var i=0u;i<light_count();i++) {
        if light_type(i)==3. {
            let ground=u.light_params[i].rgb*vec3(.51,.47,.42);
            let air=u.light_color[i].rgb*(1.23-.45*max(world.y,0.));
            light+=mix(ground,air,sky)+band*air*.37;
        }
    }
    return light*.31831;
}

// Habitats reserves a directional light for lightning. Its initial
// direction and radiance are zero. Taking normalize(0) can poison the
// entire specular sum, even when multiplied by a black light.
fn vesper_key(i:u32)->bool {
    return light_type(i)==0. && any(u.light_color[i].rgb>vec3(0.));
}

fn vesper_lobe(wide:f32,x:f32)->f32 {
    return exp(-.5*x*x/(wide*wide))/(2.5066*wide);
}
// A hair in the light from `l`: Marschner et al. 2003 with the fits of Karis
// ("Physically Based Hair Shading in Unreal", 2016), after hair.brdf.glsl of
// threepipe (Apache-2.0, Copyright 2026 repalash, THIRD_PARTY_LICENSES.md).
// The scales reflect the light as it is, a little towards the root. What goes
// through the hair, and what is reflected inside it towards the tip, takes on
// its color. `run` goes from the root to the tip.
fn vesper_strand(run:vec3<f32>,v:vec3<f32>,l:vec3<f32>,color:vec3<f32>,wide:f32,lit:f32,thin:f32)->vec3<f32> {
    let sl=clamp(dot(run,l),-1.,1.);
    let sv=clamp(dot(run,v),-1.,1.);
    let lp=l-sl*run;
    let vp=v-sv*run;
    let cp=dot(lp,vp)*inverseSqrt(dot(lp,lp)*dot(vp,vp)+1.e-4);
    let ch=sqrt(clamp(.5+.5*cp,0.,1.));
    let cd=sqrt(clamp(.5+.5*(sl*sv+sqrt((1.-sl*sl)*(1.-sv*sv))),.05,1.));
    // Each strand of a lock is turned a little differently.
    let tilt=sl+sv+.08*vesper_strands;
    let edge=1.-sqrt(clamp(.5+.5*dot(v,l),0.,1.));
    let outside=vec3(.64,.49,.35)*vesper_lobe(1.41*wide*max(ch,.1),tilt+.14*ch)*.25*ch*(.0465+.9535*pow(edge,5.));
    let through=vesper_lobe(.5*wide,tilt-.035)*exp(-3.65*cp-3.98)*pow(color,vec3(.5/cd));
    let within=vesper_lobe(2.*wide,tilt-.14)*exp(17.*cp-16.78)*.065*pow(color,vec3(.4/cd));
    // A strand seen from its end shines without limit.
    return min(lit*(outside+within)+thin*through,vec3(1.5));
}

// Pores, in millimetres of the skin at rest: they neither stretch with an atlas nor swim
// when the body moves. `vesper_hash4` is Dave Hoskins' hash43 (MIT). The cells and the pits
// are those of "nobody" by Ediz Ege Mercan (MIT), as in faceSkin.frag.glsl of threepipe,
// but give the slope instead of the height: see vesper/THIRD_PARTY_LICENSES.md.
fn vesper_hash4(q:vec3<f32>)->vec4<f32> {
    var p=fract(q.xyzx*vec4(.1031,.1030,.0973,.1099));
    p+=dot(p,p.wzxy+33.33);
    return fract((p.xxyz+p.yzzw)*p.zywx);
}
// Cells in space that the skin cuts through, raised between narrow grooves. The slope is
// the way up from the grooves, between the nearest middle and the next.
fn vesper_cells(p:vec3<f32>)->vec3<f32> {
    let at=floor(p);
    var first=vec4(0.,0.,0.,9.);
    var second=first;
    var tall=0.;
    for(var k=0;k<27;k++) {
        let o=vec3(f32(k%3),f32(k/3%3),f32(k/9))-1.;
        let h=vesper_hash4(at+o+512.);
        let way=o+.08+.84*h.xyz-fract(p);
        let far=dot(way,way);
        if far<first.w {second=first; first=vec4(way,far); tall=.35+.65*h.w;}
        else if far<second.w {second=vec4(way,far);}
    }
    let a=sqrt(first.w);
    let b=sqrt(second.w);
    return tall*4.*exp(-4.*(b-a))*(first.xyz/max(a,1.e-4)-second.xyz/b);
}
// Points in space, so many millimetres apart. The closer one is, the deeper its pit.
fn vesper_pits(place:vec3<f32>,apart:f32)->vec3<f32> {
    let at=floor(place/apart);
    var deepest=0.;
    var slope=vec3(0.);
    for(var k=0;k<27;k++) {
        let o=vec3(f32(k%3),f32(k/3%3),f32(k/9))-1.;
        let h=vesper_hash4(at+o+512.);
        let way=(o+h.xyz-fract(place/apart))*apart;
        let far=length(way);
        let wide=.1+.16*h.w;
        let t=clamp((far-.1)/wide,0.,1.);
        let deep=1.-t*t*(3.-2.*t);
        if deep>deepest {deepest=deep; slope=-6.*t*(1.-t)/wide*way/max(far,1.e-4);}
    }
    return slope;
}
// `much` is 1 on the smooth skin of a face. Both patterns fade before they are finer than
// two pixels, on a cheek that turns away as well as far from the eye.
fn vesper_pores(s:VertexOut,n:vec3<f32>,place:vec3<f32>,much:f32)->vec3<f32> {
    let right=dpdx(place);
    let down=dpdy(place);
    let pixel=max(length(right),length(down));
    let net=much*(1.-smoothstep(.3,.6,pixel));
    let pit=much*(1.-smoothstep(.1,.3,pixel));
    var slope=vec3(0.);
    if net>0. {slope=.08*net*vesper_cells(place/.95);}
    if pit>0. {slope+=.075*pit*vesper_pits(place,1.15);}
    return vesper_tilt(s,n,.001*vec2(dot(slope,right),dot(slope,down)));
}

// Creases of a face, where its movements push the skin together: how deep each is, in
// millimetres. `place` is on the chart of faces, in millimetres from its middle and up. A line is
// where it is on everyone, and `squeezed` is the share of the skin around it that is gone.
fn vesper_line(off:f32,wide:f32)->f32 {
    return exp(-vesper_sq(off/wide));
}
// The same again and again, so far apart.
fn vesper_lines(at:f32,apart:f32,wide:f32)->f32 {
    return vesper_line((fract(at/apart)-.5)*apart,wide);
}
fn vesper_creases(place:vec2<f32>,squeezed:f32,pixel:f32)->f32 {
    let turned=place.x;
    let at=vec2(abs(turned),place.y);
    // A line is a millimetre wide.
    let fine=1.-smoothstep(.4,1.1,pixel);
    if squeezed<.01 || fine==0. {return 0.;}
    let much=smoothstep(.03,.3,squeezed);
    // No line of a face is straight or has the same depth all along.
    let loose=vesper_noise(at*.11)+.5*vesper_noise(at*.29)-.75;
    // Across the forehead, and no two alike. Brows that go up take little of it away, and a frown
    // more, which has other lines. Above the nose, where both pull, these stop.
    let brow=smoothstep(1617.,1630.,at.y)*(1.-smoothstep(30.,52.,at.x))
        *smoothstep(.01,.05,squeezed)*(1.-smoothstep(.07,.13,squeezed))
        *(1.-min(1.2*vesper_gauss(at,vec2(0.,1632.),vec2(15.,17.)),1.));
    let row=floor(at.y/8.7);
    let own=vesper_hash(vec2(row,3.));
    let bow=(own-.5)*3.+1.2*sin(.075*turned+6.3*own)-.0016*at.x*at.x;
    let across=(.3+.25*own)*brow*(.65+.35*sin(.11*turned+17.*own))
        *vesper_line(at.y-8.7*(row+.5)-bow,1.1+.5*own);
    // Two between the brows.
    let frown=vesper_gauss(at,vec2(7.,1611.),vec2(7.,13.));
    var deep=.7*frown*vesper_line(at.x-7.-.12*(at.y-1611.)-1.5*loose,.9);
    // A fan beside the eye, from its outer corner.
    let fan=at-vec2(45.,1598.);
    let far=length(fan);
    let side=smoothstep(3.,9.,far)*(1.-smoothstep(17.,30.,far))*smoothstep(-.1,.35,fan.x/max(far,.1));
    let turn=atan2(fan.y,fan.x);
    deep+=.34*side*vesper_line((fract(turn/.3+.5*loose)-.5)*.3*far,.6);
    // Under the eye, along its lid.
    let lid=(at-vec2(31.,1601.))*vec2(.8,1.);
    let round=length(lid);
    let under=smoothstep(4.,9.,-lid.y)*smoothstep(11.,14.,round)*(1.-smoothstep(19.,25.,round));
    deep+=.20*under*vesper_lines(round+2.*loose,4.,.6);
    // On both sides of the nose, when it is wrinkled.
    let bridge=vesper_gauss(at,vec2(8.,1592.),vec2(7.,9.));
    deep+=.28*bridge*vesper_lines(at.y-.7*at.x+2.*loose,4.2,.6);
    return (deep*much+across)*fine;
}

// The oil on skin mirrors twice: sharply off the pores, and broadly off the skin as a
// whole. The light loop has the sharp highlight alone. Give half of it to the broad one.
fn vesper_mirror(n:vec3<f32>,l:vec3<f32>,view:vec3<f32>,h:vec3<f32>,rough:f32)->f32 {
    let nl=clamp(dot(n,l),0.,1.);
    return nl*ggx(rough*rough,nl,clamp(dot(n,view),0.,1.),clamp(dot(n,h),0.,1.));
}
// `through` is the share of the light on the other side of an ear that comes out here.
fn vesper_lamps(s:VertexOut,m:LitSurface,normal:vec3<f32>,view:vec3<f32>,through:vec3<f32>)->vec3<f32> {
    // The light loop roughens a curve that a pixel does not resolve. So do both of these.
    let bend=max(abs(dpdx(normal)),abs(dpdy(normal)));
    // Gone before `near` switches off, 8 m away.
    let close=smoothstep(-8.,-5.,s.view_position.z);
    if close==0. {return vec3(0.);}
    let sharp=min(max(m.roughness,.045)+max(bend.x,max(bend.y,bend.z)),1.);
    let broad=normalize(mix(m.normal,normal,.7));
    // The head is in the way of a lamp on its other side.
    let side=normalize(u.model[0].xyz)*sign(s.uv1.x-.5);
    var shine=vec3(0.);
    for(var i=0u;i<light_count();i++) {
        if vesper_key(i) {
            let l=(u.view*vec4(u.light_position[i].xyz,0.)).xyz;
            let sum=l+view;
            let h=sum*inverseSqrt(max(dot(sum,sum),1.e-12));
            let fresnel=.04+.96*pow(1.-clamp(dot(view,h),0.,1.),5.);
            let oil=.5*fresnel*(vesper_mirror(broad,l,view,h,min(sharp+.2,1.))-vesper_mirror(m.normal,l,view,h,sharp));
            let behind=.31831*max(-dot(normal,l),0.)*smoothstep(-.1,.3,dot(side,u.light_position[i].xyz));
            shine+=transform_light_color(s,i,u.light_color[i].rgb)*(oil+behind*through);
        }
    }
    return close*shine;
}

// What the lamps give a place that looks along `n`. scatter.rs has the same for a texel.
fn vesper_nearby(s:VertexOut,n:vec3<f32>)->vec3<f32> {
    var light=vec3(0.);
    for(var i=0u;i<light_count();i++) {
        if vesper_shines(i) {
            let lamp=vesper_light(s,i);
            light+=max(dot(n,lamp.way),0.)*transform_light_color(s,i,lamp.color);
        }
    }
    return .31831*light;
}

fn transform_surface(s:VertexOut,base:LitSurface)->LitSurface {
    var m=base;
    m.shadow_position=vec3(1.e6);
    let kind=u.custom[7].x;
    let near=u.custom[7].y;
    // As a constant this keeps the code of portraits out of the programs for the others, where
    // two dozen figures would pay for its size.
    let portrait=PORTRAIT && near>=2.;
    // A ribbon of hair has its direction in the normal (src/hair.rs).
    let grown=portrait && kind==5.;
    hairy=grown;
    under_hair=portrait && kind==4.;
    let normal=normalize(select(s.normal,s.tangent.xyz,grown));
    if grown {m.normal=normal;}
    // The whole locks cast the shadows, and these hairs lie inside. Look for the lamps
    // from the outside of a lock.
    var outside=s;
    if portrait {outside.position+=.004*receiver_normal;}
    let view=normalize(-s.view_position);
    let photo=(kind==1. || kind==3.) && vesper_photographed();
    // The material sampled a tile of pores. Up close the skin has its own below.
    if kind==1. || kind==3. {m.normal=normalize(mix(m.normal,normal,near));}
    if photo {
        // The bitangent runs along +v. The meshes of a software adapter have neither
        // (compact.rs), and no relief.
        let skin=vesper_skin(s.uv);
        if abs(s.tangent.w)>.5 {
            m.normal=normalize(m.normal-normalize(s.tangent.xyz)*skin.x-normalize(s.bitangent)*skin.y);
        }
        m.roughness=mix(skin.z,.62,vesper_growth);
    }
    // The relief that is finer than a millimetre.
    var fine=m.normal-normal;
    let fres=1.-clamp(dot(m.normal,view),0.,1.);
    let color=vesper_film.color;
    var through=vec3(0.);
    var sky=vec3(0.);
    var lit=vec3(0.);
    if kind==1. || kind==3. {
        let scattered=PORTRAIT && vesper_own.r<1.;
        flesh=!scattered;
        var thin=.115;
        var lips=0.;
        var place=vec3(s.uv1,s.uv2.x)*1000.;
        var pores=.6;
        var crease=0.;
        if kind==1. {
            // The chart travels with the facial expressions. Red contains
            // a thickness mask, blue the signed detail of folds and lips.
            let dermis=textureSample(mr_map,mr_sampler,s.uv1).rgb;
            let xy=vec2(abs(s.uv1.x-.5)*180.,s.uv1.y*240.+1470.);
            lips=vesper_gauss(xy,vec2(0.,1533.),vec2(20.,6.5));
            let tear=vesper_gauss(xy,vec2(31.,1597.55+4.9*vesper_sq((xy.x-31.)/16.)),vec2(14.,.76));
            thin=.095+dermis.r*.71;
            let grain=vesper_noise(s.uv1*vec2(179.,245.))-.5;
            m.normal=vesper_relief(s,m.normal,(dermis.b-.5)*.0011*near);
            place=vec3((s.uv1.x-.5)*180.,xy.y,s.color.a*1000.);
            // Above 2, alpha is not the depth but how thin an ear is (template.rs), and too
            // steep for pores. Red goes three times as far through one as green and blue:
            // the fit is from "nobody" too.
            let mm=7.*(3.-s.color.a);
            through=vec3(.22,.085,.06)*exp(-vec3(.32,.95,1.05)*max(mm,1.5))*(1.-smoothstep(5.,7.,mm));
            translucent=through.r>0.;
            let large=.4*vesper_gauss(xy,vec2(40.,1577.),vec2(30.,24.))
                     -.45*vesper_gauss(xy,vec2(0.,1568.),vec2(19.,16.));
            pores=(1.-lips)*smoothstep(13.,24.,distance(xy,vec2(31.,1600.)))*(.75+large);
            m.roughness=mix(m.roughness,.20,tear*.88);
            if !photo {m.roughness=clamp(m.roughness+.073*grain*near,.235,.72);}
            if PORTRAIT && near>0. {
                // The normals are as long as the skin is large (src/relief.rs), and the head
                // has a size of its own (travel.rs).
                let right=dpdx(place);
                let down=dpdy(place);
                let facing=normalize(cross(right,down));
                let stature=vec3(length(u.model[0].xyz),length(u.model[1].xyz),length(u.model[2].xyz));
                let size=length(facing*pow(stature,vec3(-.66,-.55,-.66)));
                let squeezed=1.-length(s.local_normal)/size;
                crease=near*vesper_creases(place.xy,squeezed,max(length(right),length(down)));
                m.normal=vesper_relief(s,m.normal,-.001*crease);
            }
            // Hair stands on the skin, and there are no pores in it. Too fine for the pit.
            if PORTRAIT && photo && near>0. {m.normal=vesper_relief(s,m.normal,.0005*vesper_growth*near);}
            pores*=1.-vesper_growth;
            if PORTRAIT {m.roughness=mix(m.roughness,1.,vesper_scalp);}
            // A nostril is a hole, as a pupil is. The shine of its skin would be all there is to
            // see in it, and grey.
            if PORTRAIT {
                m.metalness=1.-smoothstep(.1,.24,s.color.r);
                m.roughness=mix(m.roughness,.32,.8*vesper_gauss(xy,vec2(0.,1570.),vec2(7.,9.)));
                // The cheek lights the side of the nose, most of all on the side away from the lamp.
                let out=(u.view*vec4(normalize(u.model[0].xyz)*sign(s.uv1.x-.5),0.)).xyz;
                let wall=(1.-smoothstep(14.,24.,xy.x))*smoothstep(1555.,1566.,xy.y)*(1.-smoothstep(1596.,1612.,xy.y));
                m.emissive+=.6*wall*max(dot(normal,out),0.)*vesper_luma(color)*color*vesper_beside;
            }
        } else if !photo {
            m.roughness=.55;
        }
        if near>0. {
            let smoother=m.normal;
            m.normal=vesper_pores(s,m.normal,place,pores*near);
            fine+=m.normal-smoother;
        }
        // Thin tissue transmits warmer wavelengths. Use the light loop's
        // depth-tested backlighting for this single-scattering approximation.
        m.thickness_color=vec3(.23,.048,.023)*sqrt(color)*thin;
        m.thickness=vec4(.36,.015,.75,3.2);
        m.thickness_scale=1.35;
        let fuzz=fres*fres*fres*(1.-lips);
        let down=vec3(.29,.215,.175)*fuzz;
        m.light_map=down;
        if scattered {
            // Light that comes out a quarter of a millimetre on has seen less than a third
            // of the slope of a pore.
            let soft=normalize(m.normal-.7*fine);
            m.emissive+=color*((1.-combed)*vesper_glow+vesper_soft*vesper_nearby(s,soft));
            // Little light gets into a crease.
            m.emissive*=1.-min(crease,.5);
        }
        // The red of skin in the shade, under a blue sky. The lamps of the creator are warm.
        if !scattered || !STAGE {m.light_map+=vec3(.114,.046,.029);}
    } else if kind==2. {
        m.normal=vesper_eye.wet;
        if near>0. {
            // The lids shade the ball already (`vesper_lids`), and are too close to it for a
            // map. Look for the lamps from in front of them.
            var before=s;
            before.position+=.005*(vec4(normal,0.)*u.view).xyz;
            m.emissive+=vesper_reflected(before,view);
        }
        if PORTRAIT {
            // The film has mirrored the lamps. What lies behind it is dull.
            m.normal=vesper_eye.normal;
            m.roughness=.98;
            // Anything but metal reflects 4% here. A hole reflects nothing, like black metal.
            m.metalness=vesper_eye.hole;
        }
    } else if kind>=4. && kind<=7. {
        // All of the shine is in vesper_strand. The engine knows no hair, and
        // its highlight on the flat side of a ribbon is a sliver of sky.
        m.roughness=1.;
        // Normals are of the head, not of the ribbon, so it does not matter
        // which side of a ribbon is in front.
        m.normal*=sign(dot(m.normal,normal));
        m.normal=normalize(m.normal+view*max(0.,.2-dot(m.normal,view)));
        if kind<=6. {
            let dx=dpdx(s.view_position);
            let dy=dpdy(s.view_position);
            let ux=dpdx(s.uv);
            let uy=dpdy(s.uv);
            // From the root to the tip.
            let along=(dy*ux.x-dx*uy.x)*sign(ux.x*uy.y-ux.y*uy.x);
            let smoothed=s.bitangent*sign(dot(s.bitangent,along));
            var run=select(along,smoothed,abs(s.tangent.w)>.5 && u.custom[8].w!=4.);
            // A ribbon bends at its joints, and a highlight would jump there.
            // Most of the bend is that of the head, and the normal has it.
            run-=.9*dot(run,normal)*normal;
            if grown {run=s.normal;}
            let strand=run*inverseSqrt(max(dot(run,run),1.e-20));
            let single=s.uv.x<0.;
            let cut=u.custom[8].w;
            let curly=kind<=5. && (cut==7. || cut==9. || cut==12.);
            // In the pit a pixel is as wide as twenty hairs, and shows one of them. That one shines
            // like all twenty, or it is a pale streak on dark hair that comes and goes.
            let single_wide=select(.13+.065*vesper_fine(),.3,vesper_frame()!=0.);
            let wide=select(select(.17,single_wide,grown),.3,curly)-.03*vesper_strands-.05*vesper_film.moisture;
            // Light comes through at the edge of the head, not through all of it.
            let thin=.35*fres*fres;
            var sheen=vec3(0.);
            sky=u.ambient.rgb;
            for(var i=0u;i<light_count();i++) {
                if light_type(i)==3. {
                    let up=(u.view*vec4(u.light_position[i].xyz,0.)).xyz;
                    sky+=mix(u.light_params[i].xyz,u.light_color[i].rgb,.5*dot(m.normal,up)+.5);
                }
                // The engine has the fires for the locks of the pit.
                if vesper_key(i) || (grown && vesper_shines(i)) {
                    let lamp=vesper_light(s,i);
                    let l=lamp.way;
                    let light=transform_light_color(outside,i,lamp.color);
                    let facing=dot(m.normal,l);
                    // The engine only draws these hairs (template.rs). Here is what it adds
                    // for the rest of the hair, without looking for each lamp again. But
                    // hairs are no surface that mirrors a lamp: that is a gray haze.
                    if grown {
                        lit+=light*clamp(facing,0.,1.)*color/3.14159265;
                        let back=pow(clamp(dot(view,-normalize(l+.2*m.normal)),0.,1.),3.);
                        lit+=light*.7*(back+.01)*vec3(.047,.032,.015)*sqrt(color);
                    }
                    sheen+=light*vesper_strand(strand,view,l,color,wide,smoothstep(-.2,.7,facing),thin);
                    // From a lamp behind the head, light goes from hair to hair, and out at the
                    // edge in all directions: the scattering of Karis 2016, for that alone.
                    if portrait {
                        let behind=smoothstep(-.1,.7,-dot(view,l));
                        sheen+=light*.42*behind*fres*fres*fres*smoothstep(-.1,.8,facing)*sqrt(color);
                    }
                }
            }
            // Short hair lies in the shade of the hair beside it. The sky at a
            // grazing angle would make it gray, and lashes most of all.
            if kind==6. {
                sheen*=.25;
                m.normal=normalize(m.normal+view*select(1.,9.,cut==2.));
            }
            // Deep in the hair there is less light: at the roots, and on the dark
            // layer under the locks.
            let deep=select(mix(.4,1.,smoothstep(0.,.3,s.uv.y)),1.,grown)*mix(.2,1.,smoothstep(.06,.2,s.color.r));
            // The turns of a curl point everywhere, and few of them at a lamp.
            // A lock has all its hairs in one direction, and a band of light across it. And the
            // sun is more than any lamp: with the shine for the creator black hair was grey.
            let shines=select(select(.4,.36,curly),select(select(1.5,1.,curly),select(2.6,1.4,curly),STAGE),grown);
            m.emissive+=sheen*deep*select(1.,vesper_facing,kind==4. || grown)*shines*(1.+1.4*vesper_film.moisture)*exp(.4*vesper_strands);
        }
        m.thickness_color=vec3(.047,.032,.015)*sqrt(color);
        m.thickness=vec4(.2,.01,.7,3.);
        m.thickness_scale=1.;
    } else if kind==16. {
        // Teeth are wet. How dark the back of a mouth is comes with its color, and what no light
        // reaches must not shine either.
        m.roughness=mix(1.,.34,smoothstep(.02,.2,vesper_luma(color)));
        edge_known=.004;
    } else if kind>=8. && kind<=14. {
        if kind==14. {
            let plane=normalize(cross(dpdy(s.view_position),dpdx(s.view_position)));
            m.normal=normalize(mix(m.normal,plane,.64));
        }
        let height=vesper_weave.height*near+vesper_weave.fold;
        m.normal=vesper_tilt(s,m.normal,vec2(dpdx(height),dpdy(height))+vesper_weave.rise);
        m.roughness=clamp(m.roughness+vesper_weave.rough,.185,.94);
        if kind<=11. || kind==14. {
            let nap=fres*fres*(.26+.14*near);
            m.light_map+=vec3(.89,.925,1.)*nap;
            m.thickness_color=.18*color;
            m.thickness=vec4(.27,.018,.78,2.7);
            m.thickness_scale=.77;
        }
    }
    if kind==1. || kind==3. || (kind>=8. && kind<=14.) {
        m.normal=vesper_relief(s,m.normal,vesper_film.height*near);
    }
    if kind==1. || kind==3. {
        // Relief that a pixel does not resolve is rough. In the pit `receive_sky` sees to it.
        let right=dpdx(m.normal);
        let down=dpdy(m.normal);
        let ways=min(.12*(dot(right,right)+dot(down,down)),.115);
        if STAGE && vesper_own.r<1. {m.roughness=pow(pow(m.roughness,4.)+ways,.25);}
    }
    if kind>=1. && kind<=14. {
        m.roughness=clamp(m.roughness+vesper_film.rough,.136,.98);
        m.metalness*=1.-vesper_film.occlusion;
        let coat=vesper_film.moisture;
        if kind==13. && u.custom[8].w==30. {
            m.emissive+=color*.86;
        }
        if kind==13. && u.custom[8].w==31. {
            m.roughness=.17;
        }
        if kind==12. || kind==13. || coat>0. {
            let incident=vesper_horizon(reflect(-view,m.normal),m.roughness);
            let edge=pow(fres,4.);
            let leather=select(0.,.59,kind==12.);
            let f0=mix(vec3(.023*coat+.04*leather),color*.66,m.metalness);
            let reflectance=mix(f0,vec3(.44),edge);
            m.emissive+=incident*reflectance*(1.-.71*m.roughness)*max(leather,max(coat,m.metalness));
        }
    }
    m=vesper_air(outside,m);
    if portrait {
        // Of the light from all around, some goes from hair to hair: the darkest is not black.
        // There is a lot more of it under a sky than in the creator, and the darkest was grey.
        // `sky` is the one outside, also in a house.
        let around=(sky+m.light_map)/3.14159265;
        let hops=select(.08*(1.-indoors(s.position)),.25,STAGE);
        m.emissive+=hops*sqrt(color)*around*select(1.,vesper_facing,under_hair);
        if grown {m.backdrop=vec4(m.emissive+lit+color*around,1.);}
    }
    if (kind==1. || kind==3.) && near>0. {m.emissive+=vesper_lamps(s,m,normal,view,through);}
    return m;
}
