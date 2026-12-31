// SPDX-License-Identifier: AGPL-3.0-or-later
//! egui text and vector shapes over a resolved scene, using only the shared font atlas.
use egui::{
    Pos2, Rect, TextureId,
    epaint::{ImageDelta, Mesh, Primitive, Vertex},
};
use wgpu::*;

const FONT: TextureId = TextureId::Managed(0);

pub struct Overlay {
    pipeline: RenderPipeline,
    atlas: Option<(Texture, BindGroup)>,
    geometry: Buffer,
}

impl Overlay {
    pub fn new(device: &Device, format: TextureFormat) -> Self {
        let shader = device.create_shader_module(include_wgsl!("overlay.wgsl"));
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("HUD"),
            layout: None,
            vertex: VertexState {
                module: &shader,
                entry_point: None,
                compilation_options: Default::default(),
                buffers: &[Some(VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &vertex_attr_array![0=>Float32x2, 1=>Float32x2, 2=>Unorm8x4],
                })],
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: None,
                compilation_options: PipelineCompilationOptions {
                    constants: &[("srgb_target", f64::from(format.has_srgb_suffix()))],
                    ..Default::default()
                },
                targets: &[Some(ColorTargetState {
                    format,
                    blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            atlas: None,
            geometry: Self::buffer(device, 4096),
        }
    }

    fn buffer(device: &Device, size: u64) -> Buffer {
        device.create_buffer(&BufferDescriptor {
            label: Some("HUD geometry"),
            size,
            usage: BufferUsages::VERTEX | BufferUsages::INDEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn update_font(&mut self, device: &Device, queue: &Queue, delta: ImageDelta) {
        let [width, height] = delta.image.resolution();
        let size = Extent3d {
            width: width as u32,
            height: height as u32,
            depth_or_array_layers: 1,
        };
        if delta.is_whole() {
            let texture = device.create_texture(&TextureDescriptor {
                label: Some("egui atlas"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let sampler = device.create_sampler(&SamplerDescriptor {
                min_filter: FilterMode::Linear,
                mag_filter: FilterMode::Linear,
                ..Default::default()
            });
            let bindings = device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(
                            &texture.create_view(&Default::default()),
                        ),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(&sampler),
                    },
                ],
            });
            self.atlas = Some((texture, bindings));
        }
        let [x, y] = delta.pos.unwrap_or_default();
        let (texture, _) = self.atlas.as_ref().expect("egui font patch before atlas");
        let egui::ImageData::Color(image) = delta.image;
        queue.write_texture(
            TexelCopyTextureInfo {
                origin: Origin3d {
                    x: x as u32,
                    y: y as u32,
                    z: 0,
                },
                ..texture.as_image_copy()
            },
            image.as_raw(),
            TexelCopyBufferLayout {
                bytes_per_row: Some(size.width * 4),
                ..Default::default()
            },
            size,
        );
    }

    pub fn paint(
        &mut self,
        device: &Device,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        target: &TextureView,
        ctx: &egui::Context,
        mut output: egui::FullOutput,
    ) {
        let deltas = output.textures_delta.set.remove(&FONT);
        let release = output.textures_delta.free.contains(&FONT);
        output.textures_delta.clear();
        for delta in deltas.into_iter().flatten() {
            self.update_font(device, queue, delta);
        }
        let ppp = output.pixels_per_point;
        let size = target.texture().size();
        let screen = Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(size.width as f32, size.height as f32),
        );
        let mut mesh = Mesh::default();
        let mut draws = Vec::new();
        for item in ctx.tessellate(output.shapes, ppp) {
            let Primitive::Mesh(part) = item.primitive else {
                continue;
            };
            let clip = (item.clip_rect * ppp).round().intersect(screen);
            if part.texture_id != FONT || !clip.is_positive() || part.indices.is_empty() {
                continue;
            }
            let first = mesh.indices.len() as u32;
            mesh.append(part);
            draws.push((clip, first..mesh.indices.len() as u32));
        }
        if let Some((_, bindings)) = &self.atlas
            && !draws.is_empty()
        {
            // All meshes share one atlas, so only the scissor changes between draws.
            let scale = egui::vec2(2.0, -2.0) * ppp / screen.size();
            for vertex in &mut mesh.vertices {
                vertex.pos = egui::pos2(-1., 1.) + vertex.pos.to_vec2() * scale;
            }
            let vertices = bytemuck::cast_slice(&mesh.vertices);
            let indices = bytemuck::cast_slice(&mesh.indices);
            let offset = vertices.len() as u64;
            let bytes = offset + indices.len() as u64;
            if self.geometry.size() < bytes {
                self.geometry = Self::buffer(device, bytes.next_power_of_two());
            }
            queue.write_buffer(&self.geometry, 0, vertices);
            queue.write_buffer(&self.geometry, offset, indices);
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("HUD"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: Operations {
                        load: LoadOp::Load,
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, bindings, &[]);
            pass.set_vertex_buffer(0, self.geometry.slice(..offset));
            pass.set_index_buffer(self.geometry.slice(offset..bytes), IndexFormat::Uint32);
            for (clip, range) in draws {
                pass.set_scissor_rect(
                    clip.left() as u32,
                    clip.top() as u32,
                    clip.width() as u32,
                    clip.height() as u32,
                );
                pass.draw_indexed(range, 0, 0..1);
            }
        }
        if release {
            self.atlas = None;
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use egui::{Color32, Context, Pos2, RawInput, Rect};

    const WIDTH: u32 = 128;
    const HEIGHT: u32 = 64;
    const FORMAT: TextureFormat = TextureFormat::Bgra8UnormSrgb;

    fn frames() -> impl FnMut(fn(&Context)) -> Vec<[u8; 4]> {
        let adapter = pollster::block_on(
            crate::render::instance().request_adapter(&RequestAdapterOptions::default()),
        )
        .unwrap();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&DeviceDescriptor::default())).unwrap();
        let size = Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        };
        let target = device.create_texture(&TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::COPY_SRC
                | TextureUsages::COPY_DST,
            texture_binding_view_dimension: None,
            view_formats: &[],
        });
        let mut overlay = Overlay::new(&device, FORMAT);
        let ctx = Context::default();
        let layout = TexelCopyBufferLayout {
            bytes_per_row: Some(WIDTH * 4),
            ..Default::default()
        };
        move |draw| {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(WIDTH as f32, HEIGHT as f32) / 2.,
                )),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&input.viewport_id)
                .unwrap()
                .native_pixels_per_point = Some(2.);
            let mut encoder = device.create_command_encoder(&Default::default());
            let scene = [255u8, 0, 0, 255].repeat((WIDTH * HEIGHT) as usize);
            queue.write_texture(target.as_image_copy(), &scene, layout, size);
            let output = ctx.run_pass(input, draw);
            overlay.paint(
                &device,
                &queue,
                &mut encoder,
                &target.create_view(&Default::default()),
                &ctx,
                output,
            );
            let readback = device.create_buffer(&BufferDescriptor {
                label: None,
                size: scene.len() as u64,
                usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                target.as_image_copy(),
                TexelCopyBufferInfo {
                    buffer: &readback,
                    layout,
                },
                size,
            );
            queue.submit([encoder.finish()]);
            readback.slice(..).map_async(MapMode::Read, |r| r.unwrap());
            device.poll(PollType::wait_indefinitely()).unwrap();
            bytemuck::cast_slice(&readback.slice(..).get_mapped_range().unwrap()).to_vec()
        }
    }

    #[test]
    fn clipped_translucent_vector_blends_over_the_retina_scene() {
        let pixels = frames()(|ctx| {
            let bounds = ctx.content_rect();
            let (left, right) = bounds.split_left_right_at_fraction(0.5);
            let (top, _) = right.split_top_bottom_at_fraction(0.5);
            let (_, bottom) = left.split_top_bottom_at_fraction(0.5);
            ctx.debug_painter().with_clip_rect(bottom).rect_filled(
                bounds,
                0.,
                Color32::from_gray(100),
            );
            ctx.debug_painter().with_clip_rect(top).rect_filled(
                bounds,
                0.,
                Color32::from_rgba_unmultiplied(255, 0, 0, 128),
            );
        });
        let pixel = |x, y| pixels[(y * WIDTH + x) as usize];
        assert_eq!(pixel(WIDTH / 4, HEIGHT / 4), [255, 0, 0, 255]);
        assert_eq!(pixel(WIDTH / 4, HEIGHT * 3 / 4), [100, 100, 100, 255]);
        assert_eq!(pixel(WIDTH * 3 / 4, HEIGHT * 3 / 4), [255, 0, 0, 255]);
        let [b, g, r, a] = pixel(WIDTH * 3 / 4, HEIGHT / 4);
        assert!(
            b.abs_diff(187) <= 1 && g == 0 && r.abs_diff(188) <= 1 && a == 255,
            "{b} {g} {r} {a}"
        );
    }

    #[test]
    fn new_glyphs_appear_after_a_frame_without_text() {
        let mut frame = frames();
        frame(|_| {});
        let pixels = frame(|ctx| {
            ctx.debug_painter().text(
                ctx.content_rect().center(),
                egui::Align2::CENTER_CENTER,
                "Ö",
                egui::FontId::default(),
                Color32::WHITE,
            );
        });
        let bright = pixels.iter().filter(|[_, g, _, _]| *g > 180).count();
        assert!(
            pixels.iter().any(|[_, g, _, _]| (1..180).contains(g)),
            "missing glyph edges"
        );
        assert!(
            (10..pixels.len() / 4).contains(&bright),
            "white pixels: {bright}"
        );
    }
}
