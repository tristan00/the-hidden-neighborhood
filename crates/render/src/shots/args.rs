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

fn read_map(p: &Path, keep_text: bool) -> Result<(map::schema::Map, Option<String>)> {
    let (mut m, text): (map::schema::Map, Option<String>) = if keep_text {
        let s = std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let m = serde_json::from_str(&s).with_context(|| format!("parsing {}", p.display()))?;
        (m, Some(s))
    } else {
        let bytes = std::fs::read(p).with_context(|| format!("reading {}", p.display()))?;
        let m = serde_json::from_slice(&bytes).with_context(|| format!("parsing {}", p.display()))?;
        (m, None)
    };
    if let Some(t) = m.terrain.as_mut() {
        t.sanitize();
    }
    if let Some(t) = m.backdrop.as_mut().and_then(|b| b.terrain.as_mut()) {
        t.sanitize();
    }
    Ok((m, text))
}

#[derive(Deserialize)]
struct DensOnly {
    #[serde(default)]
    dens: Vec<map::game::Den>,
}

/// the game layer written beside the map (game.json), where there is one; when `dens_only` is
/// true (offline frames), skips parsing homes/things/routes/animals and returns only `dens`
fn read_game(map: &Path, dens_only: bool) -> Result<Option<(map::game::GameLayer, Option<String>)>> {
    let p = map.with_file_name("game.json");
    if !p.exists() {
        return Ok(None);
    }
    if dens_only {
        let bytes = std::fs::read(&p).with_context(|| format!("reading {}", p.display()))?;
        let d: DensOnly = serde_json::from_slice(&bytes).with_context(|| format!("parsing {}", p.display()))?;
        return Ok(Some((map::game::GameLayer { dens: d.dens, ..Default::default() }, None)));
    }
    let s = std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?;
    let g = serde_json::from_str(&s).with_context(|| format!("parsing {}", p.display()))?;
    Ok(Some((g, Some(s))))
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
/// ground under it. Reads map.json and game.json concurrently and computes the replay file hash
/// before dropping the raw JSON strings.
pub fn parse(args: &[String], root: &Path, defs: &Defs) -> Result<(Args, map::schema::Map, Option<map::game::GameLayer>, Option<String>)> {
    let Some(target) = args.first().filter(|a| !a.starts_with("--")) else { bail!(USAGE) };
    let map = locate(root, target)?;
    let is_offline = arg(args, "--shot").is_some_and(|o| !o.contains('@')) || arg(args, "--poses").is_some();
    let (map_res, game_res) = std::thread::scope(|s| {
        let tm = s.spawn(|| read_map(&map, !is_offline));
        let tg = s.spawn(|| read_game(&map, is_offline));
        (tm.join().expect("read_map thread panicked"), tg.join().expect("read_game thread panicked"))
    });
    let (loaded, map_text) = map_res?;
    let game_loaded = game_res?;
    let files_hash = match (map_text.as_deref(), game_loaded.as_ref().and_then(|(_, gt)| gt.as_deref())) {
        (Some(mt), Some(gt)) => Some(sim::replay::log::files(mt, gt)),
        _ => None,
    };
    drop(map_text);
    let layer = game_loaded.map(|(g, _)| g);
    let c = &defs.camera;
    let num = |k: &str| -> Result<Option<f64>> { arg(args, k).map(|v| v.parse::<f64>().with_context(|| format!("{k} {v}"))).transpose() };
    let fov = num("--fov")?.unwrap_or(c.fov);
    let mut cam = match arg(args, "--cam") {
        Some(s) => Cam::of(&s.split(',').map(|x| x.trim().parse()).collect::<Result<Vec<f64>, _>>().context("--cam is x,y,yaw,pitch[,z]")?, c.eye)?,
        None => Cam::start(&loaded, c.eye),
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
    Ok((Args { map, cam, fov, size, when, shots, bench, sheet: args.iter().any(|a| a == "--materials"), figures: arg(args, "--figures").map(PathBuf::from) }, loaded, layer, files_hash))
}
