// Shells that the sea has washed up (water/coast/wrack.rs): scallops, cockles, mussels,
// tellins and whelks.
const SHELL:i32=30;
struct ShellSkin {color:vec3<f32>,relief:f32,rough:f32,cover:f32}
// Young shell and the dark bands on it, by kind.
const SHELL_PALE=array(vec3(.62,.47,.36),vec3(.64,.55,.42),vec3(.075,.085,.135),vec3(.74,.60,.53),vec3(.50,.43,.34));
const SHELL_DARK=array(vec3(.43,.15,.085),vec3(.34,.20,.105),vec3(.012,.014,.028),vec3(.62,.29,.25),vec3(.27,.17,.105));
// `chart` is the way across it and how far that is from the hinge, or around a whelk and
// along it. A pixel on it is so `fine`.
fn shell_skin(number:i32,key:f32,chart:vec2<f32>,fine:f32)->ShellSkin {
    let kind=number%5; let inside=(number/5)%2==1; let worn=f32(number/10)*.5;
    let u=2.*chart.x-1.; let v=chart.y;
    let near=1.-smoothstep(.05,.16,fine);
    let speck=leaf_noise(chart*vec2(37.,31.)+key*19.);
    let grain=leaf_noise(chart*vec2(90.,75.)+key*7.);
    if kind==4 {
        // A groove winds up between the whorls, with lines along them.
        let turn=v*5.2+chart.x;
        let whorl=abs(fract(turn)-.5)*2.;
        let groove=smoothstep(.80,1.,whorl)*smoothstep(.26,.36,v);
        let line=.5+.5*cos(turn*44.);
        let band=smoothstep(.45,.75,leaf_noise(vec2(turn*3.,chart.x*2.+key*9.)));
        var color=mix(SHELL_PALE[4],SHELL_DARK[4],.65*band*(1.-.5*worn));
        color*=(.72+.40*speck)*(1.-.60*groove*near)*(1.-.16*line*near);
        // It is open at the lower end, and orange inside.
        let mouth=1.-length((chart-vec2(.36,.20))/vec2(.17,.18));
        color=mix(color,mix(vec3(.55,.27,.13),vec3(.045,.022,.012),smoothstep(.10,.55,mouth)),smoothstep(-.03,.04,mouth));
        return ShellSkin(color,near*(.0008*line-.004*groove+.0004*grain-.006*smoothstep(0.,.4,mouth)),.55,1.);
    }
    let ribs=array(11.,14.,0.,0.)[kind];
    let rib=select(.5,.5+.5*cos(3.14159*ribs*u),ribs>0.);
    let rim=.985-.045*(1.-rib)*step(1.,ribs);
    let edge=clamp((rim-v)*LONG/max(fine,1.e-5)+.5,0.,1.);
    // Each year leaves a ring.
    let ring=leaf_noise(vec2(v*(13.+9.*key)+.35*speck,key*31.));
    let thin=leaf_noise(vec2(v*70.,key*17.+u*.7));
    if inside {
        let pearl=mix(vec3(.72,.66,.60),vec3(.70,.52,.47),.7*(1.-v)*step(f32(kind),0.));
        let blue=mix(vec3(.47,.49,.54),SHELL_DARK[2]*2.,smoothstep(.78,.96,v));
        let color=select(pearl,blue,kind==2)*(.84+.14*thin+.10*speck)*(1.-.10*(1.-rib)*near);
        return ShellSkin(color,near*(.0004*rib*v),.24,edge);
    }
    let bands=smoothstep(.40,.72,ring)*(1.-.45*worn);
    var color=mix(SHELL_PALE[kind],SHELL_DARK[kind],clamp(bands*.75+.35*fract(key*5.)-.15,0.,1.));
    color*=(.80+.24*thin)*(.86+.24*speck)*mix(1.,mix(.60,1.08,rib),near*step(1.,ribs));
    // The oldest part has been rubbed white.
    color=mix(color,vec3(.60,.57,.52)*(.8+.3*grain),(.35+.55*worn)*smoothstep(.34,.04,v+.25*(speck-.5)));
    return ShellSkin(color,near*(.0014*rib*v+.0006*thin+.0003*grain),select(.52,.30,kind==2),edge);
}
