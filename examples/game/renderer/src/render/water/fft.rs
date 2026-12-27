//! WebGPU implementation of the four packed inverse FFTs. All data remains
//! resident after uploading the deterministic initial Fourier coefficients.
use super::*;
use distributed_game_world::water::spectral::{Spectrum, AREA, CASCADES, N};

pub(in crate::render) struct GpuOcean {
    modes: GpuBuffer,
    params: GpuBuffer,
    history: [GpuBuffer; 2],
    rows: compute::Kernel<1>,
    columns: compute::Kernel<1>,
    foam: compute::Kernel<2>,
    ping: usize,
}

impl GpuOcean {
    pub async fn new(gpu: &GpuApp, wave: &GpuBuffer, spectrum: &Spectrum) -> Result<Self, String> {
        let renderer = gpu.renderer();
        let allocate =
            |bytes, access| GpuBuffer::zeroed(renderer, bytes, access).map_err(|e| e.to_string());
        let modes = allocate((CELLS * 32) as u64, BufferAccess::Read)?;
        let params = allocate(32, BufferAccess::Uniform)?;
        let scratch = allocate((CELLS * 32) as u64, BufferAccess::ReadWrite)?;
        let history = [
            allocate((CELLS * 4) as u64, BufferAccess::ReadWrite)?,
            allocate((CELLS * 4) as u64, BufferAccess::ReadWrite)?,
        ];
        let common = include_str!("fft.wgsl");
        let rows_src = format!("{common}\n{}", include_str!("fft_rows.wgsl"));
        let columns_src = format!("{common}\n{}", include_str!("fft_columns.wgsl"));
        let groups = [N as u32, CASCADES as u32, 1];
        let (rows, columns, foam) = futures_util::try_join!(
            compute::Kernel::new(
                gpu,
                "Ocean rows",
                &rows_src,
                [[&params, &modes, &scratch]],
                groups
            ),
            compute::Kernel::new(
                gpu,
                "Ocean columns",
                &columns_src,
                [[&params, &scratch, wave]],
                groups
            ),
            compute::Kernel::new(
                gpu,
                "Ocean foam",
                include_str!("fft_foam.wgsl"),
                [
                    [&params, wave, &history[0], &history[1]],
                    [&params, wave, &history[1], &history[0]],
                ],
                [(AREA * CASCADES / 64) as u32, 1, 1],
            ),
        )?;
        let result = Self {
            modes,
            params,
            history,
            rows,
            columns,
            foam,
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
        compute::submit(gpu, "Ocean spectrum", |pass| {
            self.rows.run(pass, [0]);
            self.columns.run(pass, [0]);
            self.foam.run(pass, [self.ping]);
        });
        self.ping ^= 1;
        Ok(())
    }
}
