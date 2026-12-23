use anyhow::{Context, Result};
use std::path::PathBuf;

fn audit_start(map: &map::schema::Map) -> String {
    let utc_noon = map::units::NOON_HOUR - map.meta.lon / map::units::DEG_TURN * map::units::HOURS_PER_DAY;
    let h = (utc_noon + 1.0).rem_euclid(map::units::HOURS_PER_DAY);
    let mins = (h.fract() * map::units::MIN_PER_HOUR) as u32;
    format!("2026-06-15 {:02}:{:02}:00", h.floor() as u32, mins)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = std::env::var_os("MAPMAKER_ROOT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    map::defs::init(&root);
    let target = PathBuf::from(args.first().context("usage: sim <build dir | map.json> (--api | --reseal SAVE | --audit OUT | --play SPEC --for SECS)")?);
    let map_path = if target.is_dir() { target.join("map.json") } else { target.clone() };
    let game_path = map_path.with_file_name("game.json");
    let map: map::schema::Map = serde_json::from_str(&std::fs::read_to_string(&map_path).with_context(|| format!("reading {}", map_path.display()))?)?;
    let layer: map::game::GameLayer = match std::fs::read_to_string(&game_path) {
        Ok(s) => serde_json::from_str(&s).with_context(|| format!("parsing {}", game_path.display()))?,
        Err(_) => Default::default(),
    };
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    if args.iter().any(|a| a == "--api") {
        let stdin = std::io::stdin();
        return sim::replay::api::serve(&map, &layer, stdin.lock(), std::io::stdout().lock());
    }
    if let Some(save) = opt("--reseal") {
        let log = std::fs::read_to_string(&save).with_context(|| format!("reading {save}"))?;
        let files = sim::replay::log::files(&std::fs::read_to_string(&map_path)?, &std::fs::read_to_string(&game_path)?);
        let rec = sim::replay::log::reseal(map, layer, &files, &log)?;
        let text = rec.text();
        let out = opt("--out").unwrap_or(save);
        std::fs::write(&out, &text).with_context(|| format!("writing {out}"))?;
        let again = sim::replay::log::resume(rec.sim.map.clone(), rec.sim.layer.clone(), &files, &text)?;
        println!("resealed {out} at tick {} ({} lines), resumes cleanly to tick {}", rec.sim.clock.tick, text.lines().count(), again.sim.clock.tick);
        return Ok(());
    }
    if let Some(out) = opt("--audit") {
        let start = audit_start(&map);
        std::fs::write(&out, sim::body::audit::collisions(&map, &layer, &start)?)?;
        println!("wrote {out}");
        return Ok(());
    }
    if let Some(spec) = opt("--play") {
        let mut spec: sim::world::Spec = serde_json::from_str(&std::fs::read_to_string(&spec).with_context(|| format!("reading {spec}"))?)?;
        if let Some(p) = opt("--preset") {
            let parsed = sim::preset::StartPreset::parse(&p)
                .with_context(|| format!("unknown preset {p:?} (expected one of {:?})", sim::preset::ALL_NAMES))?;
            spec.preset = Some(parsed.name().to_string());
        }
        let secs: f64 = opt("--for").context("--play needs --for SECS")?.parse()?;
        let presses: Vec<sim::replay::api::Press> = args.windows(2).filter(|w| w[0] == "--press").map(|w| sim::replay::api::Press::parse(&w[1])).collect::<Result<_>>()?;
        let mut s = sim::world::Sim::new(map, layer, spec)?;
        let (start, mut next, mut trace) = (s.now(), 0, String::from(sim::body::audit::TRACE_HEADER));
        let mut shown = start;
        while s.now() < start + secs {
            let cmds = sim::replay::api::due(&presses, start, s.now(), &mut next);
            s.step(&cmds);
            sim::body::audit::trace(&s, &mut trace);
            if s.now() >= shown + 1.0 {
                shown = s.now();
                if let Some(v) = s.player.and_then(|i| s.views().into_iter().find(|v| v.id == s.agents[i].id)) {
                    println!("{:.1} {}", s.now() - start, serde_json::to_string(&v)?);
                }
            }
        }
        if let Some(out) = opt("--trace") {
            std::fs::write(&out, trace)?;
            println!("wrote {out}");
        }
        return Ok(());
    }
    anyhow::bail!("usage: sim <build dir | map.json> (--api | --reseal SAVE | --audit OUT | --play SPEC --for SECS)")
}
