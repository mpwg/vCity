// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::geometry::{Instance as Object, KINDS, mesh};
use crate::view::Camera;
use glam::{Vec2, Vec3};
use std::ops::Range;
use util::{BufferInitDescriptor, DeviceExt};
use vcity_scenery::{Kind, Part};
use wgpu::*;

pub fn instance() -> wgpu::Instance {
    wgpu::Instance::new(InstanceDescriptor {
        #[cfg(target_os = "android")]
        backends: Backends::VULKAN,
        #[cfg(not(target_os = "android"))]
        backends: Backends::METAL,
        ..InstanceDescriptor::new_without_display_handle()
    })
}
const DEPTH: TextureFormat = TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
const SHADOW_SIZE: u32 = 3072;

#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Shadow,
    City,
    Tablet,
}
impl Pass {
    fn samples(self) -> u32 {
        if self == Self::City { SAMPLES } else { 1 }
    }

    fn depth(self) -> TextureFormat {
        if self == Self::Tablet {
            TextureFormat::Depth24Plus
        } else {
            DEPTH
        }
    }
}

fn attachment(d: &Device, format: TextureFormat, size: Extent3d, pass: Pass) -> TextureView {
    let mut usage = TextureUsages::RENDER_ATTACHMENT;
    if pass == Pass::Shadow {
        usage |= TextureUsages::TEXTURE_BINDING;
    }
    d.create_texture(&TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: pass.samples(),
        dimension: TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
    .create_view(&Default::default())
}
fn pipeline(
    d: &Device,
    module: &ShaderModule,
    format: TextureFormat,
    pass: Pass,
) -> RenderPipeline {
    let (label, vertex, fragment) = match pass {
        Pass::Shadow => ("Sun", "shadow", None),
        Pass::City => ("City", "vs", Some("fs")),
        Pass::Tablet => ("Tablet", "tablet_vs", Some("tablet_fs")),
    };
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
    let targets = [Some(format.into())];
    d.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(label),
        layout: None,
        vertex: VertexState {
            module,
            entry_point: Some(vertex),
            compilation_options: PipelineCompilationOptions {
                constants: &[("srgb_target", f64::from(format.has_srgb_suffix()))],
                ..Default::default()
            },
            buffers: &buffers,
        },
        primitive: PrimitiveState {
            cull_mode: Some(Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(DepthStencilState {
            format: pass.depth(),
            depth_write_enabled: Some(true),
            depth_compare: Some(CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: MultisampleState {
            count: pass.samples(),
            ..Default::default()
        },
        fragment: fragment.map(|name| FragmentState {
            module,
            entry_point: Some(name),
            targets: &targets,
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
struct Shadows {
    pipeline: RenderPipeline,
    light: TextureView,
    group: BindGroup,
}

struct Targets {
    msaa: Option<TextureView>,
    depth: TextureView,
}

pub struct Renderer {
    city: RenderPipeline,
    shadows: Option<Shadows>,
    uniforms: Buffer,
    scene_group: BindGroup,
    targets: Option<Targets>,
    meshes: Vec<(Kind, Buffer, u32)>,
    buildings: Batch,
    moving: Batch,
}
impl Renderer {
    pub fn new(d: &Device, format: TextureFormat, static_scene: &[Part]) -> Self {
        let module = d.create_shader_module(include_wgsl!("city.wgsl"));
        let uniforms = d.create_buffer(&BufferDescriptor {
            label: Some("Camera and sun"),
            size: 144,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera = BindGroupEntry {
            binding: 0,
            resource: uniforms.as_entire_binding(),
        };
        let make = |pipe: &RenderPipeline, entries: &[BindGroupEntry]| {
            d.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &pipe.get_bind_group_layout(0),
                entries,
            })
        };
        // Keep the native surface (and the HUD) sharp without a second city pass on tablets.
        let (city, scene_group, shadows) =
            if cfg!(target_os = "android") || d.limits().max_texture_dimension_2d < SHADOW_SIZE {
                let city = pipeline(d, &module, format, Pass::Tablet);
                let group = make(&city, &[camera]);
                (city, group, None)
            } else {
                let city = pipeline(d, &module, format, Pass::City);
                let shadow = pipeline(d, &module, format, Pass::Shadow);
                let light = attachment(
                    d,
                    DEPTH,
                    Extent3d {
                        width: SHADOW_SIZE,
                        height: SHADOW_SIZE,
                        depth_or_array_layers: 1,
                    },
                    Pass::Shadow,
                );
                let sampler = d.create_sampler(&SamplerDescriptor {
                    compare: Some(CompareFunction::LessEqual),
                    min_filter: FilterMode::Linear,
                    mag_filter: FilterMode::Linear,
                    ..Default::default()
                });
                let bindings = [
                    camera,
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::TextureView(&light),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: BindingResource::Sampler(&sampler),
                    },
                ];
                let scene_group = make(&city, &bindings);
                let group = make(&shadow, &bindings[..1]);
                (
                    city,
                    scene_group,
                    Some(Shadows {
                        pipeline: shadow,
                        light,
                        group,
                    }),
                )
            };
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
            shadows,
            uniforms,
            scene_group,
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
        if self
            .targets
            .as_ref()
            .is_none_or(|t| t.depth.texture().size() != size)
        {
            let pass = if self.shadows.is_some() {
                Pass::City
            } else {
                Pass::Tablet
            };
            self.targets = Some(Targets {
                msaa: (pass.samples() > 1)
                    .then(|| attachment(d, out.texture().format(), size, pass)),
                depth: attachment(d, pass.depth(), size, pass),
            });
        }
        let Targets { msaa, depth } = self.targets.as_ref().unwrap();
        let sun = Vec3::from(camera.sun).normalize();
        let mut uniform = [0f32; 36];
        uniform[..16].copy_from_slice(
            &camera
                .matrix(Vec2::new(size.width as f32, size.height as f32))
                .to_cols_array(),
        );
        if self.shadows.is_some() {
            let focus = Vec3::from(camera.target);
            let r = camera.shadow_span / 2.;
            let shadow_matrix =
                glam::camera::rh::proj::directx::orthographic(-r, r, -r, r, 0., 4. * r)
                    * glam::camera::rh::view::look_at_mat4(focus + sun * r * 2., focus, Vec3::Y);
            uniform[16..32].copy_from_slice(&shadow_matrix.to_cols_array());
        }
        uniform[32..35].copy_from_slice(&sun.to_array());
        q.write_buffer(&self.uniforms, 0, bytemuck::cast_slice(&uniform));
        self.moving.update(d, q, moving);
        let colors = [Some(RenderPassColorAttachment {
            view: msaa.as_ref().unwrap_or(out),
            depth_slice: None,
            resolve_target: msaa.as_ref().map(|_| out),
            ops: Operations {
                load: LoadOp::Clear(Color {
                    r: 0.62,
                    g: 0.74,
                    b: 0.79,
                    a: 1.,
                }),
                store: if msaa.is_some() {
                    StoreOp::Discard
                } else {
                    StoreOp::Store
                },
            },
        })];
        let mut draw = |pipeline: &RenderPipeline,
                        group: &BindGroup,
                        colors: &[Option<RenderPassColorAttachment>],
                        depth: &TextureView,
                        store| {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                color_attachments: colors,
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(1.),
                        store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            for batch in [&self.buildings, &self.moving] {
                pass.set_vertex_buffer(1, batch.buffer.slice(..));
                for (kind, range) in &batch.groups {
                    let (_, mesh, n) = self.meshes.iter().find(|m| m.0 == *kind).unwrap();
                    pass.set_vertex_buffer(0, mesh.slice(..));
                    pass.draw(0..*n, range.clone());
                }
            }
        };
        if let Some(shadow) = &self.shadows {
            draw(
                &shadow.pipeline,
                &shadow.group,
                &[],
                &shadow.light,
                StoreOp::Store,
            );
        }
        draw(
            &self.city,
            &self.scene_group,
            &colors,
            depth,
            StoreOp::Discard,
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metal_draws_a_lit_object_on_the_road() {
        let [b, _, r, _] = draw_mark(TextureFormat::Bgra8UnormSrgb, Limits::default());
        assert!(r > 120 && b < 40, "central pixel red {r}, blue {b}");
    }

    #[test]
    fn tablet_draws_on_limited_devices_with_or_without_srgb() {
        let limits = Limits {
            max_texture_dimension_2d: 2048,
            ..Limits::downlevel_defaults()
        };
        let srgb = draw_mark(TextureFormat::Bgra8UnormSrgb, limits.clone());
        let plain = draw_mark(TextureFormat::Bgra8Unorm, limits);
        assert!(srgb[2] > 120 && srgb[0] < 40, "central pixel {srgb:?}");
        for (a, b) in srgb.into_iter().zip(plain) {
            assert!(a.abs_diff(b) <= 2, "{srgb:?} on sRGB, {plain:?} on UNORM");
        }
    }

    fn draw_mark(format: TextureFormat, required_limits: Limits) -> [u8; 4] {
        let view = crate::view::View::parse(include_str!("../assets/bridge.json")).unwrap();
        let adapter =
            pollster::block_on(instance().request_adapter(&RequestAdapterOptions::default()))
                .unwrap();
        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
            required_limits,
            ..Default::default()
        }))
        .unwrap();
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
            color: 0xff8000,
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
        pixels[i..i + 4].try_into().unwrap()
    }
}
