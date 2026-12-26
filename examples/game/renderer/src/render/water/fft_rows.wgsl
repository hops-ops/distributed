@group(0) @binding(1) var<storage,read> modes:array<Mode>;
@group(0) @binding(2) var<storage,read_write> rows:array<Fourier>;
fn travelling(m:Mode)->vec2<f32>{
    let amplitude=m.amplitudes.xy*params.forcing.x+m.amplitudes.zw*params.forcing.y;
    let time=params.clock.x-floor(params.clock.x/300.)*300.;
    return cmul(amplitude,phase(-m.wave.z*time));
}
@compute @workgroup_size(32) fn main(@builtin(local_invocation_id) local:vec3<u32>,@builtin(workgroup_id) group:vec3<u32>){
    let lane=local.x;let x=fft_reverse(lane);let z=group.x;let band=group.y;
    let i=band*1024u+z*32u+x;
    let j=band*1024u+((32u-z)%32u)*32u+(32u-x)%32u;
    let counter=travelling(modes[j]);
    let h=travelling(modes[i])+vec2(counter.x,-counter.y);
    let ih=vec2(-h.y,h.x);
    let k=vec2(fft_signed(x),fft_signed(z))*FFT_TAU/FFT_PERIODS[band];
    let inv=select(0.,1./max(0.000001,length(k)),length(k)>0.);
    fft_tile[lane]=Fourier(vec4(pack(h,ih*k.x*inv),pack(ih*k.y*inv,-h*k.x*k.y*inv)),
        vec4(pack(ih*k.x,ih*k.y),pack(-h*k.x*k.x*inv,-h*k.y*k.y*inv)));
    fft_in_place(lane);
    rows[band*1024u+z*32u+lane]=fft_tile[lane];
}
