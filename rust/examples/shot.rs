//! Pictures of the real UI without a phone: `cargo run --example shot -- out-folder [language]`. Needs a Vulkan driver (lavapipe).
use harmou::{atlas::Atlas, gfx, locale::Locale, ui::*};

fn checks() -> Vec<Check> {
    let c = |icon, title, value: &str, note, level| Check { icon, title, value: value.into(), note, level };
    vec![
        c("cpu", "processor", "SM8735", "chip_ok", Level::Ok),
        c("memory-stick", "RAM", "12 GB", "ram_ok", Level::Ok),
        c("hard-drive", "storage_row", "182.4 GB", "storage_ok", Level::Ok),
        c("smartphone", "Android", "16", "android_ok", Level::Ok),
        c("terminal", "Kernel", "Linux 6.6", "kernel_ok", Level::Ok),
        c("layers", "children", "", "children_12", Level::Warn),
    ]
}

fn boot(name: &str) -> Boot {
    let (stage, level, line, end) = match name {
        "b1" | "b2" => ("b_system", 0.12, "", None),
        "b3" => ("b_services", 0.47, "render_service", None),
        "b4" => ("b_home", 0.93, "com.ohos.sceneboard", None),
        _ => ("harker_stops", 0.47, "render_service: signal 6", Some(Err(()))),
    };
    Boot { title: "boot_title", stage, level, line: line.into(), end, shown: false }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = std::path::PathBuf::from(args.next().expect("a folder for the pictures"));
    let locale = Locale::from_android_tags([args.next().unwrap_or("id".into()).as_str()]);
    std::fs::create_dir_all(&out).unwrap();
    let (_, device, queue) = pollster::block_on(gfx::device(&gfx::instance(None), None)).unwrap();
    let mut r = gfx::Renderer::new(device, queue);
    let mut atlas = Atlas::new();
    const S: f32 = 2.0;
    let (w, h) = (393 * S as u32, 852 * S as u32);
    let total = 7_117_321_302;
    let down = Firmware::Downloading { done: total * 42 / 100, total, waiting: false };
    // Name, page, firmware, page to go to, frames after that, a place held by a finger.
    type Shot = (&'static str, Screen, Firmware, Option<Screen>, u32, Option<(f32, f32)>);
    let shots: [Shot; 21] = [
        ("9-installed", Screen::Main(0), Firmware::Installed, None, 0, None),
        ("b1", Screen::Boot, Firmware::Installed, None, 0, None),
        ("b2", Screen::Boot, Firmware::Installed, None, 0, None),
        ("b3", Screen::Boot, Firmware::Installed, None, 0, None),
        ("b4", Screen::Boot, Firmware::Installed, None, 0, None),
        ("b5", Screen::Boot, Firmware::Installed, None, 0, None),
        ("1-welcome", Screen::Setup(0), Firmware::None, None, 0, None),
        ("2-check", Screen::Setup(1), Firmware::None, None, 0, None),
        ("3-firmware", Screen::Setup(2), Firmware::None, None, 0, None),
        ("4-home", Screen::Main(0), down, None, 0, None),
        ("5-ready", Screen::Main(0), Firmware::Ready, None, 0, None),
        ("6-device", Screen::Main(1), Firmware::None, None, 0, None),
        ("7-settings", Screen::Main(2), down, None, 0, None),
        ("gpu-drivers", Screen::Drivers, Firmware::Installed, None, 0, None),
        ("8-language", Screen::Language, Firmware::None, None, 0, None),
        ("m1", Screen::Main(0), Firmware::Ready, Some(Screen::Main(2)), 5, None),
        ("m2", Screen::Main(0), Firmware::Ready, Some(Screen::Main(2)), 9, None),
        ("m3", Screen::Main(0), Firmware::Ready, Some(Screen::Main(2)), 13, None),
        ("m0", Screen::Main(0), Firmware::Ready, Some(Screen::Main(2)), 3, None),
        ("m4", Screen::Main(0), Firmware::Ready, Some(Screen::Main(2)), 24, None),
        ("press", Screen::Main(0), Firmware::Ready, None, 12, Some((130.0, 632.0))),
    ];
    for (name, screen, firmware, next, frames, finger) in shots {
        let mut ui = Ui::new(true);
        ui.graphics.hardware = harmou::graphics::Driver::Turnip;
        (ui.top, ui.bottom, ui.phone, ui.firmware) = (38.0, 16.0, locale, firmware);
        if screen == Screen::Boot { ui.boot = Some(boot(name)); }
        (ui.checks, ui.free, ui.version) = (checks(), Some(182_400_000_000), "0.1".into());
        ui.build(&mut atlas, S);
        if screen == Screen::Boot { ui.touch(1, 0, 196.0, 300.0); ui.touch(1, 3, 196.0, 300.0); }
        ui.show(screen);
        for _ in 0..if name == "b1" { 5 } else { 200 } { ui.update(1.0 / 60.0); }
        ui.build(&mut atlas, S);
        if let Some(s) = next { ui.show(s); }
        if let Some((x, y)) = finger { ui.touch(1, 0, x, y); }
        for _ in 0..frames { ui.update(1.0 / 60.0); }
        let (quads, clear) = ui.build(&mut atlas, S);
        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let tex = r.device.create_texture(&wgpu::TextureDescriptor { label: None, size, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[], texture_binding_view_dimension: None });
        r.render(&tex.create_view(&Default::default()), format, (w, h), clear, &quads, &mut atlas);
        let row = (w * 4).div_ceil(256) * 256;
        let buf = r.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = r.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } }, size);
        r.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        r.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = buf.slice(..).get_mapped_range().expect("map");
        let px: Vec<u8> = (0..h).flat_map(|y| data[(y * row) as usize..][..(w * 4) as usize].iter().copied()).collect();
        let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(out.join(format!("{name}.png"))).unwrap()), w, h);
        e.set_color(png::ColorType::Rgba);
        e.write_header().unwrap().write_image_data(&px).unwrap();
    }
}
