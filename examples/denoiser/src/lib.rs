//! Browser demo: noisy 1-spp input, denoised output, many-ray reference.

pub mod camera;
pub mod gpu;
pub mod parity;

#[cfg(target_arch = "wasm32")]
mod web {
    use std::cell::RefCell;
    use std::rc::Rc;

    use wasm_bindgen::prelude::*;
    use wasm_bindgen::JsCast;
    use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, ImageData};

    use crate::gpu::{request_adapter, DemoGpu, Signal};

    /// Mounted demo.
    #[wasm_bindgen]
    pub struct DemoApp {
        gpu: DemoGpu,
        noisy: CanvasRenderingContext2d,
        denoised: CanvasRenderingContext2d,
        reference: CanvasRenderingContext2d,
        paused: bool,
        spp: u32,
    }

    #[wasm_bindgen]
    impl DemoApp {
        /// Open WebGPU and build the three panels.
        pub async fn mount(
            noisy: HtmlCanvasElement,
            denoised: HtmlCanvasElement,
            reference: HtmlCanvasElement,
            signal: String,
            width: u32,
            height: u32,
        ) -> Result<DemoApp, JsValue> {
            console_error_panic_hook::set_once();
            let signal = parse_signal(&signal)?;
            let (_instance, adapter) =
                request_adapter().await.map_err(|e| JsValue::from_str(&e))?;
            let gpu = DemoGpu::new(adapter, width, height, signal)
                .await
                .map_err(|e| JsValue::from_str(&e))?;
            let ctx = |canvas: HtmlCanvasElement| -> Result<CanvasRenderingContext2d, JsValue> {
                canvas.set_width(width);
                canvas.set_height(height);
                canvas
                    .get_context("2d")?
                    .ok_or_else(|| JsValue::from_str("2d context"))?
                    .dyn_into()
                    .map_err(|_| JsValue::from_str("2d context type"))
            };
            Ok(Self {
                noisy: ctx(noisy)?,
                denoised: ctx(denoised)?,
                reference: ctx(reference)?,
                gpu,
                paused: false,
                spp: 16,
            })
        }

        /// Adapter name, backend and whether it is software.
        #[wasm_bindgen(js_name = adapterLabel)]
        pub fn adapter_label(&self) -> String {
            let a = &self.gpu.adapter;
            let kind = if a.software {
                "software rasterizer — not a real GPU measurement"
            } else {
                "hardware GPU"
            };
            format!("{} · {} · {} · {}", a.name, a.backend, a.device_type, kind)
        }

        /// Pause or resume the camera and the moving sphere.
        pub fn set_paused(&mut self, paused: bool) {
            self.paused = paused;
        }

        /// Drop history.
        pub fn reset(&mut self) {
            self.gpu.reset();
        }

        /// Advance one frame and present.
        pub async fn frame(&mut self) -> Result<String, JsValue> {
            if !self.paused {
                self.gpu
                    .step(self.spp, true)
                    .await
                    .map_err(|e| JsValue::from_str(&e))?;
            }
            let (w, h) = self.gpu.size();
            // Read back after the step. A wgpu canvas surface made the next
            // buffer map fail in Chrome, so the panels are drawn with 2D.
            blit(
                &self.noisy,
                &self
                    .gpu
                    .panel_rgba(0)
                    .await
                    .map_err(|e| JsValue::from_str(&e))?,
                w,
                h,
            )?;
            blit(
                &self.denoised,
                &self
                    .gpu
                    .panel_rgba(1)
                    .await
                    .map_err(|e| JsValue::from_str(&e))?,
                w,
                h,
            )?;
            blit(
                &self.reference,
                &self
                    .gpu
                    .panel_rgba(2)
                    .await
                    .map_err(|e| JsValue::from_str(&e))?,
                w,
                h,
            )?;
            let s = self.gpu.score();
            let ms = self
                .gpu
                .denoise_ms()
                .map(|v| format!("{v:.2} ms"))
                .unwrap_or_else(|| "timestamps unavailable".into());
            Ok(format!(
                "noisy {:.2} dB · denoised {:.2} dB · flicker noisy {:.4} / denoised {:.4} · denoise {}",
                s.noisy_psnr, s.denoised_psnr, s.noisy_flicker, s.denoised_flicker, ms
            ))
        }

        /// Run `frames` scored steps and return JSON for automated checks.
        pub async fn evaluate(&mut self, frames: u32, spp: u32) -> Result<String, JsValue> {
            self.gpu.reset();
            let mut den_psnr = 0.0;
            let mut noisy_psnr = 0.0;
            let mut den_flicker = 0.0;
            let mut noisy_flicker = 0.0;
            let mut timed = 0.0;
            let mut timed_n = 0u32;
            let start = 8.min(frames.saturating_sub(1));
            for i in 0..frames {
                self.gpu
                    .step(spp, true)
                    .await
                    .map_err(|e| JsValue::from_str(&e))?;
                if i >= start {
                    let s = self.gpu.score();
                    den_psnr += s.denoised_psnr;
                    noisy_psnr += s.noisy_psnr;
                    den_flicker += s.denoised_flicker;
                    noisy_flicker += s.noisy_flicker;
                    if let Some(ms) = self.gpu.denoise_ms() {
                        timed += ms;
                        timed_n += 1;
                    }
                }
            }
            let n = (frames - start).max(1) as f32;
            let a = &self.gpu.adapter;
            Ok(format!(
                "{{\"adapter\":\"{}\",\"backend\":\"{}\",\"deviceType\":\"{}\",\"software\":{},\"width\":{},\"height\":{},\"frames\":{},\"noisyPsnr\":{:.3},\"denoisedPsnr\":{:.3},\"noisyFlicker\":{:.5},\"denoisedFlicker\":{:.5},\"denoiseMs\":{}}}",
                a.name,
                a.backend,
                a.device_type,
                a.software,
                self.gpu.size().0,
                self.gpu.size().1,
                frames,
                noisy_psnr / n,
                den_psnr / n,
                noisy_flicker / n,
                den_flicker / n,
                if timed_n > 0 {
                    format!("{:.3}", timed / f64::from(timed_n))
                } else {
                    "null".into()
                }
            ))
        }
    }

    fn blit(
        ctx: &CanvasRenderingContext2d,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Result<(), JsValue> {
        let data = ImageData::new_with_u8_clamped_array_and_sh(
            wasm_bindgen::Clamped(rgba),
            width,
            height,
        )?;
        ctx.put_image_data(&data, 0.0, 0.0)
    }

    fn parse_signal(s: &str) -> Result<Signal, JsValue> {
        match s {
            "reflections" => Ok(Signal::Reflections),
            _ => Ok(Signal::Shadows),
        }
    }

    /// Keep the animation loop alive.
    #[wasm_bindgen]
    #[allow(clippy::await_holding_refcell_ref)]
    pub fn start_loop(app: DemoApp, status_id: String) {
        let app = Rc::new(RefCell::new(app));
        let f = Rc::new(RefCell::new(None::<Closure<dyn FnMut()>>));
        let g = f.clone();
        let app2 = app.clone();
        *g.borrow_mut() = Some(Closure::wrap(Box::new(move || {
            let app3 = app2.clone();
            let status = status_id.clone();
            let f2 = f.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let stepped = app3.borrow_mut().frame().await;
                if let Ok(text) = stepped {
                    if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
                        if let Some(el) = doc.get_element_by_id(&status) {
                            el.set_text_content(Some(&text));
                        }
                    }
                }
                request_animation_frame(f2.borrow().as_ref().unwrap());
            });
        }) as Box<dyn FnMut()>));
        request_animation_frame(g.borrow().as_ref().unwrap());
        std::mem::forget(app);
    }

    fn request_animation_frame(f: &Closure<dyn FnMut()>) {
        web_sys::window()
            .unwrap()
            .request_animation_frame(f.as_ref().unchecked_ref())
            .unwrap();
    }

    fn camera_from(view: &[f32], proj: &[f32]) -> distributed_game_denoiser::FrameCamera {
        let mut v = [0.0; 16];
        let mut p = [0.0; 16];
        v.copy_from_slice(&view[..16]);
        p.copy_from_slice(&proj[..16]);
        distributed_game_denoiser::FrameCamera {
            view: v,
            projection: p,
            prev_view: v,
            prev_projection: p,
            near: 0.1,
            far: 100.0,
            position: Some(distributed_game_denoiser::eye_from_view(&v)),
            reversed_depth: false,
        }
    }

    /// Rust shadow output for the TypeScript parity check. Returns RGBA f32.
    #[wasm_bindgen]
    #[allow(clippy::too_many_arguments)]
    pub async fn rust_shadow_parity(
        width: u32,
        height: u32,
        visibility: Vec<f32>,
        depth: Vec<f32>,
        normal: Vec<f32>,
        motion: Vec<f32>,
        view: Vec<f32>,
        proj: Vec<f32>,
        frames: u32,
    ) -> Result<Vec<f32>, JsValue> {
        let (_instance, adapter) = crate::gpu::request_adapter()
            .await
            .map_err(|e| JsValue::from_str(&e))?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("parity"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            })
            .await
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let frame = crate::parity::ShadowFrame {
            visibility,
            depth,
            normal,
            motion,
        };
        let seq = vec![frame; frames.max(1) as usize];
        crate::parity::shadow_frames(
            &device,
            &queue,
            width,
            height,
            &seq,
            camera_from(&view, &proj),
        )
        .await
        .map_err(|e| JsValue::from_str(&e))
    }

    /// Rust reflection output for the TypeScript parity check. Returns RGBA f32.
    #[wasm_bindgen]
    #[allow(clippy::too_many_arguments)]
    pub async fn rust_reflection_parity(
        width: u32,
        height: u32,
        radiance: Vec<f32>,
        hit: Vec<f32>,
        depth: Vec<f32>,
        normal: Vec<f32>,
        motion: Vec<f32>,
        rough: Vec<f32>,
        view: Vec<f32>,
        proj: Vec<f32>,
        frames: u32,
    ) -> Result<Vec<f32>, JsValue> {
        let (_instance, adapter) = crate::gpu::request_adapter()
            .await
            .map_err(|e| JsValue::from_str(&e))?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("parity"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            })
            .await
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let frame = crate::parity::ReflectionFrame {
            radiance,
            hit,
            depth,
            normal,
            motion,
            rough,
        };
        let seq = vec![frame; frames.max(1) as usize];
        crate::parity::reflection_frames(
            &device,
            &queue,
            width,
            height,
            &seq,
            camera_from(&view, &proj),
        )
        .await
        .map_err(|e| JsValue::from_str(&e))
    }
}

#[cfg(target_arch = "wasm32")]
pub use web::*;
