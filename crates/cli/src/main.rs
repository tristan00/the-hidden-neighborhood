mod build;
mod den_map;
mod floorplan;
mod game_cmd;
mod kingdom_map;
mod map_probe;
mod plan;
mod probe;
mod sheet;

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use tracing_chrome::{ChromeLayerBuilder, FlushGuard};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

const USAGE: &str = "usage: mapmaker [--fresh] [--trace [PATH]] places | probe <source id> <lat> <lon> [--half M] [--sources DIR] | probe --all [--only PREFIX,..] [--blocked] | probe --index <manifest id> | probe <map dir> <x> <y> [--r M] [--png OUT] | check <map dir> | game <map dir> | game-check <map dir> | photos <map dir> | photos-pose <map dir> | photos-pose --site ID | photos-pose --calibrate | photos-sheet <map dir> --out DIR [--label NAME] | report <map dir> [--floorplans] | probe-map <map dir> X,Y [--radius M] | views <map dir> | report --determinism --place ID | geocode TEXT | build <lat> <lon> [--half M] [--out DIR] [--progress] | build --address TEXT | build --place ID | build --site ID | verify --place ID [--regime NAME] | verify --site ID [--regime NAME] | stage1 --site ID [--regime NAME] [--no-holdout] | plan <map.json> <out.png> [--window x0,y0,x1,y1] [--px-per-m K] | floorplan <map dir> <building id> <out.png> [--json cams.json] | den_map <map dir> <out.png> [--json dens.json] [--shots shots.json] | kingdom_map <map dir> <out.png>";

const CHROME_FILTER: &str = "warn,mapmaker=info,map=info,sources=info,sources_core=info,observe=info,concepts=info,fill=info,game=info,verify=info,hk_path=info,ureq=off,rustls=off";

const KNOWN_CMDS: &[&str] = &[
    "places",
    "probe",
    "check",
    "game",
    "game-check",
    "photos",
    "photos-pose",
    "photos-sheet",
    "report",
    "probe-map",
    "views",
    "build",
    "verify",
    "stage1",
    "plan",
    "floorplan",
    "den_map",
    "kingdom_map",
    "help",
];

pub(crate) fn parse_fresh_flag(raw: Vec<String>) -> (Vec<String>, bool) {
    let mut clean = Vec::with_capacity(raw.len());
    let mut fresh = false;
    for a in raw {
        if a == "--fresh" {
            fresh = true;
        } else {
            clean.push(a);
        }
    }
    (clean, fresh)
}

pub(crate) fn parse_trace_flag(raw: Vec<String>) -> (Vec<String>, Option<Option<PathBuf>>) {
    let mut clean = Vec::with_capacity(raw.len());
    let mut trace: Option<Option<PathBuf>> = None;
    let mut i = 0;
    while i < raw.len() {
        let a = &raw[i];
        if a == "--trace" {
            let take_next = match raw.get(i + 1) {
                Some(n) if !n.starts_with('-') => {
                    let is_cmd = KNOWN_CMDS.contains(&n.as_str());
                    !is_cmd || n.ends_with(".json") || n.contains('/') || n.contains('\\')
                }
                _ => false,
            };
            if take_next {
                trace = Some(Some(PathBuf::from(&raw[i + 1])));
                i += 2;
                continue;
            }
            trace = Some(None);
            i += 1;
            continue;
        }
        if let Some(p) = a.strip_prefix("--trace=") {
            trace = Some(if p.is_empty() { None } else { Some(PathBuf::from(p)) });
            i += 1;
            continue;
        }
        clean.push(a.clone());
        i += 1;
    }
    (clean, trace)
}

fn infer_out_dir(cmd: &str, args: &[String], root: &Path) -> Option<PathBuf> {
    if let Some(out) = arg(args, "--out") {
        return Some(PathBuf::from(out));
    }
    match cmd {
        "build" | "verify" | "stage1" => {
            if let Some(id) = arg(args, "--place") {
                return Some(root.join("out").join(id));
            }
            if let Some(id) = arg(args, "--site") {
                return Some(root.join("out").join("sites").join(id));
            }
            None
        }
        "game" | "check" | "report" => {
            args.get(1).filter(|a| !a.starts_with("--")).map(PathBuf::from)
        }
        _ => None,
    }
}

fn init_tracing(trace_path: Option<&Path>) -> Result<Option<FlushGuard>> {
    let path_layer = map::paths::PathLayer::global();
    let fmt_layer = if std::env::var_os("RUST_LOG").is_some() {
        let filter = match EnvFilter::try_from_default_env() {
            Ok(f) => f,
            Err(_) => EnvFilter::new("warn"),
        };
        Some(tracing_subscriber::fmt::layer().with_writer(std::io::stderr).with_filter(filter))
    } else {
        None
    };

    if let Some(p) = trace_path {
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
            }
        }
        let (chrome_layer, guard) = ChromeLayerBuilder::new().file(p).include_args(true).build();
        let chrome_filter = EnvFilter::new(CHROME_FILTER);
        let _ = tracing_subscriber::registry().with(path_layer).with(fmt_layer).with(chrome_layer.with_filter(chrome_filter)).try_init();
        return Ok(Some(guard));
    }

    let _ = tracing_subscriber::registry().with(path_layer).with(fmt_layer).try_init();
    Ok(None)
}

fn emit_path_report(dir: &Path, ledger_name: &str) -> Result<()> {
    let mut report = map::paths::PathReport::default();
    let ledger_path = dir.join(ledger_name);
    if ledger_path.is_file() {
        if let Ok(bytes) = std::fs::read(&ledger_path) {
            if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                if let Some(paths_val) = val.get("paths") {
                    if let Ok(parsed) = serde_json::from_value::<map::paths::PathReport>(paths_val.clone()) {
                        report.merge(&parsed);
                    }
                }
            }
        }
    }
    map::paths::global().merge_into(&mut report);
    if !report.is_empty() {
        report.write_to(&dir.join("path_report.json"))?;
    }
    Ok(())
}

pub(crate) fn arg(args: &[String], k: &str) -> Option<String> {
    args.iter().position(|a| a == k).and_then(|i| args.get(i + 1).cloned())
}

pub(crate) fn pos<'a>(args: &'a [String], i: usize, what: &str) -> Result<&'a str> {
    args.get(i).filter(|a| !a.starts_with("--")).map(String::as_str).with_context(|| format!("{what} missing\n{USAGE}"))
}

pub(crate) fn num(args: &[String], i: usize, what: &str) -> Result<f64> {
    pos(args, i, what)?.parse().with_context(|| format!("{what} is not a number"))
}

pub(crate) fn is_map_dir(p: &str) -> bool {
    Path::new(p).join("map.json").is_file()
}

pub(crate) fn read_map(dir: &Path) -> Result<map::schema::Map> {
    let p = dir.join("map.json");
    serde_json::from_slice(&std::fs::read(&p).with_context(|| format!("reading {}", p.display()))?).with_context(|| format!("parsing {}", p.display()))
}

pub(crate) fn read_game(dir: &Path) -> Result<map::game::GameLayer> {
    let p = dir.join("game.json");
    serde_json::from_slice(&std::fs::read(&p).with_context(|| format!("reading {}", p.display()))?).with_context(|| format!("parsing {}", p.display()))
}

fn main() -> Result<()> {
    let root = match std::env::var_os("MAPMAKER_ROOT") {
        Some(v) => PathBuf::from(v),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
    };
    map::defs::init(&root);
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let (args, trace_opt) = parse_trace_flag(raw_args);
    let (args, fresh) = parse_fresh_flag(args);
    if fresh {
        sources::cache::set_bypass(true);
    }
    let cmd = match args.first() {
        Some(s) => s.as_str(),
        None => "",
    };
    if matches!(cmd, "--help" | "-h" | "help") {
        println!("{USAGE}");
        return Ok(());
    }
    let out_dir = infer_out_dir(cmd, &args, &root);
    let trace_path = match trace_opt {
        Some(Some(p)) => Some(p),
        Some(None) => Some(match &out_dir {
            Some(d) => d.join("chrome_trace.json"),
            None => root.join("out").join("chrome_trace.json"),
        }),
        None => None,
    };
    map::paths::clear();
    let _trace_guard = init_tracing(trace_path.as_deref())?;
    let res = {
        let _span = tracing::info_span!("mapmaker", cmd = cmd).entered();
        run_cmd(&args, &root, cmd)
    };
    if let Some(dir) = out_dir {
        let ledger_name = if cmd == "game" { "game_ledger.json" } else { "ledger.json" };
        if dir.join(ledger_name).is_file() || trace_path.is_some() {
            let _span = tracing::info_span!("path_report").entered();
            let _ = emit_path_report(&dir, ledger_name);
        }
    }
    res
}

fn run_cmd(args: &[String], root: &Path, cmd: &str) -> Result<()> {
    match cmd {
        "geocode" => {
            let hit = sources::address::resolve(&args[1..].join(" "))?;
            println!("{:?} {:.7}, {:.7} {}", hit.precision, hit.lat, hit.lon, hit.label);
            Ok(())
        }
        "build" => build::build(args, root),
        "verify" => build::verify(args, root),
        "stage1" => build::stage1(args, root),
        "plan" => plan::run(args),
        "probe" if args.get(1).map(|s| s.as_str()) == Some("--all") => probe::all(args, root),
        "probe" if args.get(1).map(|s| s.as_str()) == Some("--index") => probe::index(args, root),
        "probe" if args.get(1).is_some_and(|a| is_map_dir(a)) => map_probe::run(args),
        "probe" => probe::run(args, root),
        "floorplan" => floorplan::run(args),
        "den_map" => den_map::run(args),
        "kingdom_map" => kingdom_map::run(args),
        "game" => game_cmd::game(args),
        "game-check" => game_cmd::check(args),
        "places" => {
            print!("{}", map::places::table()?);
            Ok(())
        }
        "check" => {
            let _span = tracing::info_span!("verify_check").entered();
            verify::coherence::run(Path::new(pos(args, 1, "map directory")?))
        }
        "photos" => {
            let _span = tracing::info_span!("verify_photos").entered();
            verify::photos::run(Path::new(pos(args, 1, "map directory")?))
        }
        "photos-pose" => {
            let half = map::defs::load::<observe::build::BuildDef>("build")?.half;
            let sites: Vec<String> = match (arg(args, "--site"), args.iter().any(|a| a == "--calibrate")) {
                (Some(id), _) => vec![id],
                (None, true) => verify::photos::accuracy::calibration_sites()?,
                (None, false) => vec![],
            };
            if sites.is_empty() {
                let dir = PathBuf::from(args.get(1).context("map directory")?);
                let m: map::schema::Map = serde_json::from_slice(&std::fs::read(dir.join("map.json"))?)?;
                let r = verify::photos::accuracy::measure(m.meta.lat, m.meta.lon, m.meta.half_size, &dir.join("photos"), &m.meta.label)?;
                println!("{}", verify::photos::accuracy::summary(&r));
            }
            for id in sites {
                let p = map::places::site(&id)?;
                let r = verify::photos::accuracy::measure(p.lat, p.lon, half, &root.join("out").join("sites").join(&id).join("photos"), &id)?;
                println!("{}", verify::photos::accuracy::summary(&r));
            }
            Ok(())
        }
        "report" => {
            if args.iter().any(|a| a == "--determinism") {
                let (place, out) = build::place_of(args, root)?;
                let (area, mut ledger) = observe::build::build_area(place, map::ledger::Ledger::default(), &concepts::run);
                let area = area?;
                let map = fill::complete(&area, &mut ledger)?;
                let layer = game::build(&map, &mut ledger)?;
                let same = verify::report::determinism::compare(&out, &[("area.json", serde_json::to_vec(&area)?), ("map.json", serde_json::to_vec(&map)?), ("game.json", serde_json::to_vec(&layer)?)])?;
                println!("rebuilt from the same inputs: {} -> {}", if same { "identical" } else { "DIFFERENT" }, out.join("determinism.json").display());
                return Ok(());
            }
            let dir = PathBuf::from(args.get(1).context("map directory")?);
            if args.iter().any(|a| a == "--floorplans") {
                println!("{} interiors drawn -> {}", verify::report::floorplan::run(&dir)?, dir.join("floorplans").display());
            }
            verify::report::run(&dir)
        }
        "probe-map" => {
            let dir = PathBuf::from(args.get(1).context("map directory")?);
            let xy: Vec<f64> = args.get(2).context("X,Y")?.split(',').map(|v| v.trim().parse()).collect::<Result<_, _>>()?;
            anyhow::ensure!(xy.len() == 2, "X,Y");
            let radius = match arg(args, "--radius") {
                Some(r) => r.parse()?,
                None => verify::photos::probe::default_radius()?,
            };
            println!("{}", serde_json::to_string_pretty(&verify::photos::probe::probe(&dir, xy[0], xy[1], radius)?)?);
            Ok(())
        }
        "views" => {
            let dir = PathBuf::from(args.get(1).context("map directory")?);
            println!("{} named viewpoints -> {}", verify::photos::views::run(&dir)?.len(), dir.join("views").display());
            Ok(())
        }
        "photos-sheet" => {
            let dir = PathBuf::from(args.get(1).context("map directory")?);
            let out = PathBuf::from(arg(args, "--out").context("--out DIR")?);
            let label = match arg(args, "--label") {
                Some(l) => l,
                None => match dir.file_name() {
                    Some(f) => f.to_string_lossy().to_string(),
                    None => String::new(),
                },
            };
            std::fs::create_dir_all(&out)?;
            println!("{}", verify::photos::sheet::run(&dir, &out, &label)?.display());
            Ok(())
        }
        _ => bail!("{USAGE}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_fresh_flag_strips_in_any_position() {
        let (a1, f1) = parse_fresh_flag(vec!["build".into(), "--place".into(), "x".into()]);
        assert_eq!(a1, vec!["build", "--place", "x"]);
        assert!(!f1);

        let (a2, f2) = parse_fresh_flag(vec!["--fresh".into(), "build".into(), "--address".into(), "y".into()]);
        assert_eq!(a2, vec!["build", "--address", "y"]);
        assert!(f2);

        let (a3, f3) = parse_fresh_flag(vec!["build".into(), "--fresh".into(), "--address".into(), "y".into()]);
        assert_eq!(a3, vec!["build", "--address", "y"]);
        assert!(f3);

        let (a4, f4) = parse_fresh_flag(vec!["build".into(), "--address".into(), "y".into(), "--fresh".into()]);
        assert_eq!(a4, vec!["build", "--address", "y"]);
        assert!(f4);
    }

    #[test]
    fn parse_trace_flag_handles_variants() {
        let (a1, t1) = parse_trace_flag(vec!["places".into()]);
        assert_eq!(a1, vec!["places"]);
        assert_eq!(t1, None);

        let (a2, t2) = parse_trace_flag(vec!["--trace".into(), "places".into()]);
        assert_eq!(a2, vec!["places"]);
        assert_eq!(t2, Some(None));

        let (a3, t3) = parse_trace_flag(vec!["build".into(), "--place".into(), "clintonville".into(), "--trace".into(), "out/t.json".into()]);
        assert_eq!(a3, vec!["build", "--place", "clintonville"]);
        assert_eq!(t3, Some(Some(PathBuf::from("out/t.json"))));

        let (a4, t4) = parse_trace_flag(vec!["--trace=custom.json".into(), "--help".into()]);
        assert_eq!(a4, vec!["--help"]);
        assert_eq!(t4, Some(Some(PathBuf::from("custom.json"))));
    }

    #[test]
    fn emit_path_report_merges_ledger_and_global_paths() {
        let dir = std::env::temp_dir().join(format!("hk_cli_path_report_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut ledger = map::ledger::Ledger::default();
        ledger.param("fill/eave", serde_json::json!(3.2), false, 0);
        std::fs::write(dir.join("ledger.json"), serde_json::to_vec_pretty(&ledger).unwrap()).unwrap();
        map::paths::clear();
        map::paths::record_path("cli", "test.path", None);
        emit_path_report(&dir, "ledger.json").unwrap();
        let written: map::paths::PathReport = serde_json::from_slice(&std::fs::read(dir.join("path_report.json")).unwrap()).unwrap();
        assert_eq!(written.total_events, 2);
        assert_eq!(written.silent_default_count, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
