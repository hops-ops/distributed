// A height in metres turned into a tilt of the normal, in view space.
fn hide_relief(s:VertexOut,n:vec3<f32>,height:f32)->vec3<f32>{
    let dx=dpdx(s.view_position);
    let dy=dpdy(s.view_position);
    let a=cross(dy,n);
    let b=cross(n,dx);
    let det=dot(dx,a);
    let gradient=dpdx(height)*a+dpdy(height)*b;
    return normalize(n-gradient*sign(det)/max(1.e-11,abs(det)));
}
fn transform_surface(s:VertexOut,m:LitSurface)->LitSurface{
    var out=m;
    let kind=u.custom[0].w;
    let eye=normalize(-s.view_position);
    let key=mix(vec3(.72,.85,1.),climate.solar.rgb,climate.sun.w);
    out.metalness=0.;
    if kind>1.5 && kind<2.5 {
        // Eyes burn brighter as a blow winds up.
        out.roughness=.18;
        let pulse=.86+.14*sin(u.custom[0].x*3.1);
        out.emissive=u.custom[4].rgb*(1.5+1.6*u.custom[0].z)*pulse;
    } else if kind>.5 && kind<2.5 {
        let rim=pow(1.-clamp(dot(out.normal,eye),0.,1.),3.);
        out.roughness=.34;
        out.emissive=s.color.rgb*(.03+.07*climate.moon.w)+key*rim*.05;
    } else {
        let wet=max(clamp(s.uv1.x,0.,1.),hide_nose(s));
        let near=1.-smoothstep(3.,11.,length(s.view_position));
        let strands=hide_strands(s);
        let coarse=u.custom[2].w;
        out.normal=hide_relief(s,out.normal,strands*(.0012+.0014*coarse)*near*(1.-wet));
        let rim=pow(1.-clamp(dot(out.normal,eye),0.,1.),2.6);
        out.roughness=mix(.8+.12*strands,.42,wet);
        // Light caught in the tips of the coat.
        // The fuzz of a coat scatters the sky back at a grazing angle.
        let fuzz=pow(1.-clamp(dot(out.normal,eye),0.,1.),1.8)*(.5+strands)*(1.-wet);
        out.emissive=fragment_diffuse.rgb*(.035+.09*climate.moon.w
            +fuzz*(.35+.3*coarse)*(u.ambient.xyz+key*.25))
            +key*rim*(.02+.03*coarse)*(.4+strands)*(1.-wet);
    }
    out.emissive+=vec3(1.,.36,.15)*.6*u.custom[0].y;
    return without_sky(s,out,.42);
}
