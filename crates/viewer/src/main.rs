//! mapview: a mapmaker map in 3D, in a window or rendered to image files.
//!
//! mapview <map> [--fov DEG] [--cam x,y,yaw,pitch[,z]] [--top [--span M]]
//! mapview <map> --shot file.png [--size WxH] [same view options]
//! mapview <map> --poses list.json [--size WxH]
//!
//! <map> is a build directory (holding map.json), a map.json, or a build name under out/.
//! A poses list is JSON: [{"out": "a.png", "cam": [x, y, yaw, pitch, z?], "top": span?, "fov": deg?}].

mod app;
mod cam;
mod cfg;
mod gpu;
mod map;
mod mesh;

use anyhow::{bail, Context, Result};
use cam::Cam;
use cfg::{lin, Cfg};
use serde::Deserialize;
use std::path::{Path, PathBuf};

fn arg<'a>(args: &'a [String], k: &str) -> Option<&'a str> {
    args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = std::env::var_os("MAPMAKER_ROOT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let Some(target) = args.first().filter(|a| !a.starts_with("--")) else {
        bail!("usage: mapview <map dir | map.json | build name> [--shot file.png] [--poses list.json] [--size WxH] [--cam x,y,yaw,pitch[,z]] [--top] [--span M] [--fov DEG]")
    };
    let path = locate(&root, target)?;
    let map: map::Map = serde_json::from_str(&std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?).with_context(|| format!("parsing {}", path.display()))?;
    let (cfg, pal) = cfg::load(&root.join("defs"))?;
    let mesh = mesh::build(&map, &cfg, &pal);
    let fov = arg(&args, "--fov").map(str::parse).transpose()?.unwrap_or(cfg.fov);
    let mut cam = match arg(&args, "--cam") {
        Some(s) => parse_cam(s, cfg.eye)?,
        None => start(&map, cfg.eye),
    };
    if args.iter().any(|a| a == "--top") {
        // north up, like the plan, unless a camera was given
        if arg(&args, "--cam").is_none() {
            cam.yaw = 0.0;
        }
        cam.top = Some(arg(&args, "--span").map(str::parse).transpose()?.unwrap_or(cfg.top_span));
    }
    let size = match arg(&args, "--size") {
        Some(s) => {
            let (w, h) = s.split_once('x').context("--size is WxH")?;
            (w.parse()?, h.parse()?)
        }
        None => (cfg.size[0], cfg.size[1]),
    };
    cam.ground = map::ground(&map.terrain, [cam.x, cam.y]);
    if let Some(out) = arg(&args, "--shot") {
        let shots = vec![(PathBuf::from(out), cam, fov)];
        return render_files(&mesh, &cfg, size, &shots);
    }
    if let Some(list) = arg(&args, "--poses") {
        #[derive(Deserialize)]
        struct Pose {
            out: PathBuf,
            cam: Vec<f64>,
            #[serde(default)]
            top: Option<f64>,
            #[serde(default)]
            fov: Option<f64>,
        }
        let poses: Vec<Pose> = serde_json::from_str(&std::fs::read_to_string(list).with_context(|| format!("reading {list}"))?)?;
        let mut shots = vec![];
        for p in poses {
            let mut c = cam_of(&p.cam, cfg.eye)?;
            c.top = p.top;
            c.ground = map::ground(&map.terrain, [c.x, c.y]);
            shots.push((p.out, c, p.fov.unwrap_or(fov)));
        }
        return render_files(&mesh, &cfg, size, &shots);
    }
    app::run(map, mesh, cfg, cam, fov)
}

fn locate(root: &Path, t: &str) -> Result<PathBuf> {
    let p = PathBuf::from(t);
    for c in [p.join("map.json"), p.clone(), root.join("out").join(t).join("map.json")] {
        if c.is_file() {
            return Ok(c);
        }
    }
    bail!("no map at {t} (a build directory, a map.json, or a build name under out/)")
}

fn parse_cam(s: &str, eye: f64) -> Result<Cam> {
    let v: Vec<f64> = s.split(',').map(|x| x.trim().parse()).collect::<Result<_, _>>().context("--cam is x,y,yaw,pitch[,z]")?;
    cam_of(&v, eye)
}

fn cam_of(v: &[f64], eye: f64) -> Result<Cam> {
    if v.len() < 4 {
        bail!("a camera is x, y, yaw, pitch[, z]");
    }
    Ok(Cam { x: v[0], y: v[1], yaw: v[2], pitch: v[3], z: v.get(4).copied().unwrap_or(eye), ground: 0.0, top: None })
}

/// on the street nearest the map's centre, looking along it
fn start(map: &map::Map, eye: f64) -> Cam {
    let best = map.streets.iter().filter_map(|s| map::line_near(&s.line, [0.0, 0.0])).min_by(|a, b| a.0.total_cmp(&b.0));
    match best {
        Some((_, q, d)) => Cam { x: q[0], y: q[1], z: eye, ground: 0.0, yaw: d[0].atan2(d[1]).to_degrees().rem_euclid(360.0), pitch: 0.0, top: None },
        None => Cam { x: 0.0, y: 0.0, z: eye, ground: 0.0, yaw: 0.0, pitch: 0.0, top: None },
    }
}

pub fn uniforms(cfg: &Cfg, cam: &Cam, size: (u32, u32), fov: f64) -> gpu::Uniforms {
    let aspect = size.0 as f64 / size.1.max(1) as f64;
    let e = cam.eye(cfg.top_height);
    let sky = lin(cfg.sky);
    let (fog0, fog1) = if cam.top.is_some() { (f32::MAX / 2.0, f32::MAX) } else { (cfg.fog_start as f32, cfg.fog_end as f32) };
    gpu::Uniforms {
        vp: cam.view_proj(aspect, fov, cfg.near, cfg.top_height),
        eye: [e[0] as f32, e[1] as f32, e[2] as f32, 0.0],
        sun: [cfg.sun[0] as f32, cfg.sun[1] as f32, cfg.sun[2] as f32, 0.0],
        sky: [sky[0], sky[1], sky[2], 1.0],
        light: [cfg.ambient as f32, cfg.diffuse as f32, fog0, fog1],
        shadow: [[0.0; 4]; 4],
        sh: [0.0; 4],
    }
}

/// renders each view to a PNG, without a window
fn render_files(mesh: &mesh::Mesh, cfg: &Cfg, size: (u32, u32), shots: &[(PathBuf, Cam, f64)]) -> Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let (_, device, queue) = pollster::block_on(gpu::device(&instance, None))?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut r = gpu::Renderer::new(&device, format, cfg.msaa, cfg.shadow_map, cfg.shadow_offset as f32, mesh);
    let extent = wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("shot"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&Default::default());
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let bpr = (size.0 * 4).div_ceil(align) * align;
    let buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("readback"), size: (bpr * size.1) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    for (out, cam, fov) in shots {
        r.draw(&device, &queue, &view, size, &uniforms(cfg, cam, size, *fov));
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(size.1) } },
            extent,
        );
        queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| anyhow::anyhow!("waiting for the GPU: {e}"))?;
        rx.recv()?.map_err(|e| anyhow::anyhow!("reading the frame back: {e}"))?;
        let mut img = image::RgbaImage::new(size.0, size.1);
        {
            let data = buf.slice(..).get_mapped_range().map_err(|e| anyhow::anyhow!("reading the frame back: {e:?}"))?;
            for y in 0..size.1 {
                let row = &data[(y * bpr) as usize..(y * bpr + size.0 * 4) as usize];
                for x in 0..size.0 {
                    let k = (x * 4) as usize;
                    img.put_pixel(x, y, image::Rgba([row[k], row[k + 1], row[k + 2], 255]));
                }
            }
        }
        buf.unmap();
        if let Some(d) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(d)?;
        }
        img.save(out).with_context(|| format!("writing {}", out.display()))?;
        println!("{}", out.display());
    }
    Ok(())
}
