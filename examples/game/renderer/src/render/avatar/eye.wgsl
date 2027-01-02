// A wet ball with a cornea, and an iris behind it. Lengths are millimetres in
// the frame of the eye: x away from the nose, y up, z where it looks. The sizes
// are those of ../../vesper/eyes.mjs, which lays the map flat on the front of
// the eye and puts the distances to the upper and lower lid in TEXCOORD_1.
// The shade of the lids and the line of tears are adapted from threepipe's
// EyePlugin, copyright 2026 repalash, Apache-2.0 (vesper/THIRD_PARTY_LICENSES.md).
const EYE_BALL=14.6;
const EYE_DOME=vec2(6.5,9.); // middle and radius of the cornea in the mesh
const EYE_CURVE=7.8; // radius of a real one, which the lids of the mesh leave no room for
const EYE_IRIS=vec3(6.3,12.9,1.65); // radius, height, radius of the painted pupil
const EYE_MAP=29.;
// How much of the creator's light an eye gives back. In its Portrait light the white is then
// as grey as in a photograph.
const EYE_TONE=select(vec3(1.),vec3(.63,.615,.57),PORTRAIT);

struct VesperEye {
    normal:vec3<f32>, // of what the light falls on, behind the film
    wet:vec3<f32>, // of the film
    rough:vec2<f32>, // of the film, across and up
    clear:f32, // share of the mirrored light that the lids let through
    hole:f32, // the pupil
    axes:mat3x3<f32>, // its right, its top and where it looks
}
var<private> vesper_eye:VesperEye;

// The iris opens in the dark. Millimetres.
fn vesper_pupil()->f32 {
    var light=vesper_luma(u.ambient.rgb);
    for(var i=0u;i<light_count();i++) {
        if light_type(i)==3. {light+=vesper_luma(u.light_color[i].rgb);}
    }
    return mix(1.7,1.4,smoothstep(.15,1.24,light));
}

// Light that comes past the lids. Skin lets the red through.
fn vesper_lids(up:f32,low:f32)->vec3<f32> {
    var shade=(1.-.45*exp(-up/1.4))*(1.-.45*exp(-up/5.))*(1.-.15*exp(-low/.45))*mix(.8,1.,smoothstep(.3,5.5,up+low));
    // The upper one has its lashes, and stands before the ball.
    if PORTRAIT {shade*=mix(.25,1.,smoothstep(0.,2.2,up));}
    return pow(vec3(shade),vec3(.82,1.06,1.1));
}

// An eye lies deep beside the nose. What comes from across it does not reach the outer corner,
// which lies furthest back.
fn vesper_across(axes:mat3x3<f32>,out:f32)->f32 {
    var shade=1.;
    if PORTRAIT {
        for(var i=0u;i<light_count();i++) {
            if vesper_key(i) {
                let lamp=(u.view*vec4(u.light_position[i].xyz,0.)).xyz*axes;
                shade*=1.-.65*smoothstep(.2,.55,-lamp.x)*smoothstep(0.,.3,lamp.z)*smoothstep(0.,11.,out);
            }
        }
    }
    return shade;
}

fn vesper_look(s:VertexOut,painted:vec3<f32>,pigment:vec3<f32>)->vec3<f32> {
    let p=(s.uv-.5)*EYE_MAP;
    let dx=dpdx(s.uv);
    let dy=dpdy(s.uv);
    let r=length(p);
    // Expressions move the lids, most above the middle. A gaze turns the ball behind them:
    // another part of their arcs is before a place on it.
    let ball=vec3(p,sqrt(max(EYE_BALL*EYE_BALL-r*r,1.)))/EYE_BALL;
    let turn=s.tangent.w*u.custom[10].w/EYE_BALL;
    let aside=p.x*sqrt(1.-turn*turn)+EYE_BALL*ball.z*turn;
    let lift=u.custom[10].xy*max(0.,1.-aside*aside/140.)-u.custom[10].z
        -vec2(.037,-.017)*(aside*aside-p.x*p.x);
    let up=max(s.uv1.x+lift.x,0.);
    let dye=pow(pigment,vec3(2.2));
    let iris=1.-smoothstep(EYE_IRIS.x-.75,EYE_IRIS.x+.45,r);
    let pupil=vesper_pupil();
    // The map alone would blur the pupil away before the face is small.
    let pixel=.5*EYE_MAP*max(length(dx),length(dy));
    let edge=.08+.7*pixel;
    let n=normalize(s.normal);
    vesper_eye=VesperEye(n,n,vec2(0.),smoothstep(0.,.4,up),0.,mat3x3(n,n,n));
    if u.custom[7].y==0. || abs(s.tangent.w)<.5 {
        return painted*EYE_TONE*vesper_lids(up,max(s.uv1.y-lift.y,0.))*mix(vec3(1.),dye*smoothstep(-edge,edge,r-pupil),iris);
    }

    // Normal and tangent are those of a ball. Turn them back by the place on it.
    let k=length(ball.xz);
    let t=normalize(s.tangent.xyz);
    let b=normalize(s.bitangent);
    let x=ball.x*n+(ball.z*t-ball.x*ball.y*b)/k;
    let y=ball.y*n+k*b;
    let z=ball.z*n-(ball.x*t+ball.y*ball.z*b)/k;
    let axes=mat3x3(x,y,z);

    // The film follows the cornea and, past its edge, the ball.
    let rise=sqrt(max(EYE_DOME.y*EYE_DOME.y-r*r,1.));
    let over=EYE_DOME.x+rise-EYE_BALL*ball.z;
    let cornea=smoothstep(-.12,.12,over);
    let curve=vec3(p,sqrt(max(EYE_CURVE*EYE_CURVE-r*r,1.)))/EYE_CURVE;
    var wet=normalize(mix(ball,curve,cornea));

    // The way into the eye bends at the cornea and ends on the iris.
    let ray=normalize(s.view_position)*axes;
    let bent=refract(ray,wet,1./1.376);
    let height=max(EYE_DOME.x+rise,EYE_BALL*ball.z);
    let hit=p+bent.xy*(EYE_IRIS.y-height)/min(bent.z,-.1);
    let out=max(length(hit),.001);
    let far=EYE_IRIS.x-.45;
    let at=select(mix(EYE_IRIS.z,far,(out-pupil)/(far-pupil)),out*EYE_IRIS.z/pupil,out<pupil);
    let seen=hit/out*min(at,far);
    let inside=textureSampleGrad(color_map,color_sampler,.5+seen/EYE_MAP,dx,dy).rgb;
    // The white begins under the edge of the iris.
    let beyond=p*max(1.,(EYE_IRIS.x+.45)/max(r,.001));
    let white=textureSampleGrad(color_map,color_sampler,.5+beyond/EYE_MAP,dx,dy).rgb;
    let hole=1.-smoothstep(-edge,edge,out-pupil);
    // The ring at its edge is darker than any fibre. From close by it is wide and soft.
    let ring=select(mix(1.,.55,smoothstep(.72,1.,out/EYE_IRIS.x)),mix(1.,.78,smoothstep(.55,.95,out/EYE_IRIS.x)),PORTRAIT);
    var color=EYE_TONE*mix(white,inside*dye*ring*(1.-hole),iris);

    // Under the lids the white is pink, and flesh fills the corners. The lower lid
    // stands .9 mm in front of the ball and hides more of it from below.
    let low=max(s.uv1.y-lift.y+.9*ray.y/min(ray.z,-.3),0.);
    let gap=smoothstep(.3,5.5,up+low)*smoothstep(.1,.6,ball.z);
    let pink=(1.-iris)*max(max(exp(-up/1.3),exp(-low/1.1)),1.-gap);
    color*=vesper_lids(up,low)*mix(vec3(1.),vec3(1.05,.72,.64),.45*pink)
        *mix(vec3(1.1,.55,.45),vec3(1.),smoothstep(.2,2.6,up+low));
    // At the nose the opening ends in a small lump of flesh, which faces out of it.
    let lump=1.-smoothstep(2.2,3.8,length(p-vec2(-12.,-1.3)));
    color=mix(color,vec3(.36,.17,.14)*select(1.,.65,PORTRAIT),lump);
    color*=vesper_across(axes,p.x);

    // Light also bends on its way in and gathers across from where it came. In the white it
    // spreads, so a white is no ball with a dark side.
    let bowl=normalize(vec3(-select(vec2(.5,.35),vec2(.6,.8),PORTRAIT)*seen/EYE_IRIS.x,1.));
    let soft=normalize(mix(ball,vec3(.35*lump,0.,1.),max(select(.45,.8,PORTRAIT),.8*lump)));

    // Tears stand on the lower lid, so round that some of them face a lamp wherever it hangs.
    let wide=max(.15,2.*pixel);
    let tears=exp(-vesper_sq((low-.2)/wide))*min(1.,.2/wide)*gap;
    wet=normalize(mix(wet,normalize(vec3(wet.x,.62,.78)),.85*tears));
    // A film of tears is not even. It bends the edge of a lamp, and another way in each eye: a
    // round dot at the same place in both is what a drawn eye has.
    if PORTRAIT {
        let film=.2*(vec2(vesper_noise(p*.3+7.),vesper_noise(p*.3+31.))-.5)+.06*(vec2(vesper_noise(p*1.3),vesper_noise(p*1.3+17.))-.5);
        wet=normalize(wet+vec3(film,0.)*cornea);
    }
    // The white is not as smooth as the cornea.
    let rough=mix(vec2(mix(.4,.05,cornea)),vec2(.6,.8),tears);
    vesper_eye=VesperEye(normalize(axes*mix(soft,bowl,iris)),normalize(axes*wet),rough,vesper_eye.clear*gap
        *(1.-.85*exp(-vesper_sq(over/.22))),hole,axes);
    return color;
}

// A small light that somebody holds beside the camera in the creator, for the eyes alone. The lamps
// hang still, and an eye that turns away from them mirrors none: it looks dead.
//
// A film shows a lamp where it looks halfway between the lamp and the camera. So beside the lens
// is the right place only while the eye looks roughly at it. Of somebody who turned further, the
// light goes ahead of the camera to where they look: a cornea ends at 54 degrees, and its last
// ten are behind a lid. In profile it hangs before the face. Two glints in an eye look wet or
// drawn, so this one comes as those of the lamps go.
fn vesper_glint(view:vec3<f32>,ray:vec3<f32>)->f32 {
    let axes=vesper_eye.axes;
    let gaze=axes[2];
    let away=acos(clamp(dot(gaze,view),-1.,1.));
    let above=.17*(u.view*vec4(0.,1.,0.,0.)).xyz;
    let middle=normalize(mix(gaze,view,min(.66/max(away,.01),1.))+above);
    var alone=1.;
    for(var i=0u;i<light_count();i++) {
        if !vesper_key(i) {continue;}
        let lamp=(u.view*vec4(u.light_position[i].xyz,0.)).xyz;
        // Where the film mirrors it, and whether that is on the cornea and not behind a lid.
        let at=normalize(lamp+view)*axes;
        let free=smoothstep(-.6,-.45,at.y)*(1.-smoothstep(.3,.42,at.y))*(1.-smoothstep(.6,.8,abs(at.x)));
        alone*=1.-free*step(0.,at.z);
    }
    // A disc of 30 cm a metre away.
    let edge=.02+vesper_eye.rough.x;
    return alone*(1.-smoothstep(.15-edge,.15+edge,distance(ray,reflect(-view,middle))))*min(1.,.0225/(edge*edge));
}

// What the film mirrors: the room, and in the fitting room its lamps, where they hang and
// as large as they are. To a portrait in the pit the sun and the fires are points, which the
// film blurs. To the other figures they are the renderer's own highlight.
fn vesper_reflected(s:VertexOut,view:vec3<f32>)->vec3<f32> {
    let ray=reflect(-view,vesper_eye.wet);
    let fresnel=.025+.975*pow(1.-clamp(dot(vesper_eye.wet,view),0.,1.),5.);
    // The room is darker behind whoever looks into the eye. In the pit brow and lashes cover
    // the sky, and trees and walls stand before the rest of it: with all of it an eye is pale.
    var light=vesper_horizon(ray,.6)*mix(.6,.08,clamp(dot(ray,view),0.,1.))*select(.35,1.,STAGE || !PORTRAIT);
    if STAGE {
        let way=(vec4(ray,0.)*u.view).xyz;
        var lamp=0u;
        for(var i=0u;i<light_count();i++) {
            if !vesper_key(i) {continue;}
            // Lower than it hangs, or a lid and its lashes cover it. Its cloth has folds.
            light+=transform_light_color(s,i,u.light_color[i].rgb)*softbox(lamp,s.position,way+vec3(0.,.3,0.),vesper_eye.rough)
                *mix(.45,1.2,vesper_noise(way.xy*9.));
            lamp+=1u;
        }
        light+=vec3(34.)*vesper_glint(view,ray);
    } else if PORTRAIT {
        // As small as a softbox gets there (stage.wgsl).
        let wide=1.96*vesper_eye.rough.x*vesper_eye.rough.y;
        for(var i=0u;i<light_count();i++) {
            if !vesper_shines(i) {continue;}
            let lamp=vesper_light(s,i);
            let off=ray-lamp.way;
            light+=transform_light_color(s,i,lamp.color)*exp(-.5*dot(off,off)/wide)/(6.2832*wide);
        }
    }
    return light*fresnel*vesper_eye.clear;
}
