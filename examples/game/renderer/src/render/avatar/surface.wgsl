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
    let x=vec2(reach/size.x,0.);
    let y=vec2(0.,reach/size.y);
    let left=vesper_height(uv-x,level);
    let right=vesper_height(uv+x,level);
    let above=vesper_height(uv-y,level);
    let below=vesper_height(uv+y,level);
    // Any stronger and stubble reads as sandpaper.
    let slope=vec2(right.w-left.w,below.w-above.w)*7./reach;
    // Mip 5 blurs by about 16 texels.
    let color=.25*(left+right+above+below).rgb;
    let bright=dot(color-vesper_photo(uv,5.),VESPER_GRAY);
    let rough=.58-.9*bright-.8*max(color.r-color.g-.1,0.);
    return vec3(slope,clamp(rough,.3,.85));
}

// The imported standard material has already evaluated its normal, color
// and roughness maps. Normals and view vectors below are in view space.
fn vesper_relief(s:VertexOut,n:vec3<f32>,height:f32)->vec3<f32> {
    let dx=dpdx(s.view_position);
    let dy=dpdy(s.view_position);
    let a=cross(dy,n);
    let b=cross(n,dx);
    let det=dot(dx,a);
    let gradient=dpdx(height)*a+dpdy(height)*b;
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
    let outside=vesper_lobe(1.41*wide*max(ch,.1),tilt+.14*ch)*.25*ch*(.0465+.9535*pow(edge,5.));
    let through=vesper_lobe(.5*wide,tilt-.035)*exp(-3.65*cp-3.98)*pow(color,vec3(.5/cd));
    let within=vesper_lobe(2.*wide,tilt-.14)*exp(17.*cp-16.78)*.065*pow(color,vec3(.4/cd));
    // A strand seen from its end shines without limit.
    return min(lit*(outside+within)+thin*through,vec3(1.5));
}

fn transform_surface(s:VertexOut,base:LitSurface)->LitSurface {
    var m=base;
    m.shadow_position=vec3(1.e6);
    let kind=u.custom[7].x;
    let near=u.custom[7].y;
    // A ribbon of hair has its direction in the normal (src/hair.rs).
    let grown=kind==5. && near==2.;
    let normal=normalize(select(s.normal,s.tangent.xyz,grown));
    if grown {m.normal=normal;}
    let view=normalize(-s.view_position);
    let photo=EMISSIVE_MAP && (kind==1. || kind==3.);
    if photo {
        // The material sampled the pore tile. The bitangent runs along +v.
        let skin=vesper_skin(s.uv);
        m.normal=normalize(m.normal-normalize(s.tangent.xyz)*skin.x-normalize(s.bitangent)*skin.y);
        m.roughness=skin.z;
    }
    let fres=1.-clamp(dot(m.normal,view),0.,1.);
    let color=fragment_diffuse.rgb;
    if kind==1. || kind==3. {
        flesh=true;
        var thin=.115;
        var lips=0.;
        if kind==1. {
            // The chart travels with the facial expressions. Red contains
            // a thickness mask, blue the signed detail of folds and lips.
            let dermis=textureSample(mr_map,mr_sampler,s.uv1).rgb;
            let xy=vec2(abs(s.uv1.x-.5)*180.,s.uv1.y*240.+1470.);
            lips=vesper_gauss(xy,vec2(0.,1533.),vec2(20.,6.5));
            let tear=vesper_gauss(xy,vec2(31.,1597.55+4.9*vesper_sq((xy.x-31.)/16.)),vec2(14.,.76));
            thin=.095+dermis.r*.71;
            let grain=vesper_noise(s.uv1*vec2(179.,245.))-.5;
            m.normal=vesper_relief(s,m.normal,((dermis.b-.5)*.0011+.000043*grain)*near);
            m.roughness=mix(m.roughness,.20,tear*.88);
            if !photo {m.roughness=clamp(m.roughness+.073*grain*near,.235,.72);}
        } else if !photo {
            m.roughness=.55;
        }
        // Thin tissue transmits warmer wavelengths. Use the light loop's
        // depth-tested backlighting for this single-scattering approximation.
        m.thickness_color=vec3(.23,.048,.023)*sqrt(color)*thin;
        m.thickness=vec4(.36,.015,.75,3.2);
        m.thickness_scale=1.35;
        let fuzz=fres*fres*fres*(1.-lips);
        m.light_map=vec3(.114,.046,.029)+vec3(.29,.215,.175)*fuzz;
    } else if kind==2. {
        // Convex wet cornea with a broad environment reflection and a
        // smaller live key reflection. Preserve lid occlusion at the rim.
        let radial=(s.uv-vec2(.5))/.203;
        let r=length(radial);
        let iris=1.-smoothstep(.7,1.18,r);
        let n=normalize(mix(normal,m.normal,.35));
        let lid=1.-.74*smoothstep(.54,1.,radial.y+.16*radial.x*radial.x);
        m.roughness=mix(.24,.155,iris);
        m.light_map=vec3(.04,.045,.06)*iris;
        let ray=reflect(-view,n);
        let world=(transpose(u.view)*vec4(ray,0.)).xyz;
        let sky=smoothstep(.14,.38,world.y)*(.033+.22*fres*fres);
        var shine=vec3(0.);
        for(var i=0u;i<light_count();i++) {
            if vesper_key(i) {
                let dir=u.light_position[i].xyz;
                let d=max(dot(dir,world),0.);
                shine+=u.light_color[i].xyz*(.61*pow(d,86.)+.025*pow(d,9.));
                // A small softbox reflected in the additional convexity
                // over the iris. Its location follows the key in view space.
                let axis=(u.view*vec4(dir,0.)).xyz;
                let glint=vesper_gauss(radial,axis.xy*.61,vec2(.132,.105));
                shine+=u.light_color[i].rgb*glint*smoothstep(.05,.78,axis.z);
            }
        }
        let energy=clamp(length(u.ambient.rgb)+length(u.light_color[0].rgb)*.38,.05,1.);
        m.emissive+=lid*(vec3(.83,.91,1.)*energy*sky+shine);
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
            let wide=select(select(.17,.13,grown),.3,curly)-.03*vesper_strands-.05*vesper_film.moisture;
            // Light comes through at the edge of the head, not through all of it.
            let thin=.35*fres*fres;
            var sheen=vec3(0.);
            for(var i=0u;i<light_count();i++) {
                if vesper_key(i) {
                    let l=(u.view*vec4(u.light_position[i].xyz,0.)).xyz;
                    var light=u.light_color[i].rgb;
                    if near>0. {light=transform_light_color(s,i,light);}
                    let facing=dot(m.normal,l);
                    sheen+=light*vesper_strand(strand,view,l,color,wide,smoothstep(-.2,.7,facing),thin);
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
            let deep=mix(.4,1.,smoothstep(0.,.3,s.uv.y))*mix(.2,1.,smoothstep(.06,.2,s.color.r));
            m.emissive+=sheen*deep*select(1.,vesper_facing,kind==4. || grown)*select(1.,select(.95,.8,curly),grown)*(1.+1.4*vesper_film.moisture)*exp(.4*vesper_strands);
        }
        m.thickness_color=vec3(.047,.032,.015)*sqrt(color);
        m.thickness=vec4(.2,.01,.7,3.);
        m.thickness_scale=1.;
    } else if kind>=8. && kind<=14. {
        if kind==14. {
            let plane=normalize(cross(dpdy(s.view_position),dpdx(s.view_position)));
            m.normal=normalize(mix(m.normal,plane,.64));
        }
        m.normal=vesper_relief(s,m.normal,vesper_weave.height*near);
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
    return without_sky(s,m,.48);
}
