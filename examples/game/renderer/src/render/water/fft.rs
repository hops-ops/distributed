//! WebGPU implementation of the four packed inverse FFTs. All data remains
//! resident after uploading the deterministic initial Fourier coefficients.
use super::*;
use distributed_game_three::three_rs_wasm::compute::ComputeKernel;
use distributed_game_world::water::spectral::{Spectrum, AREA, CASCADES, N};

pub(in crate::render) struct GpuOcean {
    modes: GpuBuffer,
    params: GpuBuffer,
    history: [GpuBuffer; 2],
    rows: ComputeKernel,
    columns: ComputeKernel,
    foam: [ComputeKernel; 2],
    ping: usize,
}

fn readonly(buffer: &GpuBuffer) -> GpuBuffer {
    GpuBuffer {
        buffer: buffer.buffer.clone(),
        access: BufferAccess::Read,
    }
}

impl GpuOcean {
    pub async fn new(gpu: &GpuApp, wave: &GpuBuffer, spectrum: &Spectrum) -> Result<Self, String> {
        let renderer = gpu.renderer();
        let allocate =
            |bytes, access| GpuBuffer::zeroed(renderer, bytes, access).map_err(|e| e.to_string());
        let modes = allocate((CELLS * 32) as u64, BufferAccess::Read)?;
        let params = allocate(32, BufferAccess::Uniform)?;
        let scratch = allocate((CELLS * 32) as u64, BufferAccess::ReadWrite)?;
        let scratch_read = readonly(&scratch);
        let history = [
            allocate((CELLS * 4) as u64, BufferAccess::ReadWrite)?,
            allocate((CELLS * 4) as u64, BufferAccess::ReadWrite)?,
        ];
        let previous = [readonly(&history[0]), readonly(&history[1])];
        let common = include_str!("fft.wgsl");
        let rows_src = format!("{common}\n{}", include_str!("fft_rows.wgsl"));
        let columns_src = format!("{common}\n{}", include_str!("fft_columns.wgsl"));
        let rows = ComputeKernel::new(renderer, &rows_src, &[&params, &modes, &scratch])
            .await
            .map_err(|e| e.to_string())?;
        let columns = ComputeKernel::new(renderer, &columns_src, &[&params, &scratch_read, wave])
            .await
            .map_err(|e| e.to_string())?;
        let source = include_str!("fft_foam.wgsl");
        let first = ComputeKernel::new(
            renderer,
            source,
            &[&params, wave, &previous[0], &history[1]],
        )
        .await
        .map_err(|e| e.to_string())?;
        let second = ComputeKernel::new(
            renderer,
            source,
            &[&params, wave, &previous[1], &history[0]],
        )
        .await
        .map_err(|e| e.to_string())?;
        let result = Self {
            modes,
            params,
            history,
            rows,
            columns,
            foam: [first, second],
            ping: 0,
        };
        result.reseed(gpu, spectrum)?;
        Ok(result)
    }
    pub fn reseed(&self, gpu: &GpuApp, spectrum: &Spectrum) -> Result<(), String> {
        let mut bytes = Vec::with_capacity(CELLS * 32);
        for coeff in spectrum.coefficients() {
            for v in coeff {
                bytes.extend(v.to_le_bytes());
            }
        }
        self.modes
            .write(gpu.renderer(), 0, &bytes)
            .map_err(|e| e.to_string())?;
        let empty = vec![0; CELLS * 4];
        for history in &self.history {
            history
                .write(gpu.renderer(), 0, &empty)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn advance(
        &mut self,
        gpu: &GpuApp,
        time: f32,
        dt: f32,
        state: SeaState,
    ) -> Result<(), String> {
        let mut bytes = [0; 32];
        encode(&mut bytes, 0, [time, dt, state.chop, state.foam]);
        encode(
            &mut bytes,
            1,
            [state.swell, state.wind, state.foam_lifetime, 0.],
        );
        let renderer = gpu.renderer();
        self.params
            .write(renderer, 0, &bytes)
            .map_err(|e| e.to_string())?;
        self.rows
            .dispatch(renderer, [N as u32, CASCADES as u32, 1])
            .map_err(|e| e.to_string())?;
        self.columns
            .dispatch(renderer, [N as u32, CASCADES as u32, 1])
            .map_err(|e| e.to_string())?;
        self.foam[self.ping]
            .dispatch(renderer, [(AREA * CASCADES / 64) as u32, 1, 1])
            .map_err(|e| e.to_string())?;
        self.ping ^= 1;
        Ok(())
    }
}
