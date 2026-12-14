//! The command line, as the hand-written viewer took it: the map, the view (or the frames to
//! render), the image size and the field of view.

use crate::cam::Cam;
use crate::defs::Defs;
use crate::shots::Shot;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub struct Args {
    pub map: PathBuf,
    pub cam: Cam,
    pub fov: f64,
    pub size: (u32, u32),
    /// frames to write instead of a window
    pub shots: Option<Vec<Shot>>,
}

fn arg<'a>(args: &'a [String], k: &str) -> Option<&'a str> {
    args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).map(String::as_str)
}

/// a build directory (holding map.json), a map.json, or a build name under out/
pub fn locate(root: &Path, t: &str) -> Result<PathBuf> {
    let p = PathBuf::from(t);
    for c in [p.join("map.json"), p.clone(), root.join("out").join(t).join("map.json")] {
        if c.is_file() {
            return Ok(c);
        }
    }
    bail!("no map at {t} (a build directory, a map.json, or a build name under out/)")
}

pub fn read_map(p: &Path) -> Result<map::schema::Map> {
    serde_json::from_str(&std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?).with_context(|| format!("parsing {}", p.display()))
}

#[derive(Deserialize)]
struct Pose {
    out: PathBuf,
    cam: Vec<f64>,
    #[serde(default)]
    top: Option<f64>,
    #[serde(default)]
    fov: Option<f64>,
}

/// the start camera is the map's own (Cam::start) unless --cam gives one; the caller sets it
pub fn parse(args: &[String], root: &Path, defs: &Defs) -> Result<Args> {
    let Some(target) = args.first().filter(|a| !a.starts_with("--")) else {
        bail!("usage: mapview <map dir | map.json | build name> [--shot file.png] [--poses list.json] [--size WxH] [--cam x,y,yaw,pitch[,z]] [--top] [--span M] [--fov DEG]")
    };
    let map = locate(root, target)?;
    let c = &defs.camera;
    let fov = arg(args, "--fov").map(str::parse).transpose()?.unwrap_or(c.fov);
    let mut cam = match arg(args, "--cam") {
        Some(s) => Cam::of(&s.split(',').map(|x| x.trim().parse()).collect::<Result<Vec<f64>, _>>().context("--cam is x,y,yaw,pitch[,z]")?, c.eye)?,
        None => {
            Cam::start(&read_map(&map)?, c.eye)
        }
    };
    if args.iter().any(|a| a == "--top") {
        // north up, like the plan, unless a camera was given
        if arg(args, "--cam").is_none() {
            cam.yaw = 0.0;
        }
        cam.top = Some(arg(args, "--span").map(str::parse).transpose()?.unwrap_or(c.top_span));
    }
    let size = match arg(args, "--size") {
        Some(s) => {
            let (w, h) = s.split_once('x').context("--size is WxH")?;
            (w.parse()?, h.parse()?)
        }
        None => (defs.window.size[0], defs.window.size[1]),
    };
    let shots = if let Some(out) = arg(args, "--shot") {
        Some(vec![Shot { out: PathBuf::from(out), cam, fov }])
    } else if let Some(list) = arg(args, "--poses") {
        let poses: Vec<Pose> = serde_json::from_str(&std::fs::read_to_string(list).with_context(|| format!("reading {list}"))?)?;
        let mut v = vec![];
        for p in poses {
            let mut c = Cam::of(&p.cam, c.eye)?;
            c.top = p.top;
            v.push(Shot { out: p.out, cam: c, fov: p.fov.unwrap_or(fov) });
        }
        Some(v)
    } else {
        None
    };
    Ok(Args { map, cam, fov, size, shots })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_viewers_arguments() {
        let root = map::defs::test_root();
        map::defs::init(&root);
        let defs = Defs::load().unwrap();
        let dir = std::env::temp_dir().join(format!("mapview_args_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("map.json"), serde_json::to_string(&map::schema::Map::default()).unwrap()).unwrap();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let d = dir.to_string_lossy().to_string();
        let a = parse(&s(&[&d, "--shot", "x.png", "--size", "320x200", "--cam", "1,2,90,-10,30", "--top", "--span", "50", "--fov", "40"]), &root, &defs).unwrap();
        assert_eq!(a.size, (320, 200));
        let shot = &a.shots.as_ref().unwrap()[0];
        assert_eq!((shot.cam.x, shot.cam.y, shot.cam.yaw, shot.cam.pitch, shot.cam.z, shot.cam.top), (1.0, 2.0, 90.0, -10.0, 30.0, Some(50.0)));
        assert_eq!(shot.fov, 40.0);
        std::fs::write(dir.join("poses.json"), r#"[{"out": "a.png", "cam": [1, 2, 3, 4]}, {"out": "b.png", "cam": [0, 0, 0, -90, 100], "top": 80, "fov": 50}]"#).unwrap();
        let a = parse(&s(&[&d, "--poses", &dir.join("poses.json").to_string_lossy()]), &root, &defs).unwrap();
        let v = a.shots.unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].cam.z, v[0].fov, v[0].cam.top), (defs.camera.eye, defs.camera.fov, None));
        assert_eq!((v[1].cam.z, v[1].fov, v[1].cam.top), (100.0, 50.0, Some(80.0)));
        let a = parse(&s(&[&d]), &root, &defs).unwrap();
        assert!(a.shots.is_none() && a.size == (defs.window.size[0], defs.window.size[1]));
        assert!(parse(&s(&["--top"]), &root, &defs).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
