// Actor segment tags occupy negative UV.x. All displacement uses actor-local
// metres (feet at y=0, forward +X). The same function is compiled into the
// color and shadow programs, including the sword's local grip transform.

struct GaitPose {
    time: f32,
    phase: f32,
    moving: f32,
    height: f32,
    mob: f32,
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
    if g.mob > 0.5 {
        let spread = select(0.42, 0.30, g.tier > 2.5 && g.tier < 3.5);
        return vec3(-0.032 * gait_radius(g), 0.44 * g.height, side * spread * gait_radius(g) * 0.85);
    }
    let scale = g.height / 1.8;
    return vec3(-0.014, 0.76, side * 0.132) * scale;
}

fn gait_knee(g: GaitPose, side: f32) -> vec3<f32> {
    if g.mob > 0.5 {
        let spread = select(0.42, 0.30, g.tier > 2.5 && g.tier < 3.5);
        return vec3(-0.03 * gait_radius(g), 0.30 * g.height, side * spread * gait_radius(g));
    }
    return vec3(0.02, 0.49, side * 0.145) * (g.height / 1.8);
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
    let lifted = g.mob * gait_lifted(g, side);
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
    if g.mob > 0.5 {
        let spread = select(0.76, 0.61, g.tier > 2.5 && g.tier < 3.5);
        return vec3(0.035 * gait_radius(g), 0.68 * g.height, side * spread * gait_radius(g) * 0.87);
    }
    return vec3(0.0, 1.30, side * 0.287) * (g.height / 1.8);
}

fn gait_elbow(g: GaitPose, side: f32) -> vec3<f32> {
    if g.mob > 0.5 {
        let spread = select(0.76, 0.61, g.tier > 2.5 && g.tier < 3.5);
        return vec3(0.105 * gait_radius(g), 0.51 * g.height, side * spread * gait_radius(g));
    }
    return vec3(0.075, 1.075, side * 0.35) * (g.height / 1.8);
}

fn gait_arm(p: vec3<f32>, g: GaitPose, side: f32, lower: bool) -> vec3<f32> {
    let attack = gait_attack(g);
    let sweep = gait_sweep(g);
    let stride = g.phase + select(3.14159265, 0.0, side > 0.0);
    let opposite = sin(stride) * g.moving * (1.0 - g.airborne);
    let idle = 0.025 * sin(g.time * 2.05 + g.seed + side * 0.65);
    // The weapon hand is carried more steadily than the unarmed hand. The
    // opposite shoulder counters the weight of a slashing blade.
    var shoulder_pitch = opposite * select(0.26, 0.12, side > 0.0 && g.mob < 0.5) + idle;
    var shoulder_sweep = 0.0;
    var shoulder_roll = -side * (0.045 + 0.09 * g.airborne);
    var elbow_pitch = 0.04 * max(0.0, opposite) + 0.19 * g.airborne;
    var elbow_sweep = 0.0;
    // The wet stride opens the arms slightly for balance, with a small
    // alternating push from the elbows.
    shoulder_roll -= side * 0.12 * g.wet * g.moving;
    elbow_pitch += 0.14 * g.wet * g.moving;
    if g.mob > 0.5 {
        shoulder_pitch += (0.60 + 0.36 * attack) * g.charge + 0.24 * g.airborne;
        shoulder_sweep = side * (0.15 * g.charge + 0.44 * attack);
        shoulder_roll -= side * (0.20 * g.charge + 0.09 * attack);
        elbow_pitch += 0.62 * g.charge - 0.32 * attack;
    } else if side > 0.0 {
        shoulder_pitch += 0.19 * attack + 0.12 * g.airborne;
        shoulder_sweep = sweep * 0.58;
        shoulder_roll -= 0.12 * attack;
        elbow_pitch += 0.18 * attack;
        elbow_sweep = sweep * 0.44;
    } else {
        shoulder_pitch += -0.25 * attack + 0.37 * g.airborne;
        shoulder_sweep = -sweep * 0.19;
        shoulder_roll += 0.14 * attack;
    }
    var q = p;
    if lower {
        q = gait_joint(q, gait_elbow(g, side), elbow_pitch, elbow_sweep, 0.0);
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
    var bottom = select(0.0, g.height, g.mob > 0.5);
    // The soles of the stone ones that walk upright have a round rim this thick.
    let rim = select(0.0, 0.075 * gait_radius(g), g.mob > 0.5 && g.tier > 1.5);
    if g.mob > 0.5 && g.tier < 1.5 {
        for (var leg = 0; leg < 4; leg += 1) {
            let x = select(-0.50, 0.52, leg < 2) * 0.5;
            let side = select(-1.0, 1.0, leg == 1 || leg == 3);
            let point = vec3(x + 0.045 * 0.5, 0.0, side * 0.69 * 0.5);
            let planted = gait_lean(gait_quad_leg(point, g, leg, true), g);
            bottom = min(bottom, planted.y);
        }
    } else if g.mob > 0.5 {
        for (var index = 0; index < 2; index += 1) {
            let side = select(-1.0, 1.0, index == 1);
            let ankle = gait_ankle(g, side);
            let pitch = gait_sole(g, side);
            // From the ankle to the heel and to the toes.
            let ends = vec2(-0.085, 0.38) * gait_radius(g) * sin(pitch);
            let sole = min(ends.x, ends.y) - (ankle.y - rim) * cos(pitch);
            bottom = min(bottom, gait_lean(gait_leg(ankle, g, side, true), g).y + sole);
        }
    } else {
        for (var index = 0; index < 2; index += 1) {
            let side = select(-1.0, 1.0, index == 1);
            let scale = g.height / 1.8;
            let left = gait_lean(gait_leg(vec3(-0.108, 0.0, side * 0.145) * scale, g, side, true), g);
            let right = gait_lean(gait_leg(vec3(0.206, 0.0, side * 0.145) * scale, g, side, true), g);
            bottom = min(bottom, min(left.y, right.y));
        }
    }
    let on_ground = (1.0 - g.airborne) * (1.0 - g.dead);
    // Stone does not bounce: one of its feet always bears a guardian.
    if g.mob > 0.5 { return (rim - bottom) * on_ground; }
    let bob = (0.008 + 0.009 * (1.0 - cos(g.phase * 2.0))) * g.height * g.moving;
    return (clamp(-bottom, 0.0, g.height * 0.075) + bob) * on_ground;
}

fn gait_sword(p: vec3<f32>, g: GaitPose) -> vec3<f32> {
    // Sword vertices are authored with a longitudinal +X axis; the wrapped
    // grip spans x=-0.60..-0.28. Place its centre inside the right fist.
    // All subsequent joint transforms are identical to that fist's.
    let scale = g.height / 1.8;
    let fist = vec3(0.24, 0.893, 0.332) * scale;
    let blade = (p - vec3(-0.46, 0.0, 0.0)) * scale;
    let attack = gait_attack(g);
    if u.custom[3].w > 0.5 {
        // Eyepoint and sword share the camera basis; the grip is raised
        // into the lower right of the view instead of remaining below the
        // camera frustum. The same rigid blade and guard are used in both
        // cameras. The first-person mesh includes a short armored bracer.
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
    let yaw = 0.84 + gait_sweep(g) * 0.36;
    let pitch = 0.115 + 0.29 * attack + 0.14 * g.airborne;
    let local = gait_rot_y(gait_rot_z(blade,pitch),yaw);
    return gait_arm(fist+local,g,1.0,true);
}

// Travel poses share the authored hip, knee, shoulder and wrist joints.
// Mode weights crossfade on the CPU; only active poses run for each vertex.
fn travel_leg(p:vec3<f32>,g:GaitPose,side:f32,lower:bool,mode:i32)->vec3<f32>{
    let phase=u.custom[5].x;
    let alternating=phase+select(0.,3.14159265,side>0.);
    var hip=0.;var knee=0.;var spread=0.;var swing=0.;
    if mode==1 {
        // Breaststroke: tuck the knees in recovery, open and kick the legs
        // behind the body as the arms finish the pull. At rest scull gently.
        let tuck=smoothstep(-.45,.85,sin(phase-1.28));
        hip=.12+.50*tuck*(.35+.65*g.moving);
        knee=-.18-.82*tuck*(.42+.58*g.moving);
        spread=-side*(.08+.32*tuck)*(.42+.58*g.moving);
        swing=side*.12*tuck;
    } else if mode==2 {
        // A streamlined flutter kick. The opposite leg lengthens while the
        // recovering knee flexes, including gentle motion when hovering.
        hip=.19*sin(alternating*1.7)*(.36+.64*g.moving);
        knee=-.10-.32*max(0.,sin(alternating*1.7+.65));
        spread=-side*.05;
    } else if mode==3 {
        // Hips sit on the bench; bent knees and shins place both soles down
        // into the well of the skiff, ahead of the pelvis.
        hip=1.89+.045*sin(u.custom[5].z)*u.custom[5].w;
        knee=-1.24;
        spread=-side*.08;
    } else {
        // Skating: weight transfers onto one bent leg, the other extends
        // laterally and returns under the body for the next long glide.
        let push=max(0.,sin(alternating));
        let return_leg=max(0.,-sin(alternating+.48));
        hip=.24+.18*return_leg*g.moving-.17*push*g.moving;
        knee=-.46+.27*push*g.moving-.16*return_leg*g.moving;
        spread=-side*(.10+.35*push*g.moving);
        swing=side*.12*push*g.moving;
    }
    var q=p;
    if lower {q=gait_joint(q,gait_knee(g,side),knee,0.,0.);}
    return gait_joint(q,gait_hip(g,side),hip,swing,spread);
}
// Mechanical oar handle position, identical to pose::Rowing in Rust.
fn row_grip(side:f32)->vec3<f32>{
    let phase=u.custom[5].z;
    let m=clamp(u.custom[5].w,0.,1.);
    let x=.50*m*cos(phase);
    let y=-.22-.15*m-.34*m*sin(phase);
    let d=vec3(x,y,side*sqrt(max(0.,1.-x*x-y*y)));
    return vec3(.32,.42,side*.56)-.39*d;
}
fn row_pitch()->f32{
    return -.09-.045*sin(u.custom[5].z)*clamp(u.custom[5].w,0.,1.);
}
fn row_offset(scale:f32)->vec3<f32>{
    return vec3(.12,-.74,0.)*scale;
}
// Minimal rotation between the authored and solved bone directions.
fn row_rotate(p:vec3<f32>,source_dir:vec3<f32>,target_dir:vec3<f32>)->vec3<f32>{
    let a=normalize(source_dir);
    let b=normalize(target_dir);
    let v=cross(a,b);
    let c=clamp(dot(a,b),-1.,1.);
    if c<-.999 {
        let axis=normalize(cross(a,select(vec3(1.,0.,0.),vec3(0.,1.,0.),abs(a.x)>.8)));
        return 2.*axis*dot(axis,p)-p;
    }
    return p+cross(v,p)+cross(v,cross(v,p))/(1.+c);
}
fn row_arm(p:vec3<f32>,g:GaitPose,side:f32,lower:bool)->vec3<f32>{
    let scale=g.height/1.8;
    let shoulder=gait_shoulder(g,side);
    let elbow=gait_elbow(g,side);
    let fist=vec3(select(.161,.24,side>0.),.893,side*.332)*scale;
    // Undo the shared seat/torso transform before solving. Both hands
    // land precisely on the handles after travel_body applies it again.
    let pelvis=vec3(0.,.76*scale,0.);
    let grip_at=row_grip(side)-vec3(0.,.21,0.);
    let wrist=pelvis+gait_rot_z(grip_at-row_offset(scale)-pelvis,-row_pitch());
    let upper=elbow-shoulder;
    let fore=fist-elbow;
    let l1=length(upper);
    let l2=length(fore);
    let reach=wrist-shoulder;
    let axis=normalize(reach);
    let d=clamp(length(reach),abs(l1-l2)+.001,l1+l2-.001);
    let a=(l1*l1-l2*l2+d*d)/(2.*d);
    let normal=vec3(-.08,-1.,side*.72);
    let bend=normalize(normal-axis*dot(normal,axis));
    let solved=shoulder+axis*a+bend*sqrt(max(0.,l1*l1-a*a));
    if lower {
        return solved+row_rotate(p-elbow,fore,wrist-solved);
    }
    return shoulder+row_rotate(p-shoulder,upper,solved-shoulder);
}
fn travel_arm(p:vec3<f32>,g:GaitPose,side:f32,lower:bool,mode:i32)->vec3<f32>{
    let phase=u.custom[5].x;
    let alternating=phase+select(0.,3.14159265,side>0.);
    let moving=g.moving;
    var shoulder=0.;var roll=0.;var sweep=0.;var elbow=0.;var elbow_yaw=0.;
    if mode==1 {
        let pull=smoothstep(-.24,.84,sin(phase));
        let recovery=smoothstep(-.35,.78,sin(phase+1.72));
        shoulder=mix(1.32,2.82,moving)*(1.-.36*pull)+.14*sin(phase+.8);
        roll=-side*(.32+.72*pull)*(.59+.41*moving);
        sweep=side*(.35*pull-.18*recovery);
        elbow=.25+.84*recovery;
        elbow_yaw=-side*.45*recovery;
    } else if mode==2 {
        let scull=.5+.5*sin(alternating);
        shoulder=2.64-.30*scull;
        roll=-side*(.13+.20*scull);
        elbow=.17+.20*scull;
        sweep=side*.12*scull;
    } else if mode==3 {
        let rowing=row_arm(p,g,side,lower);
        // The striking hand leaves its oar during a deliberate swing.
        // Its blade uses exactly the same transform as the glove.
        let attack=gait_attack(g);
        return mix(rowing,gait_arm(p,g,side,lower),smoothstep(.03,.45,attack)*select(0.,1.,side>0.));
    } else {
        shoulder=.16+.31*sin(alternating)*moving;
        roll=-side*(.46+.23*moving);
        elbow=.18+.28*moving;
        sweep=side*.16*cos(alternating)*moving;
    }
    var q=p;
    if lower {q=gait_joint(q,gait_elbow(g,side),elbow,elbow_yaw,0.);}
    q=gait_joint(q,gait_shoulder(g,side),shoulder,sweep,roll);
    // The weapon and its hand use this exact same travel transform. Keep
    // the original cutting pose active while a player swings on the move.
    let attack=gait_attack(g);
    if attack>.03 {return mix(q,gait_arm(p,g,side,lower),smoothstep(.03,.45,attack)*select(.67,1.,side>0.));}
    return q;
}
fn travel_body(p:vec3<f32>,g:GaitPose,mode:i32)->vec3<f32>{
    let scale=g.height/1.8;
    let phase=u.custom[5].x;
    var q=p;
    if mode==1 {
        let pivot=vec3(0.,.94*scale,0.);
        let pitch=-mix(.94,1.34,g.moving)+.035*sin(phase);
        q=gait_joint(q,pivot,pitch,0.,.035*sin(phase));
        q.y+=(-.035+.027*cos(phase))*scale;
    } else if mode==2 {
        q=gait_joint(q,vec3(0.,.56*scale,0.),-1.40+.035*cos(phase),0.,.05*sin(phase));
        q.y-=.08*scale;
    } else if mode==3 {
        q=gait_joint(q,vec3(0.,.76*scale,0.),row_pitch(),0.,0.);
        q+=row_offset(scale);
    } else {
        q=gait_joint(q,vec3(0.,.76*scale,0.),-.15-.04*g.moving,0.,.14*sin(phase)*g.moving);
        q.y-=.12*scale;
    }
    return q;
}
fn skate_sole(g:GaitPose)->f32{
    let scale=g.height/1.8;
    var y=0.;
    for(var i=0;i<2;i++){
        let side=select(-1.,1.,i==1);
        let a=travel_body(travel_leg(vec3(-.11,-.052,side*.145)*scale,g,side,true,4),g,4);
        let b=travel_body(travel_leg(vec3(.19,-.052,side*.145)*scale,g,side,true,4),g,4);
        y=min(y,min(a.y,b.y));
    }
    return max(0.,-.018-y);
}
fn travel_pose(p:vec3<f32>,g:GaitPose,tag:i32,mode:i32)->vec3<f32>{
    let scale=g.height/1.8;
    let phase=u.custom[5].x;
    var q=p;
    if (tag>=2&&tag<=5) || tag==22 || tag==23 {
        let side=select(-1.,1.,tag==3||tag==5||tag==23);
        q=travel_leg(p,g,side,tag>=4,mode);
    } else if tag>=6&&tag<=9 {
        let side=select(-1.,1.,tag==7||tag==9);
        q=travel_arm(p,g,side,tag>=8,mode);
    } else if tag==10 {
        // Wet fabric streams with the stroke instead of using dry wind flap.
        let hem=1.-smoothstep(.22,.76,p.y/max(.1,g.height));
        if mode<=2 {
            // Flow gathers the hem closer against the back and trails
            // it behind the legs, rather than lifting a rigid cape panel.
            q.x=mix(q.x,-.075*scale,hem*.83);
            q.z*=1.-.40*hem;
            q.y-=hem*scale*.10;
        } else {q.x-=hem*scale*(.035+.10*g.moving);}
        q.y+=hem*scale*.045*sin(phase*.8+p.z*5.);
        q.z+=hem*scale*.06*sin(phase+p.y*8.+p.z*3.);
    } else if tag==11||tag==12 {
        let side=select(-1.,1.,tag==12);
        let weight=1.-smoothstep(.27,.45,p.y/max(.1,g.height));
        q=mix(p,travel_leg(p,g,side,false,mode),weight*.83);
    } else if tag==13 {
        let fist=vec3(.24,.893,.332)*scale;
        let blade=(p-vec3(-.46,0.,0.))*scale;
        let attack=gait_attack(g);
        let aquatic=select(0.,1.-smoothstep(.04,.45,attack),mode<=3);
        let pitch=.115+.29*attack-1.16*aquatic;
        let local=gait_rot_y(gait_rot_z(blade,pitch),.84+gait_sweep(g)*.36);
        q=travel_arm(fist+local,g,1.,true,mode);
    } else if tag==1 {
        let head=smoothstep(.78,.87,p.y/g.height);
        let angle=select(select(.79,.96,mode==2),.05,mode>=3);
        q=mix(p,gait_joint(p,vec3(0.,g.height*.81,0.),angle,.06*sin(phase),0.),head);
    }
    q=travel_body(q,g,mode);
    if mode==4 {q.y+=skate_sole(g);}
    return q;
}

// Mob limbs use their own authored pivots and anatomy. The low scarab
// paddles on four independent joints; larger guardians tread upright.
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
// Keep the lowest sole on the actual ice support. Mob models have their
// own broad paws or boot soles and never receive the player's skate mesh.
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
    if g.mob>.5 {
        if modes.x>.001 {q+=mob_travel_pose(p,g,tag,true)*modes.x;}
        if modes.w>.001 {q+=mob_travel_pose(p,g,tag,false)*modes.w;}
        return q;
    }
    if modes.x>.001 {q+=travel_pose(p,g,tag,1)*modes.x;}
    if modes.y>.001 {q+=travel_pose(p,g,tag,2)*modes.y;}
    if modes.z>.001 {q+=travel_pose(p,g,tag,3)*modes.z;}
    if modes.w>.001 {q+=travel_pose(p,g,tag,4)*modes.w;}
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
        max(0.1, motion.w), combat.x, combat.y, combat.z,
        clamp(combat.w, 0.0, 1.0),
        clamp(status.x, 0.0, 1.0), clamp(status.y, 0.0, 1.0),
        status.z, clamp(status.w / max(0.35, motion.w * 0.36), 0.0, 1.0),
    );
    let tag = i32(round(-uv.x));
    let modes=clamp(u.custom[4],vec4(0.),vec4(1.))*(1.-g.dead);
    if tag==22 || tag==23 {
        // A collapsed runner emits no triangles in walking or swimming.
        let anchor=vec3(.04,0.,select(-.145,.145,tag==23))*(g.height/1.8);
        let blade=mix(anchor,p,modes.w);
        if modes.w<.001 {return anchor;}
        let side=select(-1.,1.,tag==23);
        var foot=gait_lean(gait_leg(blade,g,side,true),g);
        foot.y+=gait_ground_offset(g);
        return mix(foot,travel_pose(blade,g,tag,4),modes.w);
    }
    let total=clamp(dot(modes,vec4(1.)),0.,1.);
    if total>.999 && (tag!=13 || u.custom[3].w<.5) {return blended_travel(p,g,tag,modes);}
    var q = p;
    if tag >= 2 && tag <= 5 {
        let side = select(-1.0, 1.0, tag == 3 || tag == 5);
        // The feet of a guardian are stones of their own (`FOOT` of guardian.rs).
        if g.mob > 0.5 && fract(-uv.x) > 0.1 { q = gait_foot(p, g, side); }
        else { q = gait_leg(p, g, side, tag >= 4); }
    } else if tag >= 6 && tag <= 9 {
        let side = select(-1.0, 1.0, tag == 7 || tag == 9);
        q = gait_arm(p, g, side, tag >= 8);
    } else if tag == 10 {
        let hem = 1.0 - smoothstep(0.22, 0.76, p.y / max(0.1, g.height));
        let flutter = sin(g.time * 3.7 + p.z * 6.8 + p.y * 5.9 + g.seed);
        let stride = sin(g.phase - p.y * 4.1 + p.z * 3.2);
        q.x -= hem * g.height * (0.067 * g.moving + 0.021 * g.wet + flutter * 0.014);
        q.y += hem * g.height * (0.038 * g.moving + 0.026 * g.wet + 0.035 * g.airborne);
        q.z += hem * g.height * (0.017 * flutter + 0.029 * stride * g.moving);
    } else if tag == 11 || tag == 12 {
        let side = select(-1.0, 1.0, tag == 12);
        let weight = 1.0 - smoothstep(0.27, 0.45, p.y / max(0.1, g.height));
        q = mix(p, gait_leg(p, g, side, false), weight * 0.83);
    } else if tag == 13 {
        q = gait_sword(p, g);
        // A viewmodel breathes and moves in the camera basis independently
        // of world-root foot correction and body pitch.
        if u.custom[3].w > 0.5 { return q; }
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
        if g.mob > 0.5 && g.tier < 1.5 {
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
    // A defeated actor turns down around its feet and settles low. The
    // sword is transformed with the body, preserving the attached wrist.
    if g.dead > 0.0 {
        let fall = smoothstep(0.0, 1.0, g.dead);
        q = gait_rot_z(q, -1.32 * fall);
        q.y += 0.13 * g.height * fall;
    }
    return q;
}
