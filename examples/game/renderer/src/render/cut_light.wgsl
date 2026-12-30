// At night, adapt to nearby rock in a cut. Keep a cool, dim floor
// under the fill so a distant opening still reads against the walls.
fn cut_light(s:VertexOut,input:LitSurface,depth:f32)->LitSurface {
    if depth<=0. {return input;}
    let night=1.-smoothstep(.06,.44,climate.sun.w);
    if night<=0. {return input;}
    let d=s.position.xz-climate.wonder.zw;
    let near=(1.-smoothstep(20.,81.,dot(d,d)))/(1.+.085*dot(d,d));
    let face=max(0.,dot(input.normal,normalize(-s.view_position)));
    let light=vec3(.065,.092,.14)+near*(.4+.6*face)*vec3(.38,.36,.32);
    let bank=smoothstep(.005,.16,depth);
    var result=input;
    result.emissive+=fragment_diffuse.rgb*light*(night*bank);
    return result;
}
