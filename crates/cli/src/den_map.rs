//! mapmaker den_map <map dir> <out.png> [--json dens.json] [--shots shots.json]: the dens of the
//! game layer (game.json beside map.json, crates/map/src/game.rs) on the plan, a mark per den whose
//! shape is its kind and whose colour is its species; the dens as a JSON list; and close-up shots
//! of each den as a `mapview --poses` list. Values in `defs/cli/den_map.toml`.

use crate::sheet::{bearing, heading, inside, Px, Rgb3, Sheet};
use crate::{arg, pos, read_game, read_map};
use anyhow::{Context, Result};
use map::defs;
use map::game::{Den, GameLayer};
use map::schema::Map;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    pub points: Vec<[f64; 2]>,
    pub view_m: f64,
    pub fov: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub mark_px: f64,
    pub legend_shape: String,
    pub legend_grey: Rgb3,
    pub eye: f64,
    pub shots_per_den: usize,
    pub reach: Vec<f64>,
    pub tries: usize,
    pub species: BTreeMap<String, Rgb3>,
    pub kind: BTreeMap<String, Kind>,
}

impl Def {
    pub fn load() -> Result<Def> {
        defs::load("cli/den_map")
    }
    pub fn colour(&self, species: &str) -> Result<Rgb3> {
        self.species.get(species).copied().with_context(|| format!("defs/cli/den_map.toml has no colour for species {species}"))
    }
    pub fn kind(&self, kind: &str) -> Result<&Kind> {
        self.kind.get(kind).with_context(|| format!("defs/cli/den_map.toml has no shape for den kind {kind}"))
    }
}

/// a den's mark at `at`
pub fn mark(sh: &mut Sheet, d: &Def, den: &Den, at: Px) -> Result<()> {
    let (shape, c) = (&d.kind(&den.kind)?.points, d.colour(&den.species)?);
    sh.mark(shape, at, d.mark_px, c);
    Ok(())
}

/// counts by key, in key order
pub fn count<'a>(keys: impl Iterator<Item = &'a str>) -> BTreeMap<&'a str, usize> {
    let mut out = BTreeMap::new();
    for k in keys {
        *out.entry(k).or_default() += 1;
    }
    out
}

/// legend rows: one per species (its colour in the legend shape), one per kind (its shape in grey)
pub fn legend_dens(sh: &mut Sheet, at: &mut Px, d: &Def, dens: &[&Den]) -> Result<()> {
    let disc = &d.kind(&d.legend_shape)?.points;
    for (s, n) in count(dens.iter().map(|x| x.species.as_str())) {
        let c = d.colour(s)?;
        sh.legend_row(at, &format!("{s} {n}"), |sh, q| sh.mark(disc, q, d.mark_px, c));
    }
    for (k, n) in count(dens.iter().map(|x| x.kind.as_str())) {
        let shape = &d.kind(k)?.points;
        sh.legend_row(at, &format!("{k} {n}"), |sh, q| sh.mark(shape, q, d.mark_px, d.legend_grey));
    }
    Ok(())
}

/// the whole map faded, every den marked, a legend of species and kinds
pub fn sheet(m: &Map, g: &GameLayer, d: &Def) -> Result<Sheet> {
    let h = m.meta.half_size;
    let (mut sh, v) = Sheet::plan(m, [-h, -h, h, h], None)?;
    sh.fade();
    for den in &g.dens {
        mark(&mut sh, d, den, v.px(den.p))?;
    }
    let mut at = sh.add_legend();
    sh.legend_text(&mut at, &format!("{} DENS", g.dens.len()));
    legend_dens(&mut sh, &mut at, d, &g.dens.iter().collect::<Vec<_>>())?;
    Ok(sh)
}

/// the dens as a JSON list
pub fn list(g: &GameLayer) -> Value {
    Value::Array(g.dens.iter().enumerate().map(|(i, x)| json!({"den": i, "species": x.species, "kind": x.kind, "x": x.p[0], "y": x.p[1], "z": x.z, "from": x.from})).collect())
}

/// close-up shots of each den: `shots_per_den` eyes spread round it at the kind's view distance,
/// each standing outside every building and inside the map, looking at the den
pub fn shots(m: &Map, g: &GameLayer, d: &Def, dir: &Path) -> Result<Vec<Value>> {
    let h = m.meta.half_size;
    let free = |p: [f64; 2]| p[0].abs() <= h && p[1].abs() <= h && !m.buildings.iter().any(|b| inside(&b.rings, p));
    let share = map::units::DEG_TURN / d.shots_per_den.max(1) as f64;
    let mut out = vec![];
    for (i, den) in g.dens.iter().enumerate() {
        let k = d.kind(&den.kind)?;
        for s in 0..d.shots_per_den {
            let tries = (0..d.tries.max(1)).map(|j| (s as f64 + j as f64 / d.tries.max(1) as f64) * share);
            let found = tries.flat_map(|b| d.reach.iter().map(move |f| (b, f * k.view_m))).find_map(|(b, far)| {
                let o = heading(b);
                let eye = [den.p[0] + o[0] * far, den.p[1] + o[1] * far];
                free(eye).then_some((eye, far))
            });
            let Some((eye, far)) = found else { continue };
            let yaw = bearing([den.p[0] - eye[0], den.p[1] - eye[1]]);
            let pitch = (den.z - d.eye).atan2(far).to_degrees();
            let shot = dir.join(format!("den_{i}_{}_{}_{}.png", den.species, den.kind, s + 1));
            out.push(json!({"out": shot.to_string_lossy().replace('\\', "/"), "cam": [eye[0], eye[1], yaw, pitch, d.eye], "fov": k.fov, "den": i, "species": den.species, "kind": den.kind}));
        }
    }
    Ok(out)
}

pub fn run(args: &[String]) -> Result<()> {
    let d = Def::load()?;
    let dir = Path::new(pos(args, 1, "map directory")?);
    let out = Path::new(pos(args, 2, "out.png")?);
    let (m, g) = (read_map(dir)?, read_game(dir)?);
    println!("{}: {} dens", m.meta.label, g.dens.len());
    let mut pairs: Vec<(&str, &str)> = g.dens.iter().map(|x| (x.species.as_str(), x.kind.as_str())).collect();
    pairs.sort();
    pairs.dedup();
    for (s, k) in pairs {
        let here: Vec<&Den> = g.dens.iter().filter(|x| x.species == s && x.kind == k).collect();
        println!("  {s:12} {k:10} {:4}  mean height {:.1} m", here.len(), here.iter().map(|x| x.z).sum::<f64>() / here.len() as f64);
    }
    sheet(&m, &g, &d)?.save(out)?;
    if let Some(j) = arg(args, "--json") {
        std::fs::write(&j, serde_json::to_vec_pretty(&list(&g))?)?;
    }
    if let Some(j) = arg(args, "--shots") {
        let jp = Path::new(&j);
        let shots_dir = jp.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let list = shots(&m, &g, &d, shots_dir)?;
        println!("{} close-up shots -> {j}", list.len());
        std::fs::write(jp, serde_json::to_vec_pretty(&Value::Array(list))?)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn dens() -> GameLayer {
        let den = |species: &str, kind: &str, p: [f64; 2], z: f64| Den { species: species.into(), kind: kind.into(), p, z, from: String::new(), ..Default::default() };
        GameLayer {
            dens: vec![den("brown_rat", "burrow", [-7.0, -7.0], 0.0), den("hedgehog", "nest", [7.0, -7.0], 0.0), den("fox", "earth", [-7.0, 7.0], 0.0), den("raccoon", "roof", [0.0, 0.0], 6.0), den("grey_squirrel", "drey", [7.0, 7.0], 9.0)],
            ..Default::default()
        }
    }

    #[test]
    fn den_marks_differ_by_kind_shape_and_species_colour() {
        defs::init(&defs::test_root());
        let d = Def::load().unwrap();
        let (m, g) = (crate::map_probe::tests::small_map(), dens());
        let sh = sheet(&m, &g, &d).unwrap();
        for s in ["brown_rat", "hedgehog", "fox", "raccoon", "grey_squirrel"] {
            assert!(sh.img.pixels().any(|p| p.0 == d.species[s]), "{s} drawn in its colour");
        }
        // rat and hedgehog: their shapes cover different pixels, whatever their colours
        let mask = |kind: &str| {
            let mut s = Sheet::blank(40, 40).unwrap();
            s.mark(&d.kind[kind].points, (20.0, 20.0), d.mark_px, [0, 0, 0]);
            s.img.pixels().map(|p| p.0 == [0, 0, 0]).collect::<Vec<_>>()
        };
        let (burrow, nest) = (mask("burrow"), mask("nest"));
        let differ = burrow.iter().zip(&nest).filter(|(a, b)| a != b).count();
        assert!(differ > burrow.len() / (d.mark_px as usize * 4), "burrow and nest marks differ: {differ} pixels");
        let mut bad = g.clone();
        bad.dens[0].species = "dragon".into();
        assert!(sheet(&m, &bad, &d).is_err(), "a species with no colour is an error");
        let l = list(&g);
        assert_eq!(l.as_array().unwrap().len(), 5);
        assert_eq!(l[3]["kind"], "roof");
    }

    #[test]
    fn den_shots_stand_outside_buildings_and_look_at_the_den() {
        defs::init(&defs::test_root());
        let d = Def::load().unwrap();
        let (m, g) = (crate::map_probe::tests::small_map(), dens());
        let list = shots(&m, &g, &d, Path::new("shots")).unwrap();
        assert_eq!(list.len(), g.dens.len() * d.shots_per_den, "every den gets its shots");
        for s in &list {
            let c = s["cam"].as_array().unwrap();
            let eye = [c[0].as_f64().unwrap(), c[1].as_f64().unwrap()];
            assert!(!inside(&m.buildings[0].rings, eye), "eye {eye:?} inside the house");
            assert_eq!(c[4].as_f64().unwrap(), d.eye);
            let den = &g.dens[s["den"].as_u64().unwrap() as usize];
            let yaw = c[2].as_f64().unwrap();
            assert!(map::units::bearing_gap(yaw, bearing([den.p[0] - eye[0], den.p[1] - eye[1]])) < 1e-6);
        }
        let roof = list.iter().find(|s| s["kind"] == "roof").unwrap();
        assert!(roof["cam"][3].as_f64().unwrap() > 0.0, "a roof den is looked up at");
    }
}
