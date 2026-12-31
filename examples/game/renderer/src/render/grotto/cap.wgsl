// Mushrooms. Light gathers in the rim and the gills; the crown stays the colour
// of skin. `uv.x` is zero on the stem and runs from 1 to 2 up the cap.
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let p=s.local_position;
    let ray=s.position-u.camera.xyz;
    let away=length(ray);
    let d=inward(ray/away);
    let n=normalize(s.local_normal);
    let hue=s.color.rgb;
    let cap=s.uv.x;
    let edge=pow(1.-abs(dot(d,n)),2.);
    let rim=select(.16,.10+1.5*pow(clamp(2.-cap,0.,1.),2.2)+.9*max(-n.y,0.),cap>.5);
    let skin=mix(vec3(.42,.36,.46),hue,.5)*(.45+.55*n.y)*.55;
    let pulse=.80+.20*sin(climate.field.x*.9+s.uv.y*TAU);
    let light=skin+hue*(rim*1.5+edge*.9+.16)*(.75+.35*noise3(p*19.))*pulse
        +vec3(.8,.95,1.)*pow(max(dot(reflect(d,n),normalize(vec3(.2,1.,.3))),0.),40.)*.3;
    return palette_output(vec4(cave_haze(light,away),1.));
}
