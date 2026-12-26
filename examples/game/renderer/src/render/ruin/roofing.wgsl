// Slates, fired tiles and shingles of asphalt.
fn roofing(c:Cut,kind:i32)->Finish{
    let q=c.own;
    let grit=stone_noise(q,2600.);
    let sheet=stone_noise(vec3(q.xy,q.z*6.),420.);
    var color=mix(vec3(.105,.115,.130),vec3(.190,.200,.215),fract(c.tone*5.3));
    var rough=.62;
    var relief=.0022*sheet;
    if kind==14 {
        color=mix(vec3(.420,.170,.085),vec3(.520,.250,.140),fract(c.tone*5.3))*(.80+.30*sheet);
        rough=.86;
        relief=.0012*grit;
    }
    if kind==15 {
        color=mix(vec3(.085,.082,.080),vec3(.175,.165,.155),grit)*mix(.75,1.2,fract(c.tone*7.7));
        rough=.97;
        relief=.0014*grit;
    }
    color*=.86+.24*grit;
    let seam=joint(c,.0015);
    color*=1.-.5*seam;
    color=mix(color,color*1.5+.03,.7*c.fresh);
    return Finish(color,relief-.002*seam+.004*c.fresh*grit,vec3(0.),rough,0.);
}
