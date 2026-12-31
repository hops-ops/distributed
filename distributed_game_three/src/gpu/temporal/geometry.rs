//! Immutable vertex data for moving triangle meshes. The three-rs draw cache
//! is private. Only tracked object geometry is mirrored here, shared across
//! instances by weak identity so retired actors don't pin CPU assets.

use std::ops::Range;
use std::sync::{Arc, Weak};

use super::{error, GpuError};
use crate::temporal::packing;
use three_rs_wasm::geometry::{BufferGeometry, DrawRange};
use wgpu::util::DeviceExt;

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    joints: [u16; 4],
    weights: [f32; 4],
}

pub(super) fn layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Uint16x4, 4 => Float32x4
    ];
    wgpu::VertexBufferLayout {
        array_stride: size_of::<Vertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &ATTRS,
    }
}

pub(super) struct Geometry {
    pub source: Weak<BufferGeometry>,
    vertices: wgpu::Buffer,
    indices: Option<(wgpu::Buffer, wgpu::IndexFormat)>,
    pub morphs: u32,
    pub stride: u32,
    pub deltas: Option<wgpu::BindGroup>,
    pub bytes: u64,
}

/// Bind one shared zero row for all meshes without morph targets.
pub(super) fn morph_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    deltas: &[u32],
) -> wgpu::BindGroup {
    let storage = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Motion morph deltas"),
        contents: bytemuck::cast_slice(deltas),
        usage: wgpu::BufferUsages::STORAGE,
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Motion geometry"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: storage.as_entire_binding(),
        }],
    })
}

impl Geometry {
    pub fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        geometry: &Arc<BufferGeometry>,
    ) -> Result<Self, GpuError> {
        let positions = geometry
            .get_attribute("position")
            .ok_or_else(|| GpuError("Missing moving mesh positions".into()))?;
        let mut vertices = Vec::with_capacity(geometry.vertex_count());
        let normals = geometry.get_attribute("normal");
        let uv = geometry.get_attribute("uv");
        let joints = geometry.get_attribute("skinIndex");
        let weights = geometry.get_attribute("skinWeight");
        for i in 0..geometry.vertex_count() {
            let mut vertex = Vertex {
                position: positions.vector3(i).map_err(error)?.as_vec3().to_array(),
                normal: [0., 0., 1.],
                uv: [0.; 2],
                joints: [0; 4],
                weights: [0.; 4],
            };
            if let Some(n) = normals {
                vertex.normal = n.vector3(i).map_err(error)?.as_vec3().to_array();
            }
            if let Some(uv) = uv {
                for (k, item) in vertex.uv.iter_mut().enumerate() {
                    *item = uv.get_component(i, k).map_err(error)? as f32;
                }
            }
            if let (Some(joints), Some(weights)) = (joints, weights) {
                for k in 0..4 {
                    vertex.joints[k] = joints.get_component(i, k).map_err(error)? as u16;
                    vertex.weights[k] = weights.get_component(i, k).map_err(error)? as f32;
                }
            }
            vertices.push(vertex);
        }
        let morphs = geometry
            .morph_attributes
            .get("position")
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut values = Vec::with_capacity(vertices.len() * morphs.len());
        if !morphs.is_empty() {
            for i in 0..vertices.len() {
                for morph in morphs {
                    let mut delta = morph.vector3(i).map_err(error)?;
                    if !geometry.morph_targets_relative {
                        delta -= positions.vector3(i).map_err(error)?;
                    }
                    values.push(delta.as_vec3().to_array().map(f32::to_bits));
                }
            }
        }
        let table = packing::pack(&values, morphs.len());
        let upload = |label, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let vertices = upload(
            "Motion vertices",
            bytemuck::cast_slice(&vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let indices = geometry.get_index().map(|indices| {
            let compact = packing::narrow_indices(indices);
            let (contents, format) = match &compact {
                Some(small) => (bytemuck::cast_slice(small), wgpu::IndexFormat::Uint16),
                None => (bytemuck::cast_slice(indices), wgpu::IndexFormat::Uint32),
            };
            (
                upload("Motion indices", contents, wgpu::BufferUsages::INDEX),
                format,
            )
        });
        let bytes = vertices.size()
            + indices.as_ref().map_or(0, |(buffer, _)| buffer.size())
            + size_of_val(&table.words[..]) as u64;
        Ok(Self {
            source: Arc::downgrade(geometry),
            vertices,
            indices,
            morphs: morphs.len() as u32,
            stride: table.stride,
            deltas: (!table.words.is_empty()).then(|| morph_group(device, layout, &table.words)),
            bytes,
        })
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, range: Range<u32>, instances: Range<u32>) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        if let Some((indices, format)) = &self.indices {
            pass.set_index_buffer(indices.slice(..), *format);
            pass.draw_indexed(range, 0, instances);
        } else {
            pass.draw(range, instances);
        }
    }
}

/// Intersect the shared geometry's range with the current node's range.
pub(super) fn range(geometry: &BufferGeometry, node: Option<DrawRange>) -> Range<u32> {
    let mut start = 0;
    let mut end = geometry.draw_count();
    for range in [geometry.draw_range, node.unwrap_or_default()] {
        start = start.max(range.start);
        if let Some(count) = range.count {
            end = end.min(range.start.saturating_add(count));
        }
    }
    start as u32..end as u32
}
