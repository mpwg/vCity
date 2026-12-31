// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::view::Camera;
use vcity_scenery::{Kind, Part};
use wgpu::*;
pub fn instance() -> wgpu::Instance {
    wgpu::Instance::new(InstanceDescriptor {
        backends: Backends::METAL,
        ..InstanceDescriptor::new_without_display_handle()
    })
}
use crate::geometry::{Instance as Object, KINDS, mesh};
use glam::{Vec2, Vec3};
use std::ops::Range;
use util::{BufferInitDescriptor, DeviceExt};

const DEPTH: TextureFormat = TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
const SHADOW_SIZE: u32 = 3072;

fn attachment(d: &Device, format: TextureFormat, size: Extent3d, shadow: bool) -> TextureView {
    let mut usage = TextureUsages::RENDER_ATTACHMENT;
    if shadow {
        usage |= TextureUsages::TEXTURE_BINDING;
    }
    d.create_texture(&TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: if shadow { 1 } else { SAMPLES },
        dimension: TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
    .create_view(&Default::default())
}
fn pipeline(d: &Device, format: TextureFormat, shadow: bool) -> RenderPipeline {
    let module = d.create_shader_module(include_wgsl!("city.wgsl"));
    let buffers = [
        Some(VertexBufferLayout {
            array_stride: std::mem::size_of::<crate::geometry::Vertex>() as u64,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![0 => Float32x3, 1 => Float32x3],
        }),
        Some(VertexBufferLayout {
            array_stride: std::mem::size_of::<Object>() as u64,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![2 => Float32x3, 3 => Float32x3, 4 => Float32x2, 5 => Unorm8x4],
        }),
    ];
    d.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(if shadow { "Sun" } else { "City" }),
        layout: None,
        vertex: VertexState {
            module: &module,
            entry_point: Some(if shadow { "shadow" } else { "vs" }),
            compilation_options: Default::default(),
            buffers: &buffers,
        },
        primitive: PrimitiveState {
            cull_mode: Some(Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: MultisampleState {
            count: if shadow { 1 } else { SAMPLES },
            ..Default::default()
        },
        fragment: (!shadow).then_some(FragmentState {
            module: &module,
            entry_point: Some("fs"),
            targets: &[Some(format.into())],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}
struct Batch {
    buffer: Buffer,
    groups: Vec<(Kind, Range<u32>)>,
}
impl Batch {
    fn grouped(parts: &[Part]) -> (Vec<Object>, Vec<(Kind, Range<u32>)>) {
        let mut data = Vec::with_capacity(parts.len());
        let mut groups = Vec::new();
        for kind in KINDS {
            let start = data.len() as u32;
            data.extend(parts.iter().filter(|p| p.kind == kind).map(Object::from));
            let end = data.len() as u32;
            if end > start {
                groups.push((kind, start..end));
            }
        }
        (data, groups)
    }
    fn new(device: &Device, parts: &[Part]) -> Self {
        let (data, groups) = Self::grouped(parts);
        let buffer = device.create_buffer(&BufferDescriptor {
            label: Some("Mesh instances"),
            size: (data.capacity().max(1).next_power_of_two() * std::mem::size_of::<Object>())
                as u64,
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
            mapped_at_creation: true,
        });
        buffer
            .slice(..)
            .get_mapped_range_mut()
            .unwrap()
            .slice(..std::mem::size_of_val(data.as_slice()))
            .copy_from_slice(bytemuck::cast_slice(&data));
        buffer.unmap();
        Self { buffer, groups }
    }
    fn update(&mut self, d: &Device, q: &Queue, parts: &[Part]) {
        if self.buffer.size() < std::mem::size_of::<Object>() as u64 * parts.len() as u64 {
            *self = Self::new(d, parts);
        } else {
            let (data, groups) = Self::grouped(parts);
            self.groups = groups;
            if !data.is_empty() {
                q.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&data));
            }
        }
    }
}
pub struct Renderer {
    city: RenderPipeline,
    shadow: RenderPipeline,
    light: TextureView,
    uniforms: Buffer,
    scene_group: BindGroup,
    sun_group: BindGroup,
    targets: Option<(Extent3d, TextureView, TextureView)>,
    meshes: Vec<(Kind, Buffer, u32)>,
    buildings: Batch,
    moving: Batch,
}
impl Renderer {
    pub fn new(d: &Device, format: TextureFormat, static_scene: &[Part]) -> Self {
        let city = pipeline(d, format, false);
        let shadow = pipeline(d, format, true);
        let light = attachment(
            d,
            DEPTH,
            Extent3d {
                width: SHADOW_SIZE,
                height: SHADOW_SIZE,
                depth_or_array_layers: 1,
            },
            true,
        );
        let uniforms = d.create_buffer(&BufferDescriptor {
            label: Some("Camera and sun"),
            size: 144,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = d.create_sampler(&SamplerDescriptor {
            compare: Some(CompareFunction::LessEqual),
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            ..Default::default()
        });
        let bindings = [
            BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            },
            BindGroupEntry {
                binding: 1,
                resource: BindingResource::TextureView(&light),
            },
            BindGroupEntry {
                binding: 2,
                resource: BindingResource::Sampler(&sampler),
            },
        ];
        let make = |pipe: &RenderPipeline, count| {
            d.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &pipe.get_bind_group_layout(0),
                entries: &bindings[..count],
            })
        };
        let scene_group = make(&city, 3);
        let sun_group = make(&shadow, 1);
        let meshes = KINDS
            .into_iter()
            .map(|kind| {
                let vertices = mesh(kind);
                let buf = d.create_buffer_init(&BufferInitDescriptor {
                    label: Some("Unit mesh"),
                    contents: bytemuck::cast_slice(&vertices),
                    usage: BufferUsages::VERTEX,
                });
                (kind, buf, vertices.len() as u32)
            })
            .collect();
        Self {
            city,
            shadow,
            light,
            uniforms,
            scene_group,
            sun_group,
            targets: None,
            meshes,
            buildings: Batch::new(d, static_scene),
            moving: Batch::new(d, &[]),
        }
    }
    pub fn draw(
        &mut self,
        d: &Device,
        q: &Queue,
        encoder: &mut CommandEncoder,
        out: &TextureView,
        camera: &Camera,
        moving: &[Part],
    ) {
        let size = out.texture().size();
        if self.targets.as_ref().is_none_or(|t| t.0 != size) {
            self.targets = Some((
                size,
                attachment(d, out.texture().format(), size, false),
                attachment(d, DEPTH, size, false),
            ));
        }
        let (_, color, depth) = self.targets.as_ref().unwrap();
        let sun = Vec3::from(camera.sun).normalize();
        let focus = Vec3::from(camera.target);
        let r = camera.shadow_span / 2.;
        let shadow_matrix = glam::camera::rh::proj::directx::orthographic(-r, r, -r, r, 0., 4. * r)
            * glam::camera::rh::view::look_at_mat4(focus + sun * r * 2., focus, Vec3::Y);
        let mut uniform = [0f32; 36];
        uniform[..16].copy_from_slice(
            &camera
                .matrix(Vec2::new(size.width as f32, size.height as f32))
                .to_cols_array(),
        );
        uniform[16..32].copy_from_slice(&shadow_matrix.to_cols_array());
        uniform[32..35].copy_from_slice(&sun.to_array());
        q.write_buffer(&self.uniforms, 0, bytemuck::cast_slice(&uniform));
        self.moving.update(d, q, moving);
        let colors = [Some(RenderPassColorAttachment {
            view: color,
            depth_slice: None,
            resolve_target: Some(out),
            ops: Operations {
                load: LoadOp::Clear(Color {
                    r: 0.62,
                    g: 0.74,
                    b: 0.79,
                    a: 1.,
                }),
                store: StoreOp::Discard,
            },
        })];
        for shadow in [true, false] {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                color_attachments: if shadow { &[] } else { &colors },
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: if shadow { &self.light } else { depth },
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(1.),
                        store: if shadow {
                            StoreOp::Store
                        } else {
                            StoreOp::Discard
                        },
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(if shadow { &self.shadow } else { &self.city });
            pass.set_bind_group(
                0,
                if shadow {
                    &self.sun_group
                } else {
                    &self.scene_group
                },
                &[],
            );
            for batch in [&self.buildings, &self.moving] {
                pass.set_vertex_buffer(1, batch.buffer.slice(..));
                for (kind, range) in &batch.groups {
                    let (_, mesh, n) = self.meshes.iter().find(|m| m.0 == *kind).unwrap();
                    pass.set_vertex_buffer(0, mesh.slice(..));
                    pass.draw(0..*n, range.clone());
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metal_draws_a_lit_object_on_the_road() {
        let view = crate::view::View::parse(include_str!("../assets/bridge.json")).unwrap();
        let adapter =
            pollster::block_on(instance().request_adapter(&RequestAdapterOptions::default()))
                .unwrap();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&DeviceDescriptor::default())).unwrap();
        let format = TextureFormat::Bgra8UnormSrgb;
        let size = Extent3d {
            width: 128,
            height: 128,
            depth_or_array_layers: 1,
        };
        let target = device.create_texture(&TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            texture_binding_view_dimension: None,
            view_formats: &[],
        });
        let mut renderer = Renderer::new(&device, format, &[]);
        let mut enc = device.create_command_encoder(&Default::default());
        let mark = Part {
            kind: Kind::Box,
            center: view.camera.target,
            size: [view.road.north_south_width; 3],
            yaw: 0.,
            color: 0xff2000,
        };
        renderer.draw(
            &device,
            &queue,
            &mut enc,
            &target.create_view(&Default::default()),
            &view.camera,
            &[mark],
        );
        let buf = device.create_buffer(&BufferDescriptor {
            label: None,
            size: 65536,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        enc.copy_texture_to_buffer(
            target.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buf,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(512),
                    rows_per_image: None,
                },
            },
            size,
        );
        queue.submit([enc.finish()]);
        buf.slice(..).map_async(MapMode::Read, |r| r.unwrap());
        device.poll(PollType::wait_indefinitely()).unwrap();
        let pixels = buf.slice(..).get_mapped_range().unwrap();
        let i = 64 * 512 + 64 * 4;
        assert!(
            pixels[i + 2] > 120 && pixels[i] < 40,
            "central pixel {:?}",
            &pixels[i..i + 4]
        );
    }
}
