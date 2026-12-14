//! The command line: the map, the view (or the frames to render), the image size, the field of
//! view, and the conditions (time and weather), for the whole run or per pose.

use super::Shot;
use crate::camera::Cam;
use crate::defs::Defs;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// when and in what weather, where the command line or a pose says (else the defaults)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct When {
    pub day: Option<u32>,
    pub hour: Option<f64>,
    pub utc: Option<String>,
    pub weather: Option<String>,
}

impl When {
    /// this one's values where it has them, else `base`'s
    pub fn over(&self, base: &When) -> When {
        When {
            day: self.day.or(base.day),
            hour: self.hour.or(base.hour),
            utc: self.utc.clone().or_else(|| base.utc.clone()),
            weather: self.weather.clone().or_else(|| base.weather.clone()),
        }
    }
}

pub struct Args {
    pub map: PathBuf,
    pub cam: Cam,
    pub fov: f64,
    pub size: (u32, u32),
    pub when: When,
    /// frames to write instead of a window
    pub shots: Option<Vec<Shot>>,
    /// frames timed per shot after it settles (a benchmark)
    pub bench: u32,
    /// draw the material sheet instead of the map's pieces
    pub sheet: bool,
    /// bodies posed into the frames (shots/figures.rs)
    pub figures: Option<PathBuf>,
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

/// the game layer written beside the map (game.json), where there is one
pub fn read_game(map: &Path) -> Result<Option<map::game::GameLayer>> {
    let p = map.with_file_name("game.json");
    if !p.exists() {
        return Ok(None);
    }
    let s = std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?;
    Ok(Some(serde_json::from_str(&s).with_context(|| format!("parsing {}", p.display()))?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pose {
    out: PathBuf,
    cam: Vec<f64>,
    #[serde(default)]
    top: Option<f64>,
    #[serde(default)]
    fov: Option<f64>,
    /// the camera's height is over the map's datum, not the ground
    #[serde(default)]
    absolute: bool,
    #[serde(default)]
    hour: Option<f64>,
    #[serde(default)]
    day: Option<u32>,
    /// a dated photo's capture time ("YYYY-MM-DD hh:mm:ss+hh:mm")
    #[serde(default)]
    when: Option<String>,
    #[serde(default)]
    weather: Option<String>,
}

const USAGE: &str = "usage: mapview <map dir | map.json | build name> [--shot file.png | --poses list.json [--bench N]] [--size WxH] [--cam x,y,yaw,pitch[,z]] [--abs] [--top] [--span M] [--fov DEG] [--hour H] [--day-of-year D] [--when 'YYYY-MM-DD hh:mm:ss+hh:mm'] [--weather NAME] [--materials] [--figures list.json]";

/// the start camera is the map's own (Cam::start) unless --cam gives one; the caller sets the
/// ground under it
pub fn parse(args: &[String], root: &Path, defs: &Defs) -> Result<Args> {
    let Some(target) = args.first().filter(|a| !a.starts_with("--")) else { bail!(USAGE) };
    let map = locate(root, target)?;
    let c = &defs.camera;
    let num = |k: &str| -> Result<Option<f64>> { arg(args, k).map(|v| v.parse::<f64>().with_context(|| format!("{k} {v}"))).transpose() };
    let fov = num("--fov")?.unwrap_or(c.fov);
    let mut cam = match arg(args, "--cam") {
        Some(s) => Cam::of(&s.split(',').map(|x| x.trim().parse()).collect::<Result<Vec<f64>, _>>().context("--cam is x,y,yaw,pitch[,z]")?, c.eye)?,
        None => Cam::start(&read_map(&map)?, c.eye),
    };
    cam.absolute = args.iter().any(|a| a == "--abs");
    if args.iter().any(|a| a == "--top") {
        // north up, like the plan, unless a camera was given
        if arg(args, "--cam").is_none() {
            cam.yaw = 0.0;
        }
        cam.top = Some(num("--span")?.unwrap_or(c.top_span));
    }
    let size = match arg(args, "--size") {
        Some(s) => {
            let (w, h) = s.split_once('x').context("--size is WxH")?;
            (w.parse()?, h.parse()?)
        }
        None => (defs.window.size[0], defs.window.size[1]),
    };
    let when = When {
        day: arg(args, "--day-of-year").map(str::parse).transpose().context("--day-of-year")?,
        hour: num("--hour")?,
        utc: arg(args, "--when").map(str::to_string),
        weather: arg(args, "--weather").map(str::to_string),
    };
    // a --shot FILE@SECS is a scripted shot in the window (script.rs), not an offline frame
    let shots = if let Some(out) = arg(args, "--shot").filter(|o| !o.contains('@')) {
        Some(vec![Shot { out: PathBuf::from(out), cam, fov, when: when.clone() }])
    } else if let Some(list) = arg(args, "--poses") {
        let poses: Vec<Pose> = serde_json::from_str(&std::fs::read_to_string(list).with_context(|| format!("reading {list}"))?).with_context(|| format!("parsing {list}"))?;
        let mut v = vec![];
        for p in poses {
            let mut k = Cam::of(&p.cam, c.eye)?;
            k.top = p.top;
            k.absolute = p.absolute;
            let w = When { day: p.day, hour: p.hour, utc: p.when, weather: p.weather };
            v.push(Shot { out: p.out, cam: k, fov: p.fov.unwrap_or(fov), when: w.over(&when) });
        }
        Some(v)
    } else {
        None
    };
    let bench = arg(args, "--bench").map(str::parse).transpose().context("--bench N")?.unwrap_or(0);
    Ok(Args { map, cam, fov, size, when, shots, bench, sheet: args.iter().any(|a| a == "--materials"), figures: arg(args, "--figures").map(PathBuf::from) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_arguments_and_the_poses() {
        let root = map::defs::test_root();
        map::defs::init(&root);
        let defs = Defs::load().unwrap();
        let dir = std::env::temp_dir().join(format!("mapview_args_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("map.json"), serde_json::to_string(&map::schema::Map::default()).unwrap()).unwrap();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let d = dir.to_string_lossy().to_string();
        let a = parse(&s(&[&d, "--shot", "x.png", "--size", "320x200", "--cam", "1,2,90,-10,30", "--top", "--span", "50", "--fov", "40", "--hour", "7.5", "--weather", "rain"]), &root, &defs).unwrap();
        assert_eq!(a.size, (320, 200));
        let shot = &a.shots.as_ref().unwrap()[0];
        assert_eq!((shot.cam.x, shot.cam.y, shot.cam.yaw, shot.cam.pitch, shot.cam.z, shot.cam.top), (1.0, 2.0, 90.0, -10.0, 30.0, Some(50.0)));
        assert_eq!(shot.fov, 40.0);
        assert_eq!((shot.when.hour, shot.when.weather.as_deref()), (Some(7.5), Some("rain")));
        std::fs::write(
            dir.join("poses.json"),
            r#"[{"out": "a.png", "cam": [1, 2, 3, 4]}, {"out": "b.png", "cam": [0, 0, 0, -90, 100], "top": 80, "fov": 50, "absolute": true, "hour": 19, "day": 300, "weather": "fog"}]"#,
        )
        .unwrap();
        let a = parse(&s(&[&d, "--poses", &dir.join("poses.json").to_string_lossy(), "--hour", "9", "--bench", "5"]), &root, &defs).unwrap();
        let v = a.shots.unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].cam.z, v[0].fov, v[0].cam.top, v[0].when.hour), (defs.camera.eye, defs.camera.fov, None, Some(9.0)));
        assert_eq!((v[1].cam.z, v[1].fov, v[1].cam.top, v[1].cam.absolute), (100.0, 50.0, Some(80.0), true));
        assert_eq!((v[1].when.hour, v[1].when.day, v[1].when.weather.as_deref()), (Some(19.0), Some(300), Some("fog")));
        assert_eq!(a.bench, 5);
        let a = parse(&s(&[&d]), &root, &defs).unwrap();
        assert!(a.shots.is_none() && a.size == (defs.window.size[0], defs.window.size[1]));
        assert!(parse(&s(&["--top"]), &root, &defs).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
