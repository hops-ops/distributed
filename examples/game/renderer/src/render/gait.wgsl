// Actor segment tags occupy negative UV.x. All displacement uses actor-local
// metres (feet at y=0, forward +X). The same function is compiled into the
// color and shadow programs, including the sword's local grip transform.

struct GaitPose {
    time: f32,
    phase: f32,
    moving: f32,
    height: f32,
    tier: f32,
    swing: f32,
    charge: f32,
    airborne: f32,
    dead: f32,
    seed: f32,
    wet: f32,
}

fn gait_rot_z(p: vec3<f32>, angle: f32) -> vec3<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec3(c * p.x - s * p.y, s * p.x + c * p.y, p.z);
}

fn gait_rot_y(p: vec3<f32>, angle: f32) -> vec3<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec3(c * p.x - s * p.z, p.y, s * p.x + c * p.z);
}

fn gait_rot_x(p: vec3<f32>, angle: f32) -> vec3<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec3(p.x, c * p.y - s * p.z, s * p.y + c * p.z);
}

fn gait_joint(p: vec3<f32>, pivot: vec3<f32>, pitch: f32, sweep: f32, roll: f32) -> vec3<f32> {
    let offset = gait_rot_z(p - pivot, pitch);
    return pivot + gait_rot_y(gait_rot_x(offset, roll), sweep);
}

fn gait_attack(g: GaitPose) -> f32 {
    return select(0.0, sin(3.14159265 * clamp(g.swing, 0.0, 1.0)), g.swing >= 0.0);
}

fn gait_sweep(g: GaitPose) -> f32 {
    // A deliberate windup, fast cutting middle phase, and eased recovery.
    let t = clamp(g.swing, 0.0, 1.0);
    let winding = 0.76 * smoothstep(0.0, 0.18, t) * (1.0 - smoothstep(0.22, 0.56, t));
    let cut = -1.62 * smoothstep(0.19, 0.61, t) * (1.0 - smoothstep(0.65, 1.0, t));
    return select(0.0, winding + cut, g.swing >= 0.0);
}

fn gait_radius(g: GaitPose) -> f32 {
    if g.tier < 1.5 { return 0.5; }
    if g.tier < 2.5 { return 0.70; }
    if g.tier < 3.5 { return 0.80; }
    return 1.20;
}

fn gait_hip(g: GaitPose, side: f32) -> vec3<f32> {
    let spread = select(0.42, 0.30, g.tier > 2.5 && g.tier < 3.5);
    return vec3(-0.032 * gait_radius(g), 0.44 * g.height, side * spread * gait_radius(g) * 0.85);
}

fn gait_knee(g: GaitPose, side: f32) -> vec3<f32> {
    let spread = select(0.42, 0.30, g.tier > 2.5 && g.tier < 3.5);
    return vec3(-0.03 * gait_radius(g), 0.30 * g.height, side * spread * gait_radius(g));
}

// How much a leg is on its way ahead, off the ground.
fn gait_lifted(g: GaitPose, side: f32) -> f32 {
    let stride = g.phase + select(0.0, 3.14159265, side > 0.0);
    return max(0.0, cos(stride + 0.3)) * g.moving * (1.0 - g.airborne);
}

fn gait_leg_angles(g: GaitPose, side: f32) -> vec2<f32> {
    let stride = g.phase + select(0.0, 3.14159265, side > 0.0);
    let contact = sin(stride);
    let strength = g.moving * (1.0 - 0.28 * g.wet) * (1.0 - g.airborne);
    let forward = contact * (0.36 + 0.06 * g.wet) * strength;
    // The lower leg flexes during the forward recovery and straightens as
    // the foot plants. The alternating stance remains grounded below.
    let recovery = max(0.0, sin(stride + 0.64));
    let knee = -recovery * (0.52 + 0.14 * g.wet) * strength;
    let tucked = 0.20 + 0.10 * side;
    // Legs as short as those of a guardian have to bend a lot to clear the ground.
    let lifted = gait_lifted(g, side);
    return vec2(
        forward + tucked * g.airborne + 0.07 * g.charge + 0.36 * lifted,
        knee - (0.39 - 0.11 * side) * g.airborne - 0.18 * g.charge - 0.58 * lifted,
    );
}

fn gait_leg(p: vec3<f32>, g: GaitPose, side: f32, lower: bool) -> vec3<f32> {
    let angle = gait_leg_angles(g, side);
    var q = p;
    if lower {
        q = gait_joint(q, gait_knee(g, side), angle.y, 0.0, 0.0);
    }
    return gait_joint(q, gait_hip(g, side), angle.x, 0.0, 0.0);
}

// Where the shin of a guardian stands on its foot (`Build::ankle` of guardian.rs).
fn gait_ankle(g: GaitPose, side: f32) -> vec3<f32> {
    let high = select(select(0.133, 0.094, g.tier < 3.5), 0.148, g.tier < 2.5);
    let knee = gait_knee(g, side);
    return vec3(knee.x, high * g.height, knee.z);
}

// How far the toes of a guardian point up. The foot that bears it lies flat on the
// ground, and the other one hangs a little.
fn gait_sole(g: GaitPose, side: f32) -> f32 {
    let angle = gait_leg_angles(g, side);
    let hangs = max(0.18 * gait_lifted(g, side), 0.6 * g.airborne);
    return hangs * (angle.x + angle.y + gait_pitch(g));
}

fn gait_foot(p: vec3<f32>, g: GaitPose, side: f32) -> vec3<f32> {
    let angle = gait_leg_angles(g, side);
    let turn = gait_sole(g, side) - angle.x - angle.y - gait_pitch(g);
    return gait_leg(gait_joint(p, gait_ankle(g, side), turn, 0.0, 0.0), g, side, true);
}

fn gait_shoulder(g: GaitPose, side: f32) -> vec3<f32> {
    let spread = select(0.76, 0.61, g.tier > 2.5 && g.tier < 3.5);
    return vec3(0.035 * gait_radius(g), 0.68 * g.height, side * spread * gait_radius(g) * 0.87);
}

fn gait_elbow(g: GaitPose, side: f32) -> vec3<f32> {
    let spread = select(0.76, 0.61, g.tier > 2.5 && g.tier < 3.5);
    return vec3(0.105 * gait_radius(g), 0.51 * g.height, side * spread * gait_radius(g));
}

fn gait_arm(p: vec3<f32>, g: GaitPose, side: f32, lower: bool) -> vec3<f32> {
    let attack = gait_attack(g);
    let stride = g.phase + select(3.14159265, 0.0, side > 0.0);
    let opposite = sin(stride) * g.moving * (1.0 - g.airborne);
    let idle = 0.025 * sin(g.time * 2.05 + g.seed + side * 0.65);
    let shoulder_pitch = opposite * 0.26 + idle
        + (0.60 + 0.36 * attack) * g.charge + 0.24 * g.airborne;
    let shoulder_sweep = side * (0.15 * g.charge + 0.44 * attack);
    let shoulder_roll = -side * (0.045 + 0.09 * g.airborne + 0.12 * g.wet * g.moving
        + 0.20 * g.charge + 0.09 * attack);
    let elbow_pitch = 0.04 * max(0.0, opposite) + 0.19 * g.airborne + 0.14 * g.wet * g.moving
        + 0.62 * g.charge - 0.32 * attack;
    var q = p;
    if lower {
        q = gait_joint(q, gait_elbow(g, side), elbow_pitch, 0.0, 0.0);
    }
    return gait_joint(q, gait_shoulder(g, side), shoulder_pitch, shoulder_sweep, shoulder_roll);
}

fn gait_quad_leg(p: vec3<f32>, g: GaitPose, leg: i32, paw: bool) -> vec3<f32> {
    let front = leg < 2;
    let side = select(-1.0, 1.0, leg == 1 || leg == 3);
    let x = select(-0.50, 0.52, front);
    let paired = leg == 1 || leg == 2;
    let phase = g.phase + select(0.0, 3.14159265, paired);
    let strength = g.moving * (1.0 - 0.25 * g.wet) * (1.0 - g.airborne);
    let pitch = sin(phase) * 0.29 * strength + select(-0.20, 0.22, front) * g.airborne;
    let fold = -max(0.0, sin(phase + 0.78)) * 0.29 * strength - 0.28 * g.airborne;
    let hip = vec3(x * 0.79 * 0.5, 0.34 * g.height, side * 0.69 * 0.82 * 0.5);
    let ankle = vec3(x * 0.5, 0.17 * g.height, side * 0.69 * 0.5);
    var q = p;
    if paw {
        q = gait_joint(q, ankle, fold, 0.0, 0.0);
    }
    return gait_joint(q, hip, pitch, 0.04 * side * sin(phase) * strength, 0.0);
}

fn gait_pitch(g: GaitPose) -> f32 {
    // A brisk stride inclines the body forward. A charging sentinel bears
    // its weight down before striking, without moving the collision origin.
    return -0.047 * g.moving - 0.065 * g.charge + 0.06 * g.airborne;
}

fn gait_lean(p: vec3<f32>, g: GaitPose) -> vec3<f32> {
    let pitch = gait_pitch(g);
    let roll = 0.023 * sin(g.phase) * g.moving * (1.0 - g.airborne);
    let q = gait_rot_x(gait_rot_z(p, pitch), roll);
    return vec3(q.x, q.y * (1.0 - 0.055 * g.charge), q.z);
}

fn gait_ground_offset(g: GaitPose) -> f32 {
    // Both stance feet use the same analytic hip/knee transforms as the
    // mesh. Correct the minimum sole height, then include a small rise
    // between contacts. Jump height itself remains the simulation's job.
    var bottom = g.height;
    // The soles of the stone ones that walk upright have a round rim this thick.
    let rim = select(0.0, 0.075 * gait_radius(g), g.tier > 1.5);
    if g.tier < 1.5 {
        for (var leg = 0; leg < 4; leg += 1) {
            let x = select(-0.50, 0.52, leg < 2) * 0.5;
            let side = select(-1.0, 1.0, leg == 1 || leg == 3);
            let point = vec3(x + 0.045 * 0.5, 0.0, side * 0.69 * 0.5);
            let planted = gait_lean(gait_quad_leg(point, g, leg, true), g);
            bottom = min(bottom, planted.y);
        }
    } else {
        for (var index = 0; index < 2; index += 1) {
            let side = select(-1.0, 1.0, index == 1);
            let ankle = gait_ankle(g, side);
            let pitch = gait_sole(g, side);
            // From the ankle to the heel and to the toes.
            let ends = vec2(-0.085, 0.38) * gait_radius(g) * sin(pitch);
            let sole = min(ends.x, ends.y) - (ankle.y - rim) * cos(pitch);
            bottom = min(bottom, gait_lean(gait_leg(ankle, g, side, true), g).y + sole);
        }
    }
    return (rim - bottom) * (1.0 - g.airborne) * (1.0 - g.dead);
}

fn gait_sword(p: vec3<f32>, g: GaitPose) -> vec3<f32> {
    // The first-person grip and bracer move in the camera basis.
    let scale = g.height / 1.8;
    let blade = (p - vec3(-0.46, 0.0, 0.0)) * scale;
    let attack = gait_attack(g);
    let stride = sin(g.phase) * g.moving;
    let breathe = sin(g.time * 1.75 + g.seed) * 0.012;
    let sweep = gait_sweep(g);
    let aquatic=clamp(dot(u.custom[4].xyz,vec3(1.)),0.,1.);
    let idle_aquatic=aquatic*(1.-smoothstep(.04,.45,attack));
    let grip = vec3(
        0.84 - 0.095 * attack,
        1.265 + breathe + 0.027 * stride + 0.12 * attack - .48*idle_aquatic - .88*u.custom[5].y,
        0.54 + 0.026 * stride + 0.11 * sweep,
    ) * scale;
    let yaw = -0.43 + sweep * 0.71;
    let pitch = 0.67 + 0.13 * attack - 0.085 * g.airborne + 0.024 * stride - .67*idle_aquatic;
    let roll = 0.25 + 0.40 * attack + 0.03 * stride;
    return grip + gait_rot_y(gait_rot_z(gait_rot_x(blade,roll),pitch),yaw);
}

// Guardians wade on their own feet or paddle with all four paws.
fn mob_water_leg(p:vec3<f32>,g:GaitPose,side:f32,lower:bool,swim:bool)->vec3<f32>{
    let phase=u.custom[5].x+select(0.,3.14159265,side>0.);
    let kick=sin(phase);
    let recover=max(0.,sin(phase+.70));
    var hip=.19+.16*kick*g.moving;
    var knee=-.31-.19*recover*g.moving;
    var spread=-side*(.08+.09*abs(kick)*g.moving);
    if swim {
        hip=.29+.40*kick*(.54+.46*g.moving);
        knee=-.32-.49*recover;
        spread=-side*(.14+.12*recover);
    }
    var q=p;
    if lower {q=gait_joint(q,gait_knee(g,side),knee,0.,0.);}
    return gait_joint(q,gait_hip(g,side),hip,side*.075*kick*g.moving,spread);
}
fn mob_water_arm(p:vec3<f32>,g:GaitPose,side:f32,lower:bool,swim:bool)->vec3<f32>{
    let phase=u.custom[5].x+select(0.,3.14159265,side>0.);
    let push=sin(phase);
    let recover=max(0.,cos(phase));
    var pitch=.18+.19*push*g.moving;
    var roll=-side*(.23+.09*g.moving);
    var elbow=.24+.15*recover;
    var sweep=side*.06*push;
    if swim {
        pitch=.57+.44*push*(.63+.37*g.moving);
        roll=-side*(.38+.26*recover);
        elbow=.27+.53*recover;
        sweep=-side*(.11+.29*push);
    }
    var q=p;
    if lower {q=gait_joint(q,gait_elbow(g,side),elbow,-side*.16*recover,0.);}
    q=gait_joint(q,gait_shoulder(g,side),pitch,sweep,roll);
    let combat=max(smoothstep(.03,.45,gait_attack(g)),smoothstep(.08,.62,g.charge));
    return mix(q,gait_arm(p,g,side,lower),combat);
}
fn mob_water_paw(p:vec3<f32>,g:GaitPose,leg:i32,paw:bool,swim:bool)->vec3<f32>{
    let front=leg<2;
    let side=select(-1.,1.,leg==1||leg==3);
    let paired=leg==1||leg==2;
    let phase=u.custom[5].x+select(0.,3.14159265,paired)+select(.53,0.,front);
    let drive=sin(phase);
    let recovery=max(0.,sin(phase+.84));
    let x=select(-.50,.52,front);
    let hip=vec3(x*.79*.5,.34*g.height,side*.69*.82*.5);
    let ankle=vec3(x*.5,.17*g.height,side*.69*.5);
    var pitch=.18*drive*g.moving;
    var fold=-.10-.16*recovery*g.moving;
    var spread=-side*.10;
    if swim {
        pitch=select(-.15,.15,front)+.66*drive*(.55+.45*g.moving);
        fold=-.16-.60*recovery;
        spread=-side*(.13+.20*recovery);
    }
    var q=p;
    if paw {q=gait_joint(q,ankle,fold,0.,0.);}
    return gait_joint(q,hip,pitch,side*.09*drive,spread);
}
fn mob_water_body(p:vec3<f32>,g:GaitPose,swim:bool)->vec3<f32>{
    let phase=u.custom[5].x;
    let quad=g.tier<1.5;
    let pivot=vec3(0.,g.height*select(.44,.45,quad),0.);
    var pitch=-.075-.05*g.moving;
    var roll=.04*sin(phase)*g.moving;
    var lift=-.04*g.height;
    if swim {
        // Nose-up trim lifts the scarab's low-set eyes above the water.
        // Guardians lean forward and keep the chin high while sculling.
        pitch=select(-.12,.095,quad)+.023*sin(phase);
        roll=select(.035,.027,quad)*cos(phase);
        lift=g.height*(.014+.016*cos(phase*2.));
    }
    let q=gait_joint(p,pivot,pitch-.055*g.charge,0.,roll);
    return vec3(q.x,q.y*(1.-.045*g.charge)+lift,q.z);
}
// Keep the lowest paw or boot sole on the actual ice support.
fn mob_ice_offset(g:GaitPose)->f32{
    var bottom=g.height;
    if g.tier<1.5 {
        for(var leg=0;leg<4;leg++){
            let x=select(-.50,.52,leg<2)*.5;
            let side=select(-1.,1.,leg==1||leg==3);
            for(var edge=0;edge<2;edge++){
                let sole=vec3(x+.045*.5+select(-.09,.09,edge==1),0.,side*.69*.5);
                bottom=min(bottom,mob_water_body(mob_water_paw(sole,g,leg,true,false),g,false).y);
            }
        }
    }else{
        let radius=gait_radius(g);
        let span=select(.42,.30,g.tier>2.5&&g.tier<3.5)*radius;
        for(var i=0;i<2;i++){
            let side=select(-1.,1.,i==1);
            for(var edge=0;edge<2;edge++){
                let sole=vec3(select(-.17,.50,edge==1)*radius,0.,side*span);
                bottom=min(bottom,mob_water_body(mob_water_leg(sole,g,side,true,false),g,false).y);
            }
        }
    }
    return clamp(-bottom,-.15*g.height,.15*g.height);
}
fn mob_travel_pose(p:vec3<f32>,g:GaitPose,tag:i32,swim:bool)->vec3<f32>{
    var q=p;
    if tag>=14&&tag<=21 {
        let leg=select(tag-14,tag-18,tag>=18);
        q=mob_water_paw(p,g,leg,tag>=18,swim);
    }else if tag>=2&&tag<=5 {
        let side=select(-1.,1.,tag==3||tag==5);
        q=mob_water_leg(p,g,side,tag>=4,swim);
    }else if tag>=6&&tag<=9 {
        let side=select(-1.,1.,tag==7||tag==9);
        q=mob_water_arm(p,g,side,tag>=8,swim);
    }else if tag==1&&g.tier>1.5 {
        let head=smoothstep(.77,.88,p.y/g.height);
        let chin=select(.02,.14,swim);
        q=mix(p,gait_joint(p,vec3(0.,g.height*.81,0.),chin,.035*sin(u.custom[5].x),0.),head);
    }
    q=mob_water_body(q,g,swim);
    if !swim {q.y+=mob_ice_offset(g);}
    return q;
}
fn blended_travel(p:vec3<f32>,g:GaitPose,tag:i32,modes:vec4<f32>)->vec3<f32>{
    var q=vec3(0.);
    if modes.x>.001 {q+=mob_travel_pose(p,g,tag,true)*modes.x;}
    if modes.w>.001 {q+=mob_travel_pose(p,g,tag,false)*modes.w;}
    return q;
}
fn deform(p: vec3<f32>, n: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    if uv.x > -0.5 { return p; }
    let motion = u.custom[0];
    let combat = u.custom[1];
    let status = u.custom[2];
    let g = GaitPose(
        motion.x, motion.y + status.z * 0.30,
        clamp(motion.z, 0.0, 1.0) * (1.0 - clamp(status.y, 0.0, 1.0)),
        max(0.1, motion.w), combat.y, combat.z,
        clamp(combat.w, 0.0, 1.0),
        clamp(status.x, 0.0, 1.0), clamp(status.y, 0.0, 1.0),
        status.z, clamp(status.w / max(0.35, motion.w * 0.36), 0.0, 1.0),
    );
    let tag = i32(round(-uv.x));
    if tag == 13 { return gait_sword(p, g); }
    let modes=clamp(u.custom[4],vec4(0.),vec4(1.))*(1.-g.dead);
    let total=clamp(modes.x+modes.w,0.,1.);
    if total>.999 {return blended_travel(p,g,tag,modes);}
    var q = p;
    if tag >= 2 && tag <= 5 {
        let side = select(-1.0, 1.0, tag == 3 || tag == 5);
        // The feet of a guardian are stones of their own (`FOOT` of guardian.rs).
        if fract(-uv.x) > 0.1 { q = gait_foot(p, g, side); }
        else { q = gait_leg(p, g, side, tag >= 4); }
    } else if tag >= 6 && tag <= 9 {
        let side = select(-1.0, 1.0, tag == 7 || tag == 9);
        q = gait_arm(p, g, side, tag >= 8);
    } else if tag >= 14 && tag <= 21 {
        let leg = select(tag - 14, tag - 18, tag >= 18);
        q = gait_quad_leg(p, g, leg, tag >= 18);
    } else if tag == 1 {
        // A subtle expansion under the cuirass only, keeping metal plates
        // near their authored form. The small head turn rests at idle.
        let torso = smoothstep(0.37, 0.58, p.y / g.height) * (1.0 - smoothstep(0.67, 0.80, p.y / g.height));
        let breath = (0.5 + 0.5 * sin(g.time * 2.05 + g.seed)) * (1.0 - 0.70 * g.moving);
        q.x *= 1.0 + torso * breath * 0.017;
        q.z *= 1.0 + torso * breath * 0.013;
        if g.tier < 1.5 {
            let lift = smoothstep(0.34, 0.80, p.y/g.height);
            q.y += lift * 0.04 * g.height * g.wet;
        }
        let turn = 0.035 * sin(g.time * 0.92 + g.seed) * (1.0 - g.moving);
        let head = smoothstep(0.78, 0.87, p.y / g.height);
        q = mix(q, gait_joint(q, vec3(0.0, g.height * 0.81, 0.0), 0.0, turn, 0.0), head);
    }

    q = gait_lean(q, g);
    q.y += gait_ground_offset(g);
    if total>.001 {q=q*(1.-total)+blended_travel(p,g,tag,modes);}
    // A defeated guardian turns down around its feet and settles low.
    if g.dead > 0.0 {
        let fall = smoothstep(0.0, 1.0, g.dead);
        q = gait_rot_z(q, -1.32 * fall);
        q.y += 0.13 * g.height * fall;
    }
    return q;
}
