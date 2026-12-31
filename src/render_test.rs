//! Opt-in visual inspection. Render the actual app without a window or a saved user session.
use super::*;
use eframe::{egui_wgpu, wgpu};

#[test]
#[ignore = "requires a wgpu adapter; creates target/preview-*.png"]
fn render_workspace() {
    let adapter =
        pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default())).unwrap();
    let (device, queue) =
        pollster::block_on(adapter.request_device(&Default::default(), None)).unwrap();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .canonicalize()
        .unwrap();
    // CI and local developers can put the build cache outside the checkout.
    fs::create_dir_all(root.join("target")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut ide = Ide::restore(root.clone(), root.clone(), dir.path().join("session.json"));
    let _plugins = plugins::test_rust(&mut ide);
    plugins::enable_test_git(&mut ide);
    ide.open(root.join("src/main.rs"), 0);
    ide.open(root.join("src/run.rs"), 0);
    let ctx = Context::default();
    chrome::install_fonts(&ctx);
    let mut renderer = egui_wgpu::Renderer::new(&device, format, None, 1, false);
    for (width, height, variant) in [
        (1440u32, 900u32, "dark"),
        (1280, 760, "search"),
        (1280, 760, "settings"),
        (680, 500, "settings-small"),
        (1280, 760, "plugins"),
        (1280, 760, "git"),
        (1024, 720, "trust"),
        (1440, 860, "cargo"),
        (1152, 720, "output"),
        (896, 660, "light"),
        (680, 500, "small"),
        (1280, 820, "tabs"),
        (1280, 820, "empty"),
        (1280, 820, "project-menu"),
        (1280, 820, "welcome"),
        (680, 500, "welcome-small"),
        (800, 600, "welcome-remote"),
    ] {
        if variant == "search" {
            ide.layout.side = 2;
            ide.search.query = "use".into();
            ide.find(false, false)
        } else {
            ide.search.query.clear();
            ide.layout.side = 0;
        }
        ide.settings.open = false;
        ide.settings.values.git_badges = false;
        ide.settings.values.git_refresh = false;
        if variant.starts_with("settings") {
            ide.settings.begin(2);
        }
        if variant == "plugins" {
            ide.settings.begin(4);
        }
        if variant == "git" {
            ide.workspace.trusted = true;
            ide.layout.side = 4;
            ide.git.sample();
        }
        if variant == "cargo" {
            ide.workspace.trusted = true;
            ide.status.clear();
            ide.activate_tab(1);
            let name = env!("CARGO_PKG_NAME");
            ide.runner.metadata = json!({"packages":[{"name":name,"targets":[
                {"kind":["bin"],"name":name,"src_path":root.join("src/main.rs")}
            ]}]});
        }
        ide.workspace.confirm = variant == "trust";
        ide.layout.bottom = variant == "output";
        if ide.layout.bottom {
            ide.activate_tab(0);
        }
        if variant == "light" {
            ide.activate_tab(2);
        }
        if variant == "small" {
            ide.layout.side = 2;
        }
        if variant == "tabs" {
            ide.layout.side = 0;
            for file in [
                "src/files.rs",
                "src/lsp.rs",
                "src/terminal.rs",
                "src/chrome.rs",
                "src/icons.rs",
                "src/ui.rs",
                "README.md",
            ] {
                ide.open(root.join(file), 0)
            }
        }
        if variant == "project-menu" {
            ide.open(root.join("src/main.rs"), 35);
        }
        if variant == "empty" {
            ide.tabs.docs.clear();
            ide.tabs.active = 0;
        }
        if variant.starts_with("welcome") {
            ide = Ide::start(dir.path().to_path_buf());
            ide.session.recents = vec![root.clone()];
            ide.remote.open = variant == "welcome-remote";
        }
        ide.language.analyzer = ide.service_name().to_string();
        ide.layout.light = variant == "light";
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [width, height],
            pixels_per_point: 1.,
        };
        let mut output = FullOutput::default();
        for frame in 0..if variant == "project-menu" { 28 } else { 4 } {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    vec2(width as f32, height as f32),
                )),
                ..Default::default()
            };
            if variant == "project-menu" && matches!(frame, 16 | 17) {
                let pos = output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t)
                            if t.galley.text() == "main.rs"
                                && t.pos.x < 225.
                                && (90. ..height as f32 - 40.).contains(&t.pos.y) =>
                        {
                            Some(t.pos + t.galley.size() / 2.)
                        }
                        _ => None,
                    })
                    .expect("main.rs in project tree");
                input.events = vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Secondary,
                        pressed: frame == 16,
                        modifiers: Modifiers::NONE,
                    },
                ];
            }
            output = ctx.run(input, |ctx| {
                ide.draw(ctx);
                ide.remote.show(ctx);
            });
            for (id, data) in &output.textures_delta.set {
                renderer.update_texture(&device, &queue, *id, data);
            }
        }
        if variant == "project-menu" {
            assert!(output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="Rename…")));
        }
        let jobs = ctx.tessellate(output.shapes, 1.);
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        let commands = renderer.update_buffers(&device, &queue, &mut encoder, &jobs, &screen);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &texture.create_view(&Default::default()),
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, &jobs, &screen);
        }
        let stride = (width * 4).next_multiple_of(256);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (stride * height).into(),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::ImageCopyBuffer {
                buffer: &buffer,
                layout: wgpu::ImageDataLayout {
                    bytes_per_row: Some(stride),
                    ..Default::default()
                },
            },
            size,
        );
        queue.submit(commands.into_iter().chain([encoder.finish()]));
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::Maintain::Wait);
        let bytes: Vec<_> = slice
            .get_mapped_range()
            .chunks_exact(stride as usize)
            .flat_map(|row| &row[..width as usize * 4])
            .copied()
            .collect();
        image::save_buffer(
            root.join(format!("target/preview-{variant}.png")),
            &bytes,
            width,
            height,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
}
