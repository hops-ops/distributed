// Leaves of a tree, cut out of flat sprays (trees.rs). Their UV runs across the
// spray, with 8 more for each one, and along it from its foot; a spray is 3.2
// long and 2.4 wide. Wood has a negative length. The shadow pass cuts them the
// same way, so that the sun comes through between the leaves.
const FERN=8;
const CREEPER=9;

// The wind takes a tree from the ground of its room up.
// The boughs that let go of their snow (bough.rs), two rows each: where one begins and since
// when it is bare, then its end and how bare it is still. Here is how far out along one of
// them a place is, how far beside it in halves of its width, and how far above.
fn beside(p:vec3<f32>,k:i32)->vec3<f32>{
    let foot=u.custom[k].xyz;
    let way=u.custom[k+1].xyz-foot;
    let along=clamp(dot(p-foot,way)/dot(way,way),0.,1.);
    let off=p-foot-along*way;
    return vec3(along,length(off.xz)/(.05+.42*length(way)),off.y);
}
const FALLS=14;
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let breeze=u.custom[1];
    let phase=breeze.x+dot(p.xz,vec2(.31,-.19));
    let lever=clamp((p.y-breeze.w-1.)/9.,0.,1.);
    let gust=.56+.34*sin(phase)+.23*sin(phase*2.+p.y*.54);
    var shift=vec3(breeze.y,0.,breeze.z)*lever*lever*gust*.8;
    if uv.y>0. {
        let flutter=sin(phase*4.+p.x*2.7+p.z*1.8+p.y*2.4)*uv.y*.045*(.3+length(breeze.yz));
        shift+=vec3(-breeze.z*.3,1.,breeze.y*.3)*flutter;
        // A bough springs up when its load is gone, and swings for a while.
        for(var k=2;k<FALLS && u.custom[k].w>0.;k+=2){
            let at=beside(p,k);
            let own=(1.-smoothstep(.8,1.4,at.y))*(1.-smoothstep(.2,.45,abs(at.z)));
            let t=u.custom[k].w;
            shift.y+=own*at.x*at.x*(.09*u.custom[k+1].w*smoothstep(0.,.35,t)+.15*exp(-1.5*t)*sin(11.*t));
        }
    }
    return p+shift;
}
// In winter only the twigs are left of a spray.
fn winter()->bool{return u.custom[0].x>.5;}
fn bare(kind:i32)->bool{return winter() && kind<6;}
struct Twig {
    // How far inside of a twig or a leaf (negative: outside), in units of the UV.
    inside:f32,
    wood:f32,
    // How bright the leaf is, with its midrib dark, and its random number.
    tone:f32,
    key:f32,
}
fn plant_kind(uv:vec2<f32>)->i32{return i32(floor(uv.x*.125+.5)/64.);}
const FROND=.21;
