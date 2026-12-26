// Horizontal/vertical inverse transform. Each workgroup owns 32 Fourier
// entries, packed as four pairs of independent real fields. All butterfly
// stages stay in workgroup memory; no global ping-pong pass per stage.
struct Fourier { a:vec4<f32>, b:vec4<f32> };
struct Mode { amplitudes:vec4<f32>, wave:vec4<f32> };
struct SeaParameters { clock:vec4<f32>, forcing:vec4<f32> };
@group(0) @binding(0) var<uniform> params:SeaParameters;
const FFT_TAU:f32=6.28318530718;
const FFT_PERIODS=array<f32,4>(80.,20.,5.,1.25);
var<workgroup> fft_tile:array<Fourier,32>;
fn cmul(a:vec2<f32>,b:vec2<f32>)->vec2<f32>{return vec2(a.x*b.x-a.y*b.y,a.x*b.y+a.y*b.x);}
fn pack(a:vec2<f32>,b:vec2<f32>)->vec2<f32>{return vec2(a.x-b.y,a.y+b.x);}
fn phase(a:f32)->vec2<f32>{return vec2(cos(a),sin(a));}
fn fft_signed(i:u32)->f32{return select(f32(i)-32.,f32(i),i<16u);}
fn fft_reverse(i:u32)->u32{return reverseBits(i)>>27u;}
fn fft_in_place(lane:u32){
    workgroupBarrier();
    for(var span=2u;span<=32u;span*=2u){
        let half=span/2u;
        if lane<16u {
            let j=lane%half;let base=(lane/half)*span+j;
            let l=fft_tile[base];let h=fft_tile[base+half];
            let w=phase(FFT_TAU*f32(j)/f32(span));
            let a=vec4(cmul(h.a.xy,w),cmul(h.a.zw,w));
            let b=vec4(cmul(h.b.xy,w),cmul(h.b.zw,w));
            fft_tile[base]=Fourier(l.a+a,l.b+b);
            fft_tile[base+half]=Fourier(l.a-a,l.b-b);
        }
        workgroupBarrier();
    }
}
