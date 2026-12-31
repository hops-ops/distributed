//! Native 1080p benchmark. On a MacBook this uses Metal. Software adapters
//! are reported as software and must not be quoted as GPU performance.

#[cfg(not(target_arch = "wasm32"))]
use denoiser_demo::gpu::{request_adapter, DemoGpu, Signal};

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    pollster::block_on(run());
}

// Cargo checks all demo targets on wasm. The browser entry point is the library.
#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
async fn run() {
    let args: Vec<String> = std::env::args().collect();
    let signal = if args.iter().any(|a| a == "--reflections") {
        Signal::Reflections
    } else {
        Signal::Shadows
    };
    let width = 1920;
    let height = 1080;
    let frames = 60u32;
    let (_instance, adapter) = request_adapter().await.unwrap_or_else(|e| {
        eprintln!("no adapter: {e}");
        std::process::exit(2);
    });
    let mut gpu = DemoGpu::new(adapter, width, height, signal)
        .await
        .unwrap_or_else(|e| {
            eprintln!("device: {e}");
            std::process::exit(2);
        });
    println!(
        "adapter: {} ({}, {}){}",
        gpu.adapter.name,
        gpu.adapter.backend,
        gpu.adapter.device_type,
        if gpu.adapter.software {
            " [software — not a real GPU measurement]"
        } else {
            ""
        }
    );
    let mut times = Vec::new();
    for i in 0..frames {
        // Flicker needs the previous residual. Score the last two frames.
        pollster::block_on(gpu.step(16, i + 2 >= frames)).expect("step");
        if i >= 8 {
            if let Some(ms) = gpu.denoise_ms() {
                times.push(ms);
            }
        }
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if times.is_empty() {
        println!("GPU timestamps unavailable on this adapter");
    } else {
        let median = times[times.len() / 2];
        println!(
            "{} {}x{} median denoise {:.3} ms over {} frames",
            if signal == Signal::Shadows {
                "shadows"
            } else {
                "reflections"
            },
            width,
            height,
            median,
            times.len()
        );
    }
    let s = gpu.score();
    println!(
        "last frame PSNR noisy {:.2} dB, denoised {:.2} dB, flicker {:.5} / {:.5}",
        s.noisy_psnr, s.denoised_psnr, s.noisy_flicker, s.denoised_flicker
    );
}
