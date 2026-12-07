#![forbid(unsafe_code)]

//! Headless GPU snapshot, contact-sheet, and benchmark runner for `moxen-backdrops`.
//!
//! Examples (run from `src/desktop`):
//!   cargo run --locked -p moxen-backdrops --bin backdrop-shot -- --scene opus --theme dark --at 1.2 --out .private/backdrops/opus-dark.png
//!   cargo run --locked -p moxen-backdrops --bin backdrop-shot -- --contact-sheet .private/backdrops
//!   cargo run --locked -p moxen-backdrops --bin backdrop-shot -- --bench --quality standard

use std::path::{Path, PathBuf};

use moxen_backdrops::{
    BackdropEngine, BackdropTheme, FrameInput, PointerState, Quality, SceneId, SceneVariant,
};
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer, write_png};
use rune::wgpu;

struct Config {
    scene: SceneId,
    theme: BackdropTheme,
    variant: SceneVariant,
    quality: Quality,
    time: f32,
    width: u32,
    height: u32,
    scale: f32,
    reduced_motion: bool,
    pointer: Option<(f32, f32)>,
    transition: Option<(SceneId, f32)>,
    out: Option<PathBuf>,
    contact_sheet: Option<PathBuf>,
    bench: bool,
    bench_frames: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            scene: SceneId::Opus,
            theme: BackdropTheme::Dark,
            variant: SceneVariant::Default,
            quality: Quality::Standard,
            time: 1.2,
            width: 1440,
            height: 900,
            scale: 2.0,
            reduced_motion: false,
            pointer: None,
            transition: None,
            out: None,
            contact_sheet: None,
            bench: false,
            bench_frames: 60,
        }
    }
}

fn parse_size(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn parse_args() -> Result<Config, String> {
    let mut cfg = Config::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--scene" => {
                let v = args.next().ok_or("--scene requires a value")?;
                cfg.scene = SceneId::from_slug(&v).ok_or_else(|| format!("unknown scene '{v}'"))?;
            }
            "--theme" => {
                let v = args.next().ok_or("--theme requires dark|light")?;
                cfg.theme =
                    BackdropTheme::from_slug(&v).ok_or_else(|| format!("unknown theme '{v}'"))?;
            }
            "--variant" => {
                let v = args.next().ok_or("--variant requires a value")?;
                cfg.variant =
                    SceneVariant::from_slug(&v).ok_or_else(|| format!("unknown variant '{v}'"))?;
            }
            "--quality" => {
                let v = args.next().ok_or("--quality requires low|standard|high")?;
                cfg.quality =
                    Quality::from_slug(&v).ok_or_else(|| format!("unknown quality '{v}'"))?;
            }
            "--at" | "--time" => {
                let v = args.next().ok_or("--at requires seconds")?;
                cfg.time = v
                    .parse::<f32>()
                    .map_err(|_| format!("invalid time '{v}'"))?;
            }
            "--size" => {
                let v = args.next().ok_or("--size requires WxH")?;
                let (w, h) = parse_size(&v).ok_or_else(|| format!("invalid size '{v}'"))?;
                cfg.width = w;
                cfg.height = h;
            }
            "--scale" => {
                let v = args.next().ok_or("--scale requires a number")?;
                cfg.scale = v
                    .parse::<f32>()
                    .map_err(|_| format!("invalid scale '{v}'"))?;
            }
            "--still" | "--reduced-motion" => cfg.reduced_motion = true,
            "--pointer" => {
                let v = args.next().ok_or("--pointer requires x,y")?;
                let (x, y) = v
                    .split_once(',')
                    .ok_or_else(|| format!("invalid pointer '{v}'"))?;
                cfg.pointer = Some((
                    x.parse().map_err(|_| format!("invalid pointer x '{x}'"))?,
                    y.parse().map_err(|_| format!("invalid pointer y '{y}'"))?,
                ));
            }
            "--transition" => {
                let v = args.next().ok_or("--transition requires <from>:<p>")?;
                let (from_s, p_s) = v
                    .split_once(':')
                    .ok_or_else(|| format!("invalid transition '{v}'"))?;
                let from = SceneId::from_slug(from_s)
                    .ok_or_else(|| format!("unknown scene '{from_s}'"))?;
                let p = p_s
                    .parse::<f32>()
                    .map_err(|_| format!("invalid progress '{p_s}'"))?;
                cfg.transition = Some((from, p));
            }
            "--out" => {
                let v = args.next().ok_or("--out requires a file path")?;
                cfg.out = Some(PathBuf::from(v));
            }
            "--contact-sheet" => {
                let v = args.next().ok_or("--contact-sheet requires a directory")?;
                cfg.contact_sheet = Some(PathBuf::from(v));
            }
            "--bench" => cfg.bench = true,
            "--frames" => {
                let v = args.next().ok_or("--frames requires a count")?;
                cfg.bench_frames = v
                    .parse()
                    .map_err(|_| format!("invalid frame count '{v}'"))?;
            }
            "-h" | "--help" => {
                println!(
                    "backdrop-shot: render Moxen Rune GPU backdrops headlessly\n\
                     Flags:\n\
                       --scene <opus|sonnet|sol|haiku|fable|mythos|astra|terra|luna|hydrogen|neon|argon|carbon>\n\
                       --theme <dark|light>       (default: dark)\n\
                       --variant <default|spring|summer|autumn|winter|cruise|jump|arrive|comet|eruption|aurora|crescent>\n\
                       --quality <low|standard|high> (default: standard)\n\
                       --at <seconds>             (default: 1.2)\n\
                       --size <WxH>               (default: 1440x900)\n\
                       --scale <factor>           (default: 2)\n\
                       --pointer <x,y>            (logical points)\n\
                       --transition <from>:<0..1> (mid-transition capture)\n\
                       --still                    (reduced motion still frame)\n\
                       --out <file.png>\n\
                       --contact-sheet <dir>      (renders all 13 scenes dark + light sheets)\n\
                       --bench [--frames N]       (measures CPU + GPU TIMESTAMP_QUERY ms for all 13 scenes)"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown flag '{other}'")),
        }
    }
    Ok(cfg)
}

fn render_frame_pixels(
    gpu: &Gpu,
    renderer: &Renderer,
    engine: &mut BackdropEngine,
    target: &Offscreen,
    input: FrameInput,
    record_ts: bool,
) -> (Vec<u8>, Option<f64>) {
    let w_px = input.width_px;
    let h_px = input.height_px;
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    engine.encode_offscreen(
        &gpu.device,
        &gpu.queue,
        &mut enc,
        renderer.device_key(),
        OFFSCREEN_FORMAT,
        input,
        record_ts,
    );
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("backdrop-shot-composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(if input.theme == BackdropTheme::Dark {
                        wgpu::Color {
                            r: 16.0 / 255.0,
                            g: 17.0 / 255.0,
                            b: 20.0 / 255.0,
                            a: 1.0,
                        }
                    } else {
                        wgpu::Color::WHITE
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_viewport(0.0, 0.0, w_px as f32, h_px as f32, 0.0, 1.0);
        engine.draw_composite(&mut pass);
    }
    target.copy(&mut enc);
    gpu.queue.submit([enc.finish()]);
    let pixels = target.read(&gpu.device);
    let gpu_ms = if record_ts {
        engine.read_last_gpu_ms(&gpu.device)
    } else {
        None
    };
    (pixels, gpu_ms)
}

fn run_single(gpu: &Gpu, renderer: &Renderer, cfg: &Config, out: &Path) -> Result<(), String> {
    let w_px = (cfg.width as f32 * cfg.scale).round() as u32;
    let h_px = (cfg.height as f32 * cfg.scale).round() as u32;
    let target = Offscreen::new(&gpu.device, w_px, h_px);
    let mut engine = BackdropEngine::new(cfg.scene);
    engine.set_quality(cfg.quality, false);
    if let Some((from, p)) = cfg.transition {
        engine.set_explicit_transition(from, cfg.scene, p);
    }
    let pointer = match cfg.pointer {
        Some((x, y)) => PointerState {
            x,
            y,
            vx: 4.0,
            vy: -2.0,
            active: true,
            idle_seconds: 0.0,
            strength: 1.0,
        },
        None => PointerState::default(),
    };
    let input = FrameInput {
        width_px: w_px,
        height_px: h_px,
        scale: cfg.scale,
        time: cfg.time,
        dt: 0.0,
        theme: cfg.theme,
        reduced_motion: cfg.reduced_motion,
        srgb_blend: renderer.srgb_blend(),
        opacity: 1.0,
        pointer,
        variant: cfg.variant,
        wall_clock_s: None,
    };
    let (pixels, gpu_ms) = render_frame_pixels(gpu, renderer, &mut engine, &target, input, true);
    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    write_png(out, w_px, h_px, &pixels).map_err(|e| format!("write {}: {e}", out.display()))?;
    let sum = engine.timing_summary();
    println!(
        "wrote {} ({}x{}, scene={}, theme={:?}, at={:.2}s, cpu={:.2}ms, gpu={})",
        out.display(),
        w_px,
        h_px,
        cfg.scene.slug(),
        cfg.theme,
        cfg.time,
        sum.cpu_p50_ms,
        gpu_ms.map_or_else(|| "n/a".into(), |m| format!("{m:.2}ms"))
    );
    Ok(())
}

fn run_contact_sheet(
    gpu: &Gpu,
    renderer: &Renderer,
    cfg: &Config,
    dir: &Path,
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    let cols = 4u32;
    let rows = (SceneId::ALL.len() as u32).div_ceil(cols);
    let tile_w = 480u32;
    let tile_h = 300u32;
    let pad = 12u32;
    let sheet_w = cols * tile_w + (cols + 1) * pad;
    let sheet_h = rows * tile_h + (rows + 1) * pad;
    let target = Offscreen::new(&gpu.device, tile_w, tile_h);

    for (theme, name) in [
        (BackdropTheme::Dark, "contact-sheet-dark.png"),
        (BackdropTheme::Light, "contact-sheet-light.png"),
    ] {
        let bg = if theme == BackdropTheme::Dark {
            [11u8, 12, 14, 255]
        } else {
            [236u8, 237, 240, 255]
        };
        let mut sheet = vec![0u8; (sheet_w * sheet_h * 4) as usize];
        for chunk in sheet.as_chunks_mut::<4>().0.iter_mut() {
            chunk.copy_from_slice(&bg);
        }
        for (idx, scene) in SceneId::ALL.into_iter().enumerate() {
            let mut engine = BackdropEngine::new(scene);
            engine.set_quality(cfg.quality, false);
            let input = FrameInput {
                width_px: tile_w,
                height_px: tile_h,
                scale: 1.0,
                time: cfg.time,
                dt: 0.0,
                theme,
                reduced_motion: cfg.reduced_motion,
                srgb_blend: renderer.srgb_blend(),
                opacity: 1.0,
                pointer: PointerState::default(),
                variant: SceneVariant::Default,
                wall_clock_s: None,
            };
            let (pixels, _) =
                render_frame_pixels(gpu, renderer, &mut engine, &target, input, false);
            let c = idx as u32 % cols;
            let r = idx as u32 / cols;
            let ox = pad + c * (tile_w + pad);
            let oy = pad + r * (tile_h + pad);
            for y in 0..tile_h {
                let src_off = (y * tile_w * 4) as usize;
                let dst_off = (((oy + y) * sheet_w + ox) * 4) as usize;
                sheet[dst_off..dst_off + (tile_w * 4) as usize]
                    .copy_from_slice(&pixels[src_off..src_off + (tile_w * 4) as usize]);
            }
        }
        let path = dir.join(name);
        write_png(&path, sheet_w, sheet_h, &sheet)
            .map_err(|e| format!("write {}: {e}", path.display()))?;
        println!("wrote {} ({}x{})", path.display(), sheet_w, sheet_h);
    }
    Ok(())
}

fn run_bench(gpu: &Gpu, renderer: &Renderer, cfg: &Config) -> Result<(), String> {
    let w_px = (cfg.width as f32 * cfg.scale).round() as u32;
    let h_px = (cfg.height as f32 * cfg.scale).round() as u32;
    let target = Offscreen::new(&gpu.device, w_px, h_px);
    println!(
        "Benchmarking 13 scenes at {}x{} (scale {:.1}, quality {:?}, {} frames each, adapter {:?}):",
        w_px,
        h_px,
        cfg.scale,
        cfg.quality,
        cfg.bench_frames,
        gpu.device.adapter_info().name
    );
    println!(
        "{:<10} {:>10} {:>10} {:>10} {:>10}",
        "scene", "cpu_p50", "cpu_p99", "gpu_p50", "gpu_p99"
    );
    for scene in SceneId::ALL {
        let mut engine = BackdropEngine::new(scene);
        engine.set_quality(cfg.quality, false);
        for i in 0..cfg.bench_frames {
            let input = FrameInput {
                width_px: w_px,
                height_px: h_px,
                scale: cfg.scale,
                time: 1.0 + i as f32 / 60.0,
                dt: 1.0 / 60.0,
                theme: cfg.theme,
                reduced_motion: false,
                srgb_blend: renderer.srgb_blend(),
                opacity: 1.0,
                pointer: PointerState {
                    x: 960.0,
                    y: 420.0,
                    vx: 1.0,
                    vy: 0.0,
                    active: true,
                    idle_seconds: 0.0,
                    strength: 1.0,
                },
                variant: SceneVariant::Default,
                wall_clock_s: None,
            };
            let mut enc = gpu.device.create_command_encoder(&Default::default());
            engine.encode_offscreen(
                &gpu.device,
                &gpu.queue,
                &mut enc,
                renderer.device_key(),
                OFFSCREEN_FORMAT,
                input,
                true,
            );
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("bench-composite"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target.view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_viewport(0.0, 0.0, w_px as f32, h_px as f32, 0.0, 1.0);
                engine.draw_composite(&mut pass);
            }
            gpu.queue.submit([enc.finish()]);
            let _ = engine.read_last_gpu_ms(&gpu.device);
        }
        let s = engine.timing_summary();
        println!(
            "{:<10} {:>8.2}ms {:>8.2}ms {:>8} {:>8}",
            scene.slug(),
            s.cpu_p50_ms,
            s.cpu_p99_ms,
            s.gpu_p50_ms
                .map_or_else(|| "n/a".into(), |m| format!("{m:.2}ms")),
            s.gpu_p99_ms
                .map_or_else(|| "n/a".into(), |m| format!("{m:.2}ms")),
        );
    }
    Ok(())
}

fn main() {
    let cfg = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = Gpu::try_with_features(instance, None, wgpu::Features::TIMESTAMP_QUERY)
        .expect("GPU adapter required for backdrop-shot");
    let renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);

    let result = if cfg.bench {
        run_bench(&gpu, &renderer, &cfg)
    } else if let Some(dir) = &cfg.contact_sheet {
        run_contact_sheet(&gpu, &renderer, &cfg, dir)
    } else if let Some(out) = &cfg.out {
        run_single(&gpu, &renderer, &cfg, out)
    } else {
        Err("specify --out <file.png>, --contact-sheet <dir>, or --bench".into())
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
