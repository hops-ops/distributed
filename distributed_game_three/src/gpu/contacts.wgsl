// How much farther away a surface is by the pixel, on the side where it changes
// less.
fn nearest_slope(a:f32,b:f32)->f32 {
    return select(b,a,abs(a)<abs(b));
}
fn leaning(field:texture_2d<f32>,p:vec2<i32>,away:f32,step:vec2<i32>)->f32 {
    return nearest_slope(textureLoad(field,p+step,0).y-away,
                         away-textureLoad(field,p-step,0).y);
}

// The four components of a texture gather are the lower left, lower right,
// upper right and upper left texels of its 2x2 footprint. Evaluate all four
// depth weights together. The base names the upper left offset of the gather.
fn contact_quad(open:vec4<f32>,depth:vec4<f32>,away:f32,lean:vec2<f32>,base:vec2<f32>,inv_scale:f32)->vec4<f32> {
    let x=base.x+vec4(0.,1.,1.,0.);
    let y=base.y+vec4(1.,1.,0.,0.);
    let delta=depth-away;
    let off=abs(delta-(lean.x*x+lean.y*y));
    let edge=(min(x,y)>vec4(-2.)) & (delta<vec4(0.));
    let plane=open>vec4(0.);
    let w=max(1.-off*inv_scale,select(vec4(.001),vec4(.5),edge))*select(vec4(.01),vec4(1.),plane);
    let relief=abs(delta);
    return vec4(dot(abs(open),w),dot(w,vec4(1.)),dot(select(vec4(0.),vec4(1.),plane),vec4(1.)),
                max(max(relief.x,relief.y),max(relief.z,relief.w)));
}

// All three consumers use the same edge weights and scatter response.
// Sample the field on its original depth grid before resolving jitter.
fn contact_light(field:texture_2d<f32>,p:vec2<i32>,color:vec4<f32>)->vec3<f32> {
    let scatter=clamp(color.a-1.,0.,1.);
    if scatter>=1. {return vec3(1.);}
    let size=vec2<i32>(textureDimensions(field));
    let lo=vec2<f32>(p-1)/vec2<f32>(size);
    let hi=vec2<f32>(p+1)/vec2<f32>(size);
    // Four disjoint gathers cover the same clamped 4x4 neighbourhood as the
    // point filter. Where every tap is fully open, the depth weights cannot
    // change the result. Avoid loading depth at all across those surfaces.
    let oa=textureGather(0,field,input_sampler,lo);
    let ob=textureGather(0,field,input_sampler,vec2(hi.x,lo.y));
    let oc=textureGather(0,field,input_sampler,vec2(lo.x,hi.y));
    let od=textureGather(0,field,input_sampler,hi);
    if all(abs(oa)==vec4(1.)) && all(abs(ob)==vec4(1.)) &&
       all(abs(oc)==vec4(1.)) && all(abs(od)==vec4(1.)) {return vec3(1.);}
    let da=textureGather(1,field,input_sampler,lo);
    let db=textureGather(1,field,input_sampler,vec2(hi.x,lo.y));
    let dc=textureGather(1,field,input_sampler,vec2(lo.x,hi.y));
    let dd=textureGather(1,field,input_sampler,hi);
    let away=dd.w;
    // The centre and its four closest neighbours are already in the
    // gathers. At a border retain the original point-load slope estimate.
    var lean=vec2(nearest_slope(dd.z-away,away-dc.z),nearest_slope(dd.x-away,away-db.x));
    if any(p==vec2(0)) || any(p==size-1) {
        lean=vec2(leaning(field,p,away,vec2(1,0)),leaning(field,p,away,vec2(0,1)));
    }
    let inv_scale=1./(.012*away+.02);
    let a=contact_quad(oa,da,away,lean,vec2(-2.,-2.),inv_scale);
    let b=contact_quad(ob,db,away,lean,vec2(0.,-2.),inv_scale);
    let c=contact_quad(oc,dc,away,lean,vec2(-2.,0.),inv_scale);
    let d=contact_quad(od,dd,away,lean,vec2(0.,0.),inv_scale);
    let totals=a.xyz+b.xyz+c.xyz+d.xyz;
    let sum=totals.x;
    let weight=totals.y;
    let planes=totals.z;
    let relief=max(max(a.w,b.w),max(c.w,d.w));
    // Close fibres break up the plane without forming a corner. With only
    // one reliable depth sample its darkness spreads across all 4 x 4 pixels.
    // At portrait distance a tuft may stand several centimetres off its
    // skin. Trust that depth change when multiple planes support it.
    // Preserve the edge response farther from the lens.
    let reliable=smoothstep(3.,12.,weight);
    let layers=smoothstep(1.,5.,planes);
    let edge=smoothstep(.034,.068,relief)*max(layers,smoothstep(1.15,2.15,away));
    let confidence=max(reliable,max(edge,smoothstep(2.5,4.,away)));
    // An opaque shader can use the spare range of the float target to
    // return light scattered inside a material. A sample with alpha at
    // or below one retains the full obscurance and its original opacity.
    let open=mix(1.,sum/weight,confidence*(1.-scatter));
    // What is pale lights its own corners (Jimenez et al. 2016). In good light a
    // surface looks brighter than it is.
    let bright=.6*min(color.rgb,vec3(1.));
    let lit=max(vec3(open),((open*(2.0404*bright-.3324)-4.7951*bright+.6417)*open+2.7552*bright+.6903)*open);
    // The sun reaches into a corner. Only the light from all around does not.
    let sunny=smoothstep(.9,2.,max(color.r,max(color.g,color.b)));
    return mix(lit,vec3(1.),.6*sunny);
}
