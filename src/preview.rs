// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;
use wgpu::*;

#[test]
fn render_complete_scene() {
    let read = |file: &str| std::fs::read_to_string(assets().unwrap().join(file)).unwrap();
    let view = View::parse(&read("bridge.json")).unwrap();
    let sim = Sim::new(&read("traffic.json")).unwrap();
    let fleet = Fleet::parse(&read("vehicles.json")).unwrap();
    let mut city = vcity_scenery::build(&read("city.json")).unwrap();
    city.extend(street::roads(&view.road));
    let mut session = Session::new(view, sim);
    for _ in 0..120 {
        session.advance(1. / 60.);
    }
    session.game.edit(vcity_sim::Plan {
        green: 12,
        lane: 60,
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while session.game.projection.is_none() {
        assert!(Instant::now() < deadline, "preview timed out");
        std::thread::sleep(Duration::from_millis(5));
        session.advance(0.);
    }
    assert!(!session.game.paused);
    let screen = Vec2::from(session.view.ui.window);
    let scale = 2.;
    let size = Extent3d {
        width: (screen.x * scale) as u32,
        height: (screen.y * scale) as u32,
        depth_or_array_layers: 1,
    };
    let ctx = Context::default();
    let mut input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(screen.x, screen.y),
        )),
        time: Some(2.0),
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&input.viewport_id)
        .unwrap()
        .native_pixels_per_point = Some(scale);
    let mut hits = hud::Hits::default();
    let output = ctx.run_pass(input, |ctx| {
        hits = hud::paint(ctx, &session, screen, Vec2::ZERO)
    });
    let adapter =
        pollster::block_on(render::instance().request_adapter(&RequestAdapterOptions::default()))
            .unwrap();
    let (device, queue) =
        pollster::block_on(adapter.request_device(&DeviceDescriptor::default())).unwrap();
    let format = TextureFormat::Bgra8UnormSrgb;
    let texture = device.create_texture(&TextureDescriptor {
        label: Some("Retina preview"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        texture_binding_view_dimension: None,
        view_formats: &[],
    });
    let target = texture.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    let moving = fleet.moving(&session.view.road, &session.game.sim, session.game.alpha);
    Renderer::new(&device, format, &city).draw(
        &device,
        &queue,
        &mut encoder,
        &target,
        &session.cam,
        &moving,
    );
    Overlay::new(&device, format).paint(&device, &queue, &mut encoder, &target, &ctx, output);
    let row_bytes = size.width * 4;
    let stride = row_bytes.next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&BufferDescriptor {
        label: None,
        size: (stride * size.height) as u64,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout {
                bytes_per_row: Some(stride),
                ..Default::default()
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(MapMode::Read, |r| r.unwrap());
    device.poll(PollType::wait_indefinitely()).unwrap();
    let mapped = buffer.slice(..).get_mapped_range().unwrap();
    let mut pixels = Vec::with_capacity((row_bytes * size.height) as usize);
    for row in mapped.chunks_exact(stride as usize) {
        pixels.extend_from_slice(&row[..row_bytes as usize]);
    }
    for p in pixels.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }

    // Sample visible map pixels separately from the interactive confirmation button.
    let mut gold = 0;
    let mut colors = std::collections::HashSet::new();
    for (y, row) in pixels
        .chunks_exact(size.width as usize * 4)
        .enumerate()
        .step_by(12)
    {
        for (x, p) in row.as_chunks::<4>().0.iter().enumerate().step_by(12) {
            match hits.at(Vec2::new(x as f32, y as f32) / scale) {
                Some(Action::Accept) if p[0] > 230 && p[1] > 155 && p[2] < 110 => gold += 1,
                None => {
                    colors.insert([p[0], p[1], p[2]]);
                }
                _ => {}
            }
        }
    }
    assert!(colors.len() > 150, "missing city detail");
    assert!(gold > 50, "missing active confirmation button");
    if let Some(path) = std::env::var_os("VCITY_SCREENSHOT").map(PathBuf::from) {
        assert!(
            path.is_absolute(),
            "VCITY_SCREENSHOT requires an absolute path"
        );
        let file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
        let mut png = png::Encoder::new(file, size.width, size.height);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut writer = png.write_header().unwrap();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
    }
}
