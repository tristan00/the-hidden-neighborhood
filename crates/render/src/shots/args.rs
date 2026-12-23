use super::Shot;
use crate::camera::Cam;
use crate::defs::Defs;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct When {
    pub day: Option<u32>,
    pub hour: Option<f64>,
    pub utc: Option<String>,
    pub weather: Option<String>,
}

impl When {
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
    pub cam: Cam,
    pub fov: f64,
    pub size: (u32, u32),
    pub when: When,
    pub shots: Option<Vec<Shot>>,
    pub bench: u32,
    pub sheet: bool,
    pub figures: Option<PathBuf>,
}

fn arg<'a>(args: &'a [String], k: &str) -> Option<&'a str> {
    args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).map(String::as_str)
}

pub(crate) fn bench_out_arg(args: &[String]) -> Option<PathBuf> {
    arg(args, "--bench-out").map(PathBuf::from)
}

pub fn locate(root: &Path, t: &str) -> Result<PathBuf> {
    let p = PathBuf::from(t);
    for c in [p.join("map.json"), p.clone(), root.join("out").join(t).join("map.json")] {
        if c.is_file() {
            return Ok(c);
        }
    }
    bail!("no map at {t} (a build directory, a map.json, or a build name under out/)")
}

pub fn read_map_file(p: &Path, keep_text: bool) -> Result<(map::schema::Map, Option<String>)> {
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
    map::ground::drop_stray_fences(&mut m);
    map::ground::settle_paving(&mut m);
    if let Some(t) = m.backdrop.as_mut().and_then(|b| b.terrain.as_mut()) {
        t.sanitize();
    }
    Ok((m, text))
}

#[derive(Deserialize)]
struct DensOnly {
    #[serde(default)]
    dens: Vec<map::game::Den>,
    #[serde(default)]
    cars: Vec<map::game::Car>,
}

pub fn read_game_file(map: &Path, dens_only: bool) -> Result<Option<(map::game::GameLayer, Option<String>)>> {
    let p = map.with_file_name("game.json");
    if !p.exists() {
        return Ok(None);
    }
    if dens_only {
        let bytes = std::fs::read(&p).with_context(|| format!("reading {}", p.display()))?;
        let d: DensOnly = serde_json::from_slice(&bytes).with_context(|| format!("parsing {}", p.display()))?;
        return Ok(Some((map::game::GameLayer { dens: d.dens, cars: d.cars, ..Default::default() }, None)));
    }
    let s = std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?;
    let g = serde_json::from_str(&s).with_context(|| format!("parsing {}", p.display()))?;
    Ok(Some((g, Some(s))))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pose {
    #[serde(default)]
    motion_s: Option<f64>,
    out: PathBuf,
    cam: Vec<f64>,
    #[serde(default)]
    top: Option<f64>,
    #[serde(default)]
    fov: Option<f64>,
    #[serde(default)]
    absolute: bool,
    #[serde(default)]
    hour: Option<f64>,
    #[serde(default)]
    day: Option<u32>,
    #[serde(default)]
    when: Option<String>,
    #[serde(default)]
    weather: Option<String>,
}

pub const USAGE: &str = "usage: hidden_kingdom [map dir | map.json | build name] [--play] [--headless] [--as KIND] [--name NAME] [--gender female|male] [--preset start|homestead|questing|warden_raid|warden_skirmish|ruler] [--shot file.png[@SECS] | --poses list.json [--bench N [--bench-out FILE.json]]] [--size WxH] [--cam x,y,yaw,pitch[,z]] [--abs] [--top] [--span M] [--fov DEG] [--hour H] [--day-of-year D] [--when 'YYYY-MM-DD hh:mm:ss+hh:mm'] [--weather NAME] [--materials] [--figures list.json]";

pub struct LiveCli {
    pub map: PathBuf,
    pub size: (u32, u32),
    pub when: When,
    pub fov: f64,
    pub cam: Option<Cam>,
    pub explicit_cam: bool,
    pub explicit_time: bool,
    pub top: Option<f64>,
    pub abs: bool,
    pub sheet: bool,
    pub headless: bool,
    pub boot: Option<crate::play::boot::Boot>,
}

pub enum CliMode {
    Menu { headless: bool, shot: Option<PathBuf>, size: (u32, u32) },
    Live(LiveCli),
    Offline(Args, map::schema::Map, Option<map::game::GameLayer>),
}

pub fn parse_cli(args: &[String], root: &Path, defs: &Defs) -> Result<CliMode> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        bail!(USAGE);
    }
    let size = match arg(args, "--size") {
        Some(s) => {
            let (w, h) = s.split_once('x').context("--size is WxH")?;
            (w.parse()?, h.parse()?)
        }
        None => (defs.window.size[0], defs.window.size[1]),
    };
    let headless = args.iter().any(|a| a == "--headless");
    let Some(target) = args.first().filter(|a| !a.starts_with("--")) else {
        let shot = arg(args, "--shot").map(PathBuf::from);
        if headless && shot.is_none() {
            bail!("--headless without a map requires --shot PATH");
        }
        return Ok(CliMode::Menu { headless, shot, size });
    };
    let map_path = locate(root, target)?;
    let is_offline = arg(args, "--shot").is_some_and(|o| !o.contains('@')) || arg(args, "--poses").is_some();
    let c = &defs.camera;
    let num = |k: &str| -> Result<Option<f64>> { arg(args, k).map(|v| v.parse::<f64>().with_context(|| format!("{k} {v}"))).transpose() };
    let fov = num("--fov")?.unwrap_or(c.fov);
    let when = When {
        day: arg(args, "--day-of-year").map(str::parse).transpose().context("--day-of-year")?,
        hour: num("--hour")?,
        utc: arg(args, "--when").map(str::to_string),
        weather: arg(args, "--weather").map(str::to_string),
    };
    let sheet = args.iter().any(|a| a == "--materials");
    let abs = args.iter().any(|a| a == "--abs");
    let explicit_cam = args.iter().any(|a| a == "--cam" || a == "--top");
    let explicit_time = when.hour.is_some() || when.utc.is_some();
    let top = if args.iter().any(|a| a == "--top") {
        Some(num("--span")?.unwrap_or(c.top_span))
    } else {
        None
    };
    let parsed_cam = match arg(args, "--cam") {
        Some(s) => {
            let mut k = Cam::of(&s.split(',').map(|x| x.trim().parse()).collect::<Result<Vec<f64>, _>>().context("--cam is x,y,yaw,pitch[,z]")?, c.eye)?;
            k.absolute = abs;
            k.top = top;
            Some(k)
        }
        None => None,
    };

    if !is_offline {
        let has_game = map_path.with_file_name("game.json").exists();
        let boot = if has_game { Some(crate::play::boot::Boot::parse(args)?) } else { None };
        return Ok(CliMode::Live(LiveCli {
            map: map_path,
            size,
            when,
            fov,
            cam: parsed_cam,
            explicit_cam,
            explicit_time,
            top,
            abs,
            sheet,
            headless,
            boot,
        }));
    }

    let (map_res, game_res) = std::thread::scope(|s| {
        let tm = s.spawn(|| read_map_file(&map_path, false));
        let tg = s.spawn(|| read_game_file(&map_path, true));
        (tm.join().expect("read_map thread panicked"), tg.join().expect("read_game thread panicked"))
    });
    let (loaded, _) = map_res?;
    let layer = game_res?.map(|(g, _)| g);
    let mut cam = parsed_cam.unwrap_or_else(|| {
        let mut k = Cam::start(&loaded, c.eye);
        k.absolute = abs;
        if let Some(sp) = top {
            k.yaw = 0.0;
            k.top = Some(sp);
        }
        k
    });
    cam.absolute = abs;
    let shots = if let Some(out) = arg(args, "--shot").filter(|o| !o.contains('@')) {
        Some(vec![Shot { out: PathBuf::from(out), cam, fov, when: when.clone(), motion_s: None }])
    } else if let Some(list) = arg(args, "--poses") {
        let poses: Vec<Pose> = serde_json::from_str(&std::fs::read_to_string(list).with_context(|| format!("reading {list}"))?).with_context(|| format!("parsing {list}"))?;
        let mut v = vec![];
        for p in poses {
            let mut k = Cam::of(&p.cam, c.eye)?;
            k.top = p.top;
            k.absolute = p.absolute;
            let w = When { day: p.day, hour: p.hour, utc: p.when, weather: p.weather };
            v.push(Shot { out: p.out, cam: k, fov: p.fov.unwrap_or(fov), when: w.over(&when), motion_s: p.motion_s });
        }
        Some(v)
    } else {
        None
    };
    let bench = arg(args, "--bench").map(str::parse).transpose().context("--bench N")?.unwrap_or(0);
    let bench_out = if args.iter().any(|a| a == "--bench-out") {
        Some(PathBuf::from(arg(args, "--bench-out").context("--bench-out requires a file path")?))
    } else {
        None
    };
    if bench_out.is_some() && bench == 0 {
        bail!("--bench-out requires --bench N with N > 0");
    }
    Ok(CliMode::Offline(
        Args {
            cam,
            fov,
            size,
            when,
            shots,
            bench,
            sheet,
            figures: arg(args, "--figures").map(PathBuf::from),
        },
        loaded,
        layer,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_documents_identity_and_preset_flags() {
        assert!(USAGE.contains("--name"));
        assert!(USAGE.contains("--gender"));
        assert!(USAGE.contains("--preset"));
        assert!(USAGE.contains("warden_raid"));
        assert!(USAGE.contains("warden_skirmish"));
        assert!(USAGE.contains("homestead"));
        assert!(USAGE.contains("ruler"));
        assert!(USAGE.contains("--bench-out"));
    }

    #[test]
    fn bench_out_arg_extracts_path() {
        let a: Vec<String> = ["--poses", "p.json", "--bench", "30", "--bench-out", "out/bench.json"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(bench_out_arg(&a), Some(PathBuf::from("out/bench.json")));
        assert_eq!(bench_out_arg(&["--poses".into(), "p.json".into()]), None);
    }

    #[test]
    fn pose_deserializes_when_and_weather() {
        let raw = r#"[{"out":"a.png","cam":[1.0,2.0,90.0,-2.0,1.5],"fov":60.0,"when":"2024-02-10T11:20:00+01:00","weather":"overcast"}]"#;
        let poses: Vec<Pose> = serde_json::from_str(raw).unwrap();
        assert_eq!(poses.len(), 1);
        assert_eq!(poses[0].when.as_deref(), Some("2024-02-10T11:20:00+01:00"));
        assert_eq!(poses[0].weather.as_deref(), Some("overcast"));
    }
}
